//! Contact stepping, primitive recognition, and arbitration transitions for [`GestureArena`].

use super::*;

impl GestureArena {
    /// Processes a `PointerPhase::Down` sample with `hit_chain` ordered innermost-to-outermost (`D1`).
    pub fn step_down(
        &mut self,
        sample: PointerSample,
        hit_chain: &[u64],
    ) -> Result<Vec<GestureEvent>, GestureError> {
        if sample.phase != PointerPhase::Down {
            return Err(GestureError::InvalidSample(
                "step_down requires PointerPhase::Down",
            ));
        }
        validate_sample(&sample, self.last_time_s)?;
        let mut out = Vec::new();

        // Advance any due deadlines up to sample.time_s BEFORE processing the new Down
        // (so e.g. a PendingRecognition Tap flushes before the next Down).
        if self.next_deadline().is_some_and(|dl| sample.time_s >= dl) {
            out.extend(self.advance(sample.time_s)?);
        } else {
            self.last_time_s = sample.time_s;
        }

        // Duplicate Down for a live pointer_id: synthesize Cancel for old generation first.
        if self.contacts.contains_key(&sample.pointer_id) {
            let cancel = PointerSample {
                phase: PointerPhase::Cancel,
                ..sample
            };
            out.extend(self.step_existing(cancel)?);
        }

        if self.contacts.len() >= MAX_CONTACTS {
            return Err(GestureError::ContactLimitExceeded);
        }

        self.next_generation = self.next_generation.wrapping_add(1);
        let key = ContactKey {
            pointer_id: sample.pointer_id,
            generation: self.next_generation,
        };

        // Collect candidate recognizers in hit_chain order (innermost to outermost, then ascending GestureId).
        let mut candidates = Vec::new();
        for &node in hit_chain {
            if self.disabled_nodes.contains(&node) {
                continue;
            }
            if let Some(ids) = self.by_node.get(&node) {
                for &id in ids {
                    if let Some(rec) = self.recognizers.get_mut(&id) {
                        // Allow 2-finger Pinch/Rotate re-entry if pointer 2 lifted while pointer 1 survived on this node.
                        if rec.ended_with_survivor
                            && matches!(
                                rec.spec,
                                GestureSpec::Pinch { .. } | GestureSpec::Rotate { .. }
                            )
                        {
                            let surviving = std::mem::take(&mut rec.retired);
                            rec.reset_cycle();
                            rec.bound = surviving;
                        }
                        candidates.push(id);
                    }
                }
            }
        }

        self.contacts.insert(
            sample.pointer_id,
            ActiveContact {
                key,
                x: sample.x,
                y: sample.y,
                hit_chain: hit_chain.to_vec(),
                candidates: Vec::new(),
            },
        );

        let mut newly_failed = Vec::new();
        let mut newly_qualified = Vec::new();

        for &id in &candidates {
            if self.first_latched_by_sequence(id) {
                continue;
            }
            let Some(rec) = self.recognizers.get_mut(&id) else {
                continue;
            };
            if rec.state.is_terminal() || rec.retired.contains(&key) {
                continue;
            }
            let mut fail = false;
            let mut track = false;
            let mut check_lp_seq = false;
            match &rec.spec {
                GestureSpec::Tap {
                    max_tap_distance, ..
                } => {
                    if rec.bound.is_empty() {
                        let too_far = match &rec.spec_state {
                            SpecState::Tap {
                                taps_completed,
                                last_up_pos: Some(up),
                                ..
                            } if *taps_completed > 0 => {
                                hypot(sample.x - up[0], sample.y - up[1]) > *max_tap_distance
                            }
                            _ => false,
                        };
                        rec.bound.insert(key);
                        if too_far {
                            fail = true;
                        } else if let SpecState::Tap {
                            first_down_pos,
                            down_pos,
                            down_time_s,
                            ..
                        } = &mut rec.spec_state
                        {
                            if first_down_pos.is_none() {
                                *first_down_pos = Some([sample.x, sample.y]);
                            }
                            *down_pos = Some([sample.x, sample.y]);
                            *down_time_s = Some(sample.time_s);
                            track = true;
                        }
                    } else {
                        // Second pointer on same node fails Tap.
                        rec.bound.insert(key);
                        fail = true;
                    }
                }
                GestureSpec::LongPress { min_duration_s, .. } => {
                    if rec.bound.is_empty() {
                        let min_d = *min_duration_s;
                        rec.bound.insert(key);
                        if let SpecState::LongPress {
                            down_pos,
                            down_time_s,
                            cur_pos,
                        } = &mut rec.spec_state
                        {
                            *down_pos = Some([sample.x, sample.y]);
                            *down_time_s = Some(sample.time_s);
                            *cur_pos = [sample.x, sample.y];
                            track = true;
                        }
                        if min_d == 0.0 {
                            check_lp_seq = true;
                        }
                    } else if rec.state == RecState::Possible {
                        rec.bound.insert(key);
                        fail = true;
                    }
                }
                GestureSpec::Pan {
                    axes,
                    max_pointers,
                    edge_yield,
                    ..
                } => {
                    let edge_blocked = *axes == PanAxes::Horizontal
                        && match *edge_yield {
                            EdgeYield::None => false,
                            EdgeYield::Leading { inset } => sample.edge.leading <= inset,
                            EdgeYield::BothEdges {
                                leading_inset,
                                trailing_inset,
                            } => {
                                sample.edge.leading <= leading_inset
                                    || sample.edge.trailing <= trailing_inset
                            }
                        };
                    if edge_blocked && rec.state == RecState::Possible && rec.bound.is_empty() {
                        rec.bound.insert(key);
                        fail = true;
                    } else if rec.bound.len() < usize::from(*max_pointers) {
                        let old_centroid = centroid_of(&self.contacts, &rec.bound);
                        rec.bound.insert(key);
                        if rec.photo_handle
                            && rec.bound.len() == 2
                            && rec.state == RecState::Possible
                        {
                            newly_qualified.push(id);
                        }
                        let new_centroid =
                            centroid_of(&self.contacts, &rec.bound).unwrap_or([sample.x, sample.y]);
                        if let SpecState::Pan {
                            down_centroid,
                            anchor_centroid,
                            accumulated,
                            cur_centroid,
                            tracker,
                            ..
                        } = &mut rec.spec_state
                        {
                            if rec.state.is_active() {
                                if let Some(prev) = old_centroid {
                                    accumulated[0] += prev[0] - anchor_centroid[0];
                                    accumulated[1] += prev[1] - anchor_centroid[1];
                                }
                                *anchor_centroid = new_centroid;
                                *cur_centroid = new_centroid;
                                tracker.push(
                                    sample.time_s,
                                    Value::new(accumulated[0], accumulated[1]),
                                );
                            } else {
                                *down_centroid = Some(new_centroid);
                                *anchor_centroid = new_centroid;
                                *cur_centroid = new_centroid;
                                tracker.reset();
                                tracker.push(sample.time_s, Value::ZERO);
                            }
                        }
                    }
                }
                GestureSpec::Pinch { .. } => {
                    if rec.bound.len() < 2 {
                        rec.bound.insert(key);
                        if let Some(pair) =
                            (rec.bound.len() == 2).then(|| rec.bound.pair()).flatten()
                        {
                            let geom = pair_focal_span(&self.contacts, pair);
                            if let SpecState::Pinch {
                                pair: p_slot,
                                anchor,
                                scale,
                                focal,
                                tracker,
                                ..
                            } = &mut rec.spec_state
                            {
                                *p_slot = Some(pair);
                                *scale = 1.0;
                                if let Some((f, span)) = geom {
                                    *focal = f;
                                    if span >= MIN_PINCH_SPAN {
                                        *anchor = Some((span, f));
                                        if rec.photo_handle {
                                            newly_qualified.push(id);
                                        }
                                    }
                                }
                                tracker.reset();
                                tracker.push(sample.time_s, Value::scalar(1.0));
                            }
                        }
                    }
                }
                GestureSpec::Rotate { .. } => {
                    if rec.bound.len() < 2 {
                        rec.bound.insert(key);
                        if let Some(pair) =
                            (rec.bound.len() == 2).then(|| rec.bound.pair()).flatten()
                        {
                            let geom = pair_geometry(&self.contacts, pair);
                            if let SpecState::Rotate {
                                pair: p_slot,
                                prev_angle,
                                unwrapped_total,
                                began_offset,
                                focal,
                                tracker,
                                ..
                            } = &mut rec.spec_state
                            {
                                *p_slot = Some(pair);
                                *unwrapped_total = 0.0;
                                *began_offset = 0.0;
                                if let Some((f, span, angle)) = geom {
                                    *focal = f;
                                    if span >= MIN_PINCH_SPAN {
                                        *prev_angle = Some(angle);
                                    }
                                }
                                tracker.reset();
                                tracker.push(sample.time_s, Value::ZERO);
                            }
                        }
                    }
                }
            }
            if fail {
                self.fail_recognizer(id, &mut newly_failed);
            } else {
                if track {
                    self.track_timed(id);
                }
                if check_lp_seq && self.sequence_allows(id) {
                    newly_qualified.push(id);
                }
            }
        }

        if let Some(contact) = self.contacts.get_mut(&sample.pointer_id) {
            contact.candidates = candidates;
        }

        self.flush_waiters_for_failed(&newly_failed, sample.time_s, &mut out);
        self.activate_qualified(&newly_qualified, sample.time_s, &mut out);
        self.reset_ready_recognizers();
        Ok(out)
    }

    /// Processes a `Move`, `Up`, `Cancel`, or `LostCapture` sample (`D1`).
    pub fn step(&mut self, sample: PointerSample) -> Result<Vec<GestureEvent>, GestureError> {
        if sample.phase == PointerPhase::Down {
            return Err(GestureError::InvalidSample(
                "use step_down(sample, hit_chain) for PointerPhase::Down",
            ));
        }
        validate_sample(&sample, self.last_time_s)?;
        if !self.contacts.contains_key(&sample.pointer_id) {
            // Unknown or already-retired pointer (hover or DOM Cancel+LostCapture): ignore cleanly.
            self.last_time_s = sample.time_s;
            return Ok(Vec::new());
        }
        self.step_existing(sample)
    }

    fn step_existing(&mut self, sample: PointerSample) -> Result<Vec<GestureEvent>, GestureError> {
        let mut out = Vec::new();
        if self.next_deadline().is_some_and(|dl| sample.time_s >= dl) {
            out.extend(self.advance(sample.time_s)?);
        } else {
            self.last_time_s = sample.time_s;
        }
        let Some(contact) = self.contacts.get_mut(&sample.pointer_id) else {
            return Ok(out);
        };
        let key = contact.key;
        let moved = contact.x != sample.x || contact.y != sample.y;
        contact.x = sample.x;
        contact.y = sample.y;
        let candidates = std::mem::take(&mut contact.candidates);

        match sample.phase {
            PointerPhase::Move => {
                self.handle_move(key, sample, &candidates, &mut out);
                if let Some(contact) = self.contacts.get_mut(&sample.pointer_id) {
                    contact.candidates = candidates;
                }
            }
            PointerPhase::Up => {
                if moved {
                    self.handle_move(key, sample, &candidates, &mut out);
                }
                self.handle_end(key, sample, &candidates, false, &mut out);
                self.contacts.remove(&sample.pointer_id);
                self.prune_retired_contact(key, &candidates);
            }
            PointerPhase::Cancel | PointerPhase::LostCapture => {
                self.handle_end(key, sample, &candidates, true, &mut out);
                self.contacts.remove(&sample.pointer_id);
                self.prune_retired_contact(key, &candidates);
            }
            PointerPhase::Down => unreachable!(),
        }

        self.reset_ready_recognizers();
        Ok(out)
    }

    fn handle_move(
        &mut self,
        key: ContactKey,
        sample: PointerSample,
        candidates: &[GestureId],
        out: &mut Vec<GestureEvent>,
    ) {
        let mut newly_failed = Vec::new();
        let mut newly_qualified = Vec::new();

        for &id in candidates {
            let Some(rec) = self.recognizers.get_mut(&id) else {
                continue;
            };
            if rec.state.is_terminal() || rec.retired.contains(&key) || !rec.bound.contains(&key) {
                continue;
            }
            // A lift may carry the last movement of an active gesture.
            // Recognition must start while the contact is still down.
            if sample.phase == PointerPhase::Up && !rec.state.is_active() {
                continue;
            }
            let mut fail = false;
            match rec.spec {
                GestureSpec::Tap {
                    max_slop,
                    max_duration_s,
                    ..
                } => {
                    if let SpecState::Tap {
                        down_pos: Some(dp),
                        down_time_s: Some(dt),
                        ..
                    } = &rec.spec_state
                    {
                        fail = hypot(sample.x - dp[0], sample.y - dp[1]) > max_slop
                            || sample.time_s - dt > max_duration_s;
                    }
                }
                GestureSpec::LongPress {
                    min_duration_s,
                    max_slop,
                } => {
                    if let SpecState::LongPress {
                        down_pos,
                        down_time_s,
                        cur_pos,
                    } = &mut rec.spec_state
                    {
                        *cur_pos = [sample.x, sample.y];
                        if rec.state == RecState::Possible {
                            let drift = down_pos
                                .map_or(0.0, |dp| hypot(sample.x - dp[0], sample.y - dp[1]));
                            let elapsed = down_time_s.map_or(0.0, |dt| sample.time_s - dt);
                            if drift > max_slop {
                                fail = true;
                            } else if elapsed >= min_duration_s
                                && sequence_allows_in(&self.sequences, id)
                            {
                                newly_qualified.push(id);
                            }
                        } else if rec.state.is_active() {
                            emit_changed(rec, sample.time_s, out);
                        }
                    }
                }
                GestureSpec::Pan {
                    axes,
                    min_distance,
                    min_pointers,
                    lock_angle_rad,
                    ..
                } => {
                    if rec.bound.len() < usize::from(min_pointers) {
                        continue;
                    }
                    let Some(centroid) = centroid_of(&self.contacts, &rec.bound) else {
                        continue;
                    };
                    let state = rec.state;
                    if let SpecState::Pan {
                        down_centroid,
                        anchor_centroid,
                        accumulated,
                        cur_centroid,
                        tracker,
                        last_velocity,
                    } = &mut rec.spec_state
                    {
                        *cur_centroid = centroid;
                        let tr_x = accumulated[0] + (centroid[0] - anchor_centroid[0]);
                        let tr_y = accumulated[1] + (centroid[1] - anchor_centroid[1]);
                        tracker.push(sample.time_s, Value::new(tr_x, tr_y));
                        let v = tracker.estimate(sample.time_s);
                        *last_velocity = [v.x, v.y];
                        if state.is_active() {
                            emit_changed(rec, sample.time_s, out);
                        } else if state == RecState::Possible {
                            let origin = down_centroid.unwrap_or(centroid);
                            let dx = centroid[0] - origin[0];
                            let dy = centroid[1] - origin[1];
                            if hypot(dx, dy) >= min_distance {
                                let tan_cone = lock_angle_rad.tan();
                                let in_cone = match axes {
                                    PanAxes::Any => true,
                                    PanAxes::Horizontal => dy.abs() <= dx.abs() * tan_cone + 1e-9,
                                    PanAxes::Vertical => dx.abs() <= dy.abs() * tan_cone + 1e-9,
                                };
                                if in_cone {
                                    if sequence_allows_in(&self.sequences, id) {
                                        // Absorb min_distance so Began emits translation = [0, 0].
                                        *accumulated = [0.0, 0.0];
                                        *anchor_centroid = centroid;
                                        tracker.shift(Value::new(-tr_x, -tr_y));
                                        newly_qualified.push(id);
                                    }
                                } else {
                                    fail = true;
                                }
                            }
                        }
                    }
                }
                GestureSpec::Pinch { min_scale_delta } => {
                    let SpecState::Pinch {
                        pair: Some(pair),
                        anchor,
                        scale,
                        focal,
                        tracker,
                        last_velocity,
                    } = &mut rec.spec_state
                    else {
                        continue;
                    };
                    if pair[0] != key && pair[1] != key {
                        continue;
                    }
                    let Some((f, span)) = pair_focal_span(&self.contacts, *pair) else {
                        continue;
                    };
                    *focal = f;
                    let Some((base, _)) = *anchor else {
                        if span >= MIN_PINCH_SPAN {
                            *anchor = Some((span, f));
                        }
                        continue;
                    };
                    let next_scale = (span / base).max(1e-6);
                    *scale = next_scale;
                    tracker.push(sample.time_s, Value::scalar(next_scale));
                    *last_velocity = tracker.estimate(sample.time_s).x;
                    if rec.state.is_active() {
                        emit_changed(rec, sample.time_s, out);
                    } else if rec.state == RecState::Possible
                        && (next_scale - 1.0).abs() >= min_scale_delta
                        && sequence_allows_in(&self.sequences, id)
                    {
                        newly_qualified.push(id);
                    }
                }
                GestureSpec::Rotate { min_angle_rad } => {
                    let SpecState::Rotate {
                        pair: Some(pair),
                        prev_angle,
                        unwrapped_total,
                        began_offset,
                        focal,
                        tracker,
                        last_velocity,
                    } = &mut rec.spec_state
                    else {
                        continue;
                    };
                    if pair[0] != key && pair[1] != key {
                        continue;
                    }
                    let Some((f, span, raw_angle)) = pair_geometry(&self.contacts, *pair) else {
                        continue;
                    };
                    if span < MIN_PINCH_SPAN {
                        continue;
                    }
                    *focal = f;
                    let Some(prev) = *prev_angle else {
                        *prev_angle = Some(raw_angle);
                        continue;
                    };
                    let delta = wrap_pi(raw_angle - prev);
                    *prev_angle = Some(raw_angle);
                    *unwrapped_total += delta;
                    tracker.push(sample.time_s, Value::scalar(*unwrapped_total));
                    *last_velocity = tracker.estimate(sample.time_s).x;
                    if rec.state.is_active() {
                        emit_changed(rec, sample.time_s, out);
                    } else if rec.state == RecState::Possible
                        && unwrapped_total.abs() >= min_angle_rad
                        && sequence_allows_in(&self.sequences, id)
                    {
                        *began_offset = 0.0;
                        newly_qualified.push(id);
                    }
                }
            }
            if fail {
                self.fail_recognizer(id, &mut newly_failed);
            }
        }

        self.flush_waiters_for_failed(&newly_failed, sample.time_s, out);
        self.activate_qualified(&newly_qualified, sample.time_s, out);
    }

    fn handle_end(
        &mut self,
        key: ContactKey,
        sample: PointerSample,
        candidates: &[GestureId],
        cancelled: bool,
        out: &mut Vec<GestureEvent>,
    ) {
        let mut newly_failed = Vec::new();
        let mut newly_qualified = Vec::new();

        for &id in candidates {
            let Some(rec) = self.recognizers.get_mut(&id) else {
                continue;
            };
            if rec.state.is_terminal() || rec.retired.contains(&key) || !rec.bound.contains(&key) {
                continue;
            }
            if cancelled {
                self.cancel_or_fail_recognizer(id, sample.time_s, out);
                newly_failed.push(id);
                continue;
            }
            let mut fail = false;
            let mut end = false;
            let mut reanchor = false;
            let mut survivor = None;
            match rec.spec {
                GestureSpec::Tap {
                    max_slop,
                    max_duration_s,
                    required_taps,
                    ..
                } => {
                    rec.bound.remove(&key);
                    let (ok, reached) = match &mut rec.spec_state {
                        SpecState::Tap {
                            taps_completed,
                            down_pos,
                            down_time_s,
                            last_up_pos,
                            last_up_time_s,
                            pending_payload,
                            ..
                        } => {
                            let dp = down_pos.take().unwrap_or([sample.x, sample.y]);
                            let dt = down_time_s.take().unwrap_or(sample.time_s);
                            if hypot(sample.x - dp[0], sample.y - dp[1]) <= max_slop
                                && sample.time_s - dt <= max_duration_s
                            {
                                *taps_completed += 1;
                                *last_up_pos = Some([sample.x, sample.y]);
                                *last_up_time_s = Some(sample.time_s);
                                if *taps_completed >= required_taps {
                                    *pending_payload = Some(GesturePayload::Tap {
                                        x: sample.x,
                                        y: sample.y,
                                        taps: *taps_completed,
                                    });
                                    (true, true)
                                } else {
                                    (true, false)
                                }
                            } else {
                                (false, false)
                            }
                        }
                        _ => (false, false),
                    };
                    if !ok {
                        fail = true;
                    } else if reached && sequence_allows_in(&self.sequences, id) {
                        newly_qualified.push(id);
                    }
                }
                GestureSpec::LongPress { .. } => {
                    if rec.state.is_active() {
                        end = true;
                    } else {
                        fail = true;
                    }
                }
                GestureSpec::Pan { min_pointers, .. } => {
                    let old_centroid = centroid_of(&self.contacts, &rec.bound);
                    let was_active = rec.state.is_active();
                    rec.bound.remove(&key);
                    let remaining_len = rec.bound.len();
                    if was_active {
                        if remaining_len < usize::from(min_pointers) {
                            // Update velocity estimate with final position before ending.
                            if let (
                                Some(c),
                                SpecState::Pan {
                                    anchor_centroid,
                                    accumulated,
                                    tracker,
                                    last_velocity,
                                    ..
                                },
                            ) = (old_centroid, &mut rec.spec_state)
                            {
                                let tr_x = accumulated[0] + (c[0] - anchor_centroid[0]);
                                let tr_y = accumulated[1] + (c[1] - anchor_centroid[1]);
                                tracker.push(sample.time_s, Value::new(tr_x, tr_y));
                                let v = tracker.estimate(sample.time_s);
                                *last_velocity = [v.x, v.y];
                            }
                            end = true;
                        } else {
                            // Re-anchor smoothly on surviving pointers (zero jump, zero spike).
                            let new_centroid = centroid_of(&self.contacts, &rec.bound);
                            if let (
                                Some(prev),
                                Some(next),
                                SpecState::Pan {
                                    anchor_centroid,
                                    accumulated,
                                    cur_centroid,
                                    tracker,
                                    ..
                                },
                            ) = (old_centroid, new_centroid, &mut rec.spec_state)
                            {
                                accumulated[0] += prev[0] - anchor_centroid[0];
                                accumulated[1] += prev[1] - anchor_centroid[1];
                                *anchor_centroid = next;
                                *cur_centroid = next;
                                tracker.push(
                                    sample.time_s,
                                    Value::new(accumulated[0], accumulated[1]),
                                );
                            }
                        }
                    } else if remaining_len == 0 {
                        fail = true;
                    } else {
                        reanchor = true;
                    }
                }
                GestureSpec::Pinch { .. } | GestureSpec::Rotate { .. } => {
                    let was_active = rec.state.is_active();
                    rec.bound.remove(&key);
                    let has_survivor = !rec.bound.is_empty();
                    if was_active {
                        end = true;
                        survivor = Some(has_survivor);
                    } else if !has_survivor {
                        fail = true;
                    }
                }
            }
            if end {
                self.end_recognizer(id, sample.time_s, out);
                if let Some(has_survivor) = survivor {
                    if let Some(rec) = self.recognizers.get_mut(&id) {
                        rec.ended_with_survivor = has_survivor;
                    }
                }
            } else if fail {
                self.fail_recognizer(id, &mut newly_failed);
            } else if reanchor {
                self.reanchor_pan(id, sample.time_s);
            }
        }

        self.flush_waiters_for_failed(&newly_failed, sample.time_s, out);
        self.activate_qualified(&newly_qualified, sample.time_s, out);
    }

    pub(super) fn activate_qualified(
        &mut self,
        qualified: &[GestureId],
        now_s: f64,
        out: &mut Vec<GestureEvent>,
    ) {
        if qualified.is_empty() {
            return;
        }
        if qualified.len() == 1 {
            self.try_activate_one(qualified[0], now_s, out);
            return;
        }
        // Sort by deterministic tie-breaker: innermost hit_chain index, then Exclusive winner, then ascending GestureId.
        let mut sorted = qualified.to_vec();
        sorted.sort_by(|&a, &b| {
            self.hit_depth_of(a)
                .cmp(&self.hit_depth_of(b))
                .then_with(|| {
                    self.exclusive
                        .contains(&(b, a))
                        .cmp(&self.exclusive.contains(&(a, b)))
                })
                .then_with(|| a.cmp(&b))
        });

        for id in sorted {
            self.try_activate_one(id, now_s, out);
        }
    }

    fn try_activate_one(&mut self, id: GestureId, now_s: f64, out: &mut Vec<GestureEvent>) {
        if self
            .recognizers
            .get(&id)
            .is_none_or(|rec| rec.state != RecState::Possible)
            || !self.sequence_allows(id)
        {
            return;
        }
        if self.has_unfailed_dependency(id) {
            if let Some(rec) = self.recognizers.get_mut(&id) {
                rec.state = RecState::PendingRecognition;
            }
            self.untrack_timed(id);
            return;
        }
        self.begin_recognizer(id, now_s, out);
    }

    fn begin_recognizer(&mut self, id: GestureId, now_s: f64, out: &mut Vec<GestureEvent>) {
        // 1. Check competing recognizers on overlapping contacts.
        let bound = self.recognizers[&id].bound.clone();
        let competitors: Vec<GestureId> = self
            .recognizers
            .values()
            .filter(|other| other.id != id && !other.state.is_terminal())
            .filter(|other| {
                other.bound.iter().any(|k| bound.contains(k))
                    || self.exclusive.contains(&(id, other.id))
            })
            .map(|other| other.id)
            .collect();

        // Check if an already-active non-simultaneous recognizer blocks us (unless we explicitly have Exclusive(id, other)).
        for &other in &competitors {
            let other_active = self.recognizers[&other].state.is_active();
            if other_active
                && !self.can_coexist(id, other)
                && !self.exclusive.contains(&(id, other))
            {
                let mut failed = Vec::new();
                self.fail_recognizer(id, &mut failed);
                self.flush_waiters_for_failed(&failed, now_s, out);
                return;
            }
        }

        // Preempt losers BEFORE emitting winner::Began.
        let mut newly_failed = Vec::new();
        for other in competitors {
            if self.can_coexist(id, other) {
                continue;
            }
            let other_state = self.recognizers[&other].state;
            if other_state.is_active() && self.exclusive.contains(&(id, other)) {
                self.cancel_or_fail_recognizer(other, now_s, out);
                newly_failed.push(other);
            } else if matches!(
                other_state,
                RecState::Possible | RecState::PendingRecognition
            ) && !self.exclusive.contains(&(other, id))
            {
                self.fail_recognizer(other, &mut newly_failed);
            }
        }

        // 2. Also fail any RequireFailure waiter whose dependency just Began!
        if !self.require_failure.is_empty() {
            let waiters: Vec<GestureId> = self
                .require_failure
                .iter()
                .filter(|(_, dep)| *dep == id)
                .map(|(w, _)| *w)
                .collect();
            for w in waiters {
                if self.recognizers.get(&w).is_some_and(|r| {
                    matches!(r.state, RecState::Possible | RecState::PendingRecognition)
                }) {
                    self.fail_recognizer(w, &mut newly_failed);
                }
            }
        }

        // 3. Emit Began (and Ended immediately for discrete Tap).
        let (node, is_tap, payload) = {
            let rec = self.recognizers.get_mut(&id).unwrap();
            rec.state = RecState::Began;
            let payload = rec.current_payload(now_s);
            rec.last_payload = Some(payload);
            (
                rec.node,
                matches!(rec.spec, GestureSpec::Tap { .. }),
                payload,
            )
        };
        self.untrack_timed(id);
        if !self.require_failure.is_empty() {
            self.needs_reset_check = true;
        }
        out.push(GestureEvent {
            gesture_id: id,
            node,
            kind: GestureEventKind::Began,
            time_s: now_s,
            payload,
        });

        // 4. Unlock Sequence(id, second, OnFirstBegan) and re-anchor `second` at current contact position.
        if !self.sequences.is_empty() {
            let to_unlock: Vec<GestureId> = self
                .sequences
                .iter_mut()
                .filter(|s| s.first == id && matches!(s.mode, SequenceMode::OnFirstBegan))
                .map(|s| {
                    s.unlocked = true;
                    s.second
                })
                .collect();
            for second in to_unlock {
                self.reanchor_pan(second, now_s);
            }
        }

        if is_tap {
            self.end_recognizer(id, now_s, out);
        }

        self.flush_waiters_for_failed(&newly_failed, now_s, out);
    }

    fn end_recognizer(&mut self, id: GestureId, now_s: f64, out: &mut Vec<GestureEvent>) {
        let Some(rec) = self.recognizers.get_mut(&id) else {
            return;
        };
        if !rec.state.is_active() {
            return;
        }
        let node = rec.node;
        let payload = rec.current_payload(now_s);
        rec.state = RecState::Ended;
        rec.last_payload = Some(payload);
        retire_live_bound(&self.contacts, rec);
        self.untrack_timed(id);
        self.needs_reset_check = true;
        out.push(GestureEvent {
            gesture_id: id,
            node,
            kind: GestureEventKind::Ended,
            time_s: now_s,
            payload,
        });

        // Handle Sequence transitions on Ended.
        for seq in &mut self.sequences {
            if seq.first == id {
                match seq.mode {
                    SequenceMode::OnFirstBegan => {
                        seq.unlocked = false;
                    }
                    SequenceMode::OnFirstEnded { max_gap_s } => {
                        seq.unlocked = true;
                        seq.awaiting_deadline = Some(now_s + max_gap_s);
                    }
                }
            } else if seq.second == id {
                seq.unlocked = false;
                seq.awaiting_deadline = None;
            }
        }
    }

    pub(super) fn cancel_or_fail_recognizer(
        &mut self,
        id: GestureId,
        now_s: f64,
        out: &mut Vec<GestureEvent>,
    ) {
        let Some(rec) = self.recognizers.get_mut(&id) else {
            return;
        };
        if rec.state.is_terminal() {
            return;
        }
        let was_active = rec.state.is_active();
        let node = rec.node;
        let payload = rec
            .last_payload
            .unwrap_or_else(|| rec.current_payload(now_s));
        rec.state = if was_active {
            RecState::Cancelled
        } else {
            RecState::Failed
        };
        retire_live_bound(&self.contacts, rec);
        self.untrack_timed(id);
        self.needs_reset_check = true;
        if was_active {
            out.push(GestureEvent {
                gesture_id: id,
                node,
                kind: GestureEventKind::Cancelled,
                time_s: now_s,
                payload,
            });
        }

        // Cascade cancellation along active Sequence(id, second, OnFirstBegan).
        if !self.sequences.is_empty() {
            let cascade: Vec<GestureId> = self
                .sequences
                .iter_mut()
                .filter(|s| s.first == id)
                .map(|s| {
                    s.unlocked = false;
                    s.awaiting_deadline = None;
                    s.second
                })
                .collect();
            for second in cascade {
                if self
                    .recognizers
                    .get(&second)
                    .is_some_and(|r| r.state.is_active())
                {
                    self.cancel_or_fail_recognizer(second, now_s, out);
                }
            }
            self.lock_sequences_to(id);
        }
    }

    pub(super) fn fail_recognizer(&mut self, id: GestureId, newly_failed: &mut Vec<GestureId>) {
        let Some(rec) = self.recognizers.get_mut(&id) else {
            return;
        };
        if rec.state.is_terminal() || rec.state.is_active() {
            return;
        }
        rec.state = RecState::Failed;
        retire_live_bound(&self.contacts, rec);
        self.untrack_timed(id);
        self.needs_reset_check = true;
        newly_failed.push(id);
        self.lock_sequences_to(id);
    }

    fn lock_sequences_to(&mut self, id: GestureId) {
        for seq in &mut self.sequences {
            if seq.second == id {
                seq.unlocked = false;
                seq.awaiting_deadline = None;
            }
        }
    }

    pub(super) fn flush_waiters_for_failed(
        &mut self,
        failed: &[GestureId],
        now_s: f64,
        out: &mut Vec<GestureEvent>,
    ) {
        if failed.is_empty() || self.require_failure.is_empty() {
            return;
        }
        let waiters: Vec<GestureId> = self
            .require_failure
            .iter()
            .filter(|(_, dep)| failed.contains(dep))
            .map(|(w, _)| *w)
            .collect();
        for w in waiters {
            self.try_flush_pending(w, now_s, out);
        }
    }

    pub(super) fn try_flush_pending(
        &mut self,
        waiter: GestureId,
        now_s: f64,
        out: &mut Vec<GestureEvent>,
    ) {
        if self
            .recognizers
            .get(&waiter)
            .is_none_or(|r| r.state != RecState::PendingRecognition)
        {
            return;
        }
        if self.has_unfailed_dependency(waiter) {
            return;
        }
        let (is_tap, has_live_bound) = {
            let rec = &self.recognizers[&waiter];
            let live = rec.bound.iter().any(|k| self.is_contact_live(*k));
            (matches!(rec.spec, GestureSpec::Tap { .. }), live)
        };
        if is_tap || has_live_bound {
            self.begin_recognizer(waiter, now_s, out);
        } else {
            let mut f = Vec::new();
            self.fail_recognizer(waiter, &mut f);
            self.flush_waiters_for_failed(&f, now_s, out);
        }
    }

    /// Measures a pan that has not begun from where its contacts are now.
    fn reanchor_pan(&mut self, id: GestureId, now_s: f64) {
        let Some(rec) = self.recognizers.get_mut(&id) else {
            return;
        };
        let centroid = centroid_of(&self.contacts, &rec.bound);
        if let (
            Some(c),
            SpecState::Pan {
                down_centroid,
                anchor_centroid,
                accumulated,
                cur_centroid,
                tracker,
                last_velocity,
            },
        ) = (centroid, &mut rec.spec_state)
        {
            *down_centroid = Some(c);
            *anchor_centroid = c;
            *accumulated = [0.0, 0.0];
            *cur_centroid = c;
            tracker.reset();
            tracker.push(now_s, Value::ZERO);
            *last_velocity = [0.0, 0.0];
        }
    }

    pub(super) fn sequence_allows(&self, id: GestureId) -> bool {
        sequence_allows_in(&self.sequences, id)
    }

    fn first_latched_by_sequence(&self, id: GestureId) -> bool {
        self.sequences
            .iter()
            .any(|s| s.first == id && s.awaiting_deadline.is_some())
    }

    fn has_unfailed_dependency(&self, waiter: GestureId) -> bool {
        self.require_failure
            .iter()
            .filter(|(w, _)| *w == waiter)
            .any(|(_, dep)| {
                self.recognizers
                    .get(dep)
                    .is_some_and(|r| !matches!(r.state, RecState::Failed | RecState::Cancelled))
            })
    }

    fn can_coexist(&self, a: GestureId, b: GestureId) -> bool {
        if self.simultaneous.contains(&ordered_pair(a, b)) {
            return true;
        }
        self.sequences.iter().any(|s| {
            matches!(s.mode, SequenceMode::OnFirstBegan)
                && ((s.first == a && s.second == b) || (s.first == b && s.second == a))
        })
    }

    fn hit_depth_of(&self, id: GestureId) -> usize {
        let Some(rec) = self.recognizers.get(&id) else {
            return usize::MAX;
        };
        for k in rec.bound.as_slice() {
            if let Some(c) = self.contacts.get(&k.pointer_id).filter(|c| c.key == *k) {
                if let Some(pos) = c.hit_chain.iter().position(|&n| n == rec.node) {
                    return pos;
                }
            }
        }
        usize::MAX
    }

    fn is_contact_live(&self, key: ContactKey) -> bool {
        is_contact_live(&self.contacts, key)
    }

    fn prune_retired_contact(&mut self, key: ContactKey, candidates: &[GestureId]) {
        for &id in candidates {
            if let Some(rec) = self.recognizers.get_mut(&id) {
                let removed = rec.retired.remove(&key);
                rec.bound.remove(&key);
                if removed && rec.state.is_terminal() && rec.retired.is_empty() {
                    self.needs_reset_check = true;
                }
            }
        }
    }

    pub(super) fn reset_ready_recognizers(&mut self) {
        if !self.needs_reset_check {
            return;
        }
        self.needs_reset_check = false;
        let mut blocked = Vec::new();
        if !self.require_failure.is_empty() {
            for &(w, d) in &self.require_failure {
                if self
                    .recognizers
                    .get(&w)
                    .is_some_and(|r| r.state == RecState::PendingRecognition)
                    && !blocked.contains(&d)
                {
                    blocked.push(d);
                }
            }
        }
        for rec in self.recognizers.values_mut() {
            if rec.state.is_terminal() && rec.retired.is_empty() && !blocked.contains(&rec.id) {
                rec.reset_cycle();
            }
        }
    }
}

fn sequence_allows_in(sequences: &[SequenceEdge], id: GestureId) -> bool {
    sequences
        .iter()
        .filter(|s| s.second == id)
        .all(|s| s.unlocked)
}

fn is_contact_live(contacts: &BTreeMap<u32, ActiveContact>, key: ContactKey) -> bool {
    contacts.get(&key.pointer_id).is_some_and(|c| c.key == key)
}

fn retire_live_bound(contacts: &BTreeMap<u32, ActiveContact>, rec: &mut Recognizer) {
    let prev = std::mem::take(&mut rec.bound);
    for &k in prev.as_slice() {
        if is_contact_live(contacts, k) {
            rec.retired.insert(k);
        }
    }
}

fn centroid_of(contacts: &BTreeMap<u32, ActiveContact>, keys: &ContactSet) -> Option<[f64; 2]> {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0usize);
    for k in keys.as_slice() {
        if let Some(c) = contacts.get(&k.pointer_id).filter(|c| c.key == *k) {
            sx += c.x;
            sy += c.y;
            n += 1;
        }
    }
    (n > 0).then(|| [sx / n as f64, sy / n as f64])
}

fn emit_changed(rec: &mut Recognizer, time_s: f64, out: &mut Vec<GestureEvent>) {
    rec.state = RecState::Changed;
    let payload = rec.current_payload(time_s);
    rec.last_payload = Some(payload);
    out.push(GestureEvent {
        gesture_id: rec.id,
        node: rec.node,
        kind: GestureEventKind::Changed,
        time_s,
        payload,
    });
}

fn pair_contacts(
    contacts: &BTreeMap<u32, ActiveContact>,
    pair: [ContactKey; 2],
) -> Option<(&ActiveContact, &ActiveContact)> {
    let a = contacts
        .get(&pair[0].pointer_id)
        .filter(|c| c.key == pair[0])?;
    let b = contacts
        .get(&pair[1].pointer_id)
        .filter(|c| c.key == pair[1])?;
    Some((a, b))
}

fn pair_focal_span(
    contacts: &BTreeMap<u32, ActiveContact>,
    pair: [ContactKey; 2],
) -> Option<([f64; 2], f64)> {
    let (a, b) = pair_contacts(contacts, pair)?;
    Some((
        [(a.x + b.x) * 0.5, (a.y + b.y) * 0.5],
        hypot(b.x - a.x, b.y - a.y),
    ))
}

fn pair_geometry(
    contacts: &BTreeMap<u32, ActiveContact>,
    pair: [ContactKey; 2],
) -> Option<([f64; 2], f64, f64)> {
    let (a, b) = pair_contacts(contacts, pair)?;
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    Some((
        [(a.x + b.x) * 0.5, (a.y + b.y) * 0.5],
        hypot(dx, dy),
        libm::atan2(dy, dx),
    ))
}
