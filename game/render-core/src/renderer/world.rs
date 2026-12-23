//! The renderer's reading of a simulation's poses and looks after a present.

use super::*;

impl Renderer {
    pub(crate) fn write_present_run<const SPATIAL: bool>(
        &mut self,
        start: u32,
        values: &[WorldPose],
        breaks: bool,
    ) {
        let (at, len, faults) = (start as usize, values.len(), self.faults);
        let notify = self.state.sub_count > 0
            && (at < self.state.world_sub.len() || at < self.state.extra[0].len());
        if notify && self.state.logical[0].len() < at + len {
            self.state.logical[0].resize(at + len, Pose::IDENTITY);
        }
        let (state, slots, counters) = (&mut self.state, &mut self.slots, &mut self.counters);
        #[cfg(debug_assertions)]
        let repeat_first = faults & (1 << RenderFault::PoseRunRepeatsFirst as u32) != 0;
        let marked = self
            .poses
            .write_entity_run(start, len as u32, breaks, |dst| {
                let poses = values.iter().map(|value| {
                    #[cfg(debug_assertions)]
                    let value = if repeat_first { &values[0] } else { value };
                    &value.0
                });
                let mut notify_slot = |k: usize, pose: &Pose| {
                    let slot = (at + k) as u32;
                    if state.used(slot) {
                        let equal = state.logical[0][at + k] == *pose;
                        if breaks || !equal {
                            state.notify::<SPATIAL>((slot, equal), pose, slots, counters, faults);
                        }
                        state.logical[0][at + k] = *pose;
                        if cfg!(debug_assertions) {
                            counters.logical_pose_writes += 1;
                        }
                    }
                };
                #[cfg(target_arch = "wasm32")]
                {
                    crate::poses::encode_run(values, dst);
                    #[cfg(debug_assertions)]
                    if repeat_first {
                        dst.as_chunks_mut::<{ crate::poses::POSE_BYTES }>()
                            .0
                            .fill(crate::poses::encode(&values[0].0));
                    }
                    if notify {
                        for (k, pose) in poses.enumerate() {
                            notify_slot(k, pose);
                        }
                    }
                }
                #[cfg(not(target_arch = "wasm32"))]
                for (k, (pose, out)) in poses
                    .zip(dst.as_chunks_mut::<{ crate::poses::POSE_BYTES }>().0)
                    .enumerate()
                {
                    if notify {
                        notify_slot(k, pose);
                    }
                    *out.first_chunk_mut().unwrap() = crate::poses::encode(pose);
                }
            });
        self.counters.bytes_uploaded += marked;
        self.counters.poses_written += len as u64;
    }

    /// Syncs a refreshed view and appends the IDs affected by shared allocations.
    /// World-scoped changes advance the renderer's view epoch.
    pub fn sync_view(&mut self, sim: &Sim, view: &View, affected: &mut Vec<ViewId>) {
        self.read(sim, &mut std::iter::once(view), Some(affected));
    }

    /// The common revision of all the renderer's views.
    pub fn view_epoch(&self) -> u64 {
        self.epoch
    }

    /// Reads the simulation's poses and looks.
    pub(super) fn read_world(&mut self, sim: &Sim, same: bool, affected: Option<&mut Vec<ViewId>>) {
        let looks = sim.looks();
        // A restore rereads every look and breaks every replaced pose.
        let over = !same || looks.starts_over(self.serial);
        if over || sim.tick() != self.tick || self.fault(RenderFault::CountsPresents) {
            self.poses.turn();
        }
        if !same {
            self.lifetime = Some(sim.lifetime().clone());
            self.revision = Revision(0);
            // A producer that reads poses is told of each one a restore puts back.
            if self.state.sub_count > 0 {
                for i in 0..self.state.logical[0].len() {
                    if self.state.logical[0][i] != Pose::IDENTITY && self.state.used(i as u32) {
                        self.moved(i as u32, &Pose::IDENTITY, false);
                    }
                }
            }
            self.poses.forget_entities();
            self.state.logical[0].fill(Pose::IDENTITY);
        }
        let world = sim.world();
        let wants_poses = self.state.sub_count > 0
            || self
                .slots
                .iter()
                .any(|s| s.registered.wants_poses || s.registered.pose_order.is_some());
        let mut breaks = std::mem::take(&mut self.breaks);
        breaks.clear();
        breaks.extend(looks.breaks().iter().map(|entity| entity.index));
        exact_game_core::data::shared_sort_by_key_with(&mut breaks, &mut self.sort, |&i| i as u64);
        breaks.dedup();
        let pages = world.pages::<WorldPose>();
        #[cfg(debug_assertions)]
        if self.fault(RenderFault::RemovedSpans) {
            for (page, span) in world.changed_pages::<WorldPose>(self.revision) {
                for row in span {
                    std::hint::black_box(pages.page(page).and_then(|p| p.get(row)));
                    self.counters.pose_rows_visited += 1;
                }
            }
        }
        let uncounted_absences = self.fault(RenderFault::UncountedPoseAbsences);
        #[cfg(debug_assertions)]
        let allocator_probe = self.fault(RenderFault::PoseAllocatorPerRow);
        #[cfg(debug_assertions)]
        let presence_probe = self.fault(RenderFault::PosePresencePerRow);
        let all_present = self.fault(RenderFault::PoseDenseAllPresent);
        let linear = self.fault(RenderFault::LinearBreakSearch);
        let slot_by_slot = linear
            || self.fault(RenderFault::PoseRunSlotBySlot)
            || self.fault(RenderFault::PhysicalPoseComparison)
            || self.fault(RenderFault::ProbeEveryMover)
            || self.fault(RenderFault::InstanceTakesEntitySlot);
        #[cfg(debug_assertions)]
        if self.fault(RenderFault::UploadWhole) {
            world.query::<&WorldPose>().for_each_entity(|e, pose| {
                if cfg!(debug_assertions) {
                    self.counters.pose_rows_visited += 1;
                }
                let broken = break_search(&breaks, e.index, linear).0;
                self.write_entity_pose(e.index, pose.0, over || broken, wants_poses);
            });
        }
        let mut unmarked = if self.fault(RenderFault::BreakMarksOnly)
            || self.fault(RenderFault::BreakSecondTraversal)
        {
            &[][..]
        } else {
            breaks.as_slice()
        };
        if !self.fault(RenderFault::UploadWhole) {
            let (per, mut break_at) = (pages.rows(), 0);
            for (number, words, whole) in pages.changed(self.revision) {
                if !unmarked.is_empty() {
                    self.settle_breaks(&pages, &mut unmarked, Some((number, &words)), wants_poses);
                }
                let page = pages.page(number);
                // Sixteen changed rows amortize run dispatch on a partial page.
                let dense = !slot_by_slot
                    && (whole || words.iter().map(|w| w.count_ones()).sum::<u32>() >= 16);
                let mut visit = |index: u32, values: &[WorldPose]| {
                    let present = !values.is_empty();
                    let count = values.len().max(1) as u32;
                    #[cfg(debug_assertions)]
                    if allocator_probe {
                        for index in index..index + count {
                            std::hint::black_box(world.alive(exact_game_core::Entity {
                                index,
                                generation: 0,
                            }));
                        }
                    }
                    #[cfg(debug_assertions)]
                    if presence_probe {
                        for index in index..index + count {
                            std::hint::black_box(pages.get(index));
                        }
                    }
                    if (!dense || !present && !uncounted_absences) && cfg!(debug_assertions) {
                        self.counters.pose_rows_visited += 1;
                    }
                    if !present {
                        if !self.fault(RenderFault::KeepsRemovedPose) && self.poses.holds(index) {
                            if wants_poses {
                                self.moved(index, &Pose::IDENTITY, false);
                            }
                            self.write_pose(index, Pose::IDENTITY, true);
                        }
                    } else if slot_by_slot {
                        let pose = pages.get(index).expect("a present marked pose").0;
                        let broken = break_search(&breaks, index, linear).0;
                        self.write_entity_pose(index, pose, over || broken, wants_poses);
                    } else {
                        let first = index;
                        let mut index = index;
                        let end = index + count;
                        while index < end {
                            while break_at < breaks.len() && breaks[break_at] < index {
                                break_at += 1;
                            }
                            let broken = over || breaks.get(break_at) == Some(&index);
                            let next = if over {
                                end
                            } else if broken {
                                index + 1
                            } else {
                                end.min(breaks.get(break_at).copied().unwrap_or(end))
                            };
                            let run = &values[(index - first) as usize..(next - first) as usize];
                            if let Some(hooks) = self.culling {
                                (hooks.write_run)(self, index, run, broken);
                            } else {
                                self.write_present_run::<false>(index, run, broken);
                            }
                            index = next;
                        }
                    }
                };
                for (w, &word) in words[..per / 64].iter().enumerate() {
                    let presence = page.as_ref().map_or(0, |p| p.word(w));
                    let mut bits = if dense { word & !presence } else { word };
                    while bits != 0 {
                        let row = bits.trailing_zeros() as usize;
                        visit(
                            (number * per + w * 64 + row) as u32,
                            if presence >> row & 1 != 0 {
                                std::slice::from_ref(
                                    page.as_ref()
                                        .unwrap()
                                        .get(w * 64 + row)
                                        .expect("a present marked pose"),
                                )
                            } else {
                                &[]
                            },
                        );
                        bits &= bits - 1;
                    }
                }
                if dense {
                    if let Some(page) = page {
                        let mut copy = |range| {
                            page.for_each_run(range, |row, values| {
                                visit((number * per + row) as u32, values);
                            })
                        };
                        if whole || all_present {
                            copy(0..per);
                        } else {
                            let mut run = 0..0;
                            for (w, &word) in words[..per / 64].iter().enumerate() {
                                let mut bits = word;
                                while bits != 0 {
                                    let bit = bits.trailing_zeros() as usize;
                                    let len = (bits >> bit).trailing_ones() as usize;
                                    let start = w * 64 + bit;
                                    if run.end != start {
                                        if !run.is_empty() {
                                            copy(run);
                                        }
                                        run = start..start;
                                    }
                                    run.end = start + len;
                                    bits &= !(u64::MAX >> (64 - len) << bit);
                                }
                            }
                            if !run.is_empty() {
                                copy(run);
                            }
                        }
                    }
                }
            }
        }
        if !unmarked.is_empty() {
            self.settle_breaks(&pages, &mut unmarked, None, wants_poses);
        }
        #[cfg(debug_assertions)]
        if self.fault(RenderFault::BreakSecondTraversal) && !breaks.is_empty() {
            let per = pages.rows();
            let mut changed = pages.changed(self.revision).peekable();
            for &index in &breaks {
                let page = index as usize / per;
                while changed.peek().is_some_and(|(n, _, _)| *n < page) {
                    changed.next();
                }
                let row = index as usize % per;
                let marked = changed.peek().is_some_and(|(n, words, _)| {
                    *n == page && words[row / 64] >> (row % 64) & 1 != 0
                });
                if !marked {
                    if cfg!(debug_assertions) {
                        self.counters.pose_rows_visited += 1;
                    }
                    if let Some(pose) = pages.get(index) {
                        self.write_entity_pose(index, pose.0, true, wants_poses);
                    }
                }
            }
        }
        self.breaks = breaks;
        drop(pages);
        self.revision = world.revision();
        let since = same.then_some(self.serial);
        let previous_tick = same.then_some(self.tick);
        {
            // A producer that refuses a look unwinds with the known rows put back.
            let known = &mut Known {
                known: std::mem::take(&mut self.known),
                renderer: self,
            };
            known.renderer.read_looks(
                None,
                looks,
                since,
                &mut known.known,
                over,
                LookSource {
                    world: &world,
                    previous_tick,
                    restart: None,
                    affected,
                },
            );
        }
        (self.serial, self.tick) = (looks.serial(), sim.tick());
    }

    pub(super) fn read_seat(
        &mut self,
        sim: &Sim,
        view: &View,
        over: bool,
        id: ViewId,
        (seat, affected): (&mut Seat, Option<&mut Vec<ViewId>>),
    ) {
        let breaks = !self.fault(RenderFault::OverlayKeepsHistory)
            && (over || seat.presentation.as_ref() != view.presentation_generation());
        let before = self.counters;
        let (looks, whole) = (view.looks(), self.fault(RenderFault::OverlayReadWhole));
        let (reset, changed) = self.post.map_or((false, true), |(_, hooks)| {
            (hooks.check)(self, sim, view, seat)
        });
        let reset = reset || breaks;
        seat.presentation = view.presentation_generation().cloned();
        let was = (
            seat.pixels,
            seat.scale.to_bits(),
            seat.safe_area,
            seat.camera,
            seat.before,
        );
        seat.pixels = view.size_pixels();
        seat.scale = view.scale();
        seat.safe_area = view.safe_area();
        let moved = self.slots.iter().any(|s| {
            s.moved.binary_search_by_key(&Some(id), |m| m.0).is_ok()
                || s.store
                    .pending
                    .get(ScopeKey(Some(id)))
                    .is_some_and(|pending| !pending.is_empty())
        });
        let restart = Some(crate::producer::WorldRestart {
            looks: sim.looks(),
            lifetime: sim.lifetime(),
            cursor: &seat.world,
        });
        if seat.serial != Some(looks.serial()) || whole || moved || reset {
            let since = seat.serial.filter(|_| !whole && !reset);
            self.read_looks(
                Some(id),
                looks,
                since,
                &mut seat.known,
                breaks,
                LookSource {
                    world: &sim.world(),
                    previous_tick: seat.tick,
                    restart,
                    affected,
                },
            );
            seat.serial = Some(looks.serial());
        }
        seat.tick = Some(sim.tick());
        if let Some(cursor) = seat.world.get_mut() {
            cursor.record(sim.lifetime(), sim.looks().serial());
        }
        (seat.camera, seat.before) = view
            .camera()
            .map_or((None, None), |(now, before)| (Some(*now), before.copied()));
        seat.rig_moving = view.rig_moving();
        if let Some((_, hooks)) = self.post {
            (hooks.schedule)(self, id, seat);
        }
        if (self.counters != before && (changed || moved))
            || was
                != (
                    seat.pixels,
                    seat.scale.to_bits(),
                    seat.safe_area,
                    seat.camera,
                    seat.before,
                )
        {
            seat.epoch += 1;
        }
    }

    /// Reads the rows of one look store that changed since `since`, or every row
    /// when the store started over, and has each row's producer draw it. `known`
    /// is the rows a producer was given: when the store started over, each is
    /// given again, with its value now or as gone.
    pub(super) fn read_looks(
        &mut self,
        scope: Scope,
        looks: &Looks,
        since: Option<u64>,
        known: &mut OrderedSet<(Owner, u64)>,
        breaks: bool,
        source: LookSource<'_>,
    ) {
        let LookSource {
            world,
            previous_tick,
            restart,
            affected,
        } = source;
        let tick = world.tick();
        let over = since.is_none_or(|since| looks.starts_over(since));
        let given = match over {
            true => std::mem::take(known),
            false => OrderedSet::new(),
        };
        let mut rows = Rows::new();
        for (owner, look) in given.iter() {
            rows.push(&self.producer_of, LookRow::Known(owner, *look));
        }
        // A removed row stays known until its producer has drawn it gone.
        let mut has_removed = false;
        for change in looks.changes(since.unwrap_or(0)) {
            if change.look() != Place::ID && !self.producer_of.contains_key(change.look()) {
                continue;
            }
            match change.change() {
                Change::Added => drop(known.insert((change.owner().clone(), change.look()))),
                Change::Removed => has_removed = true,
                Change::Changed => {}
            }
            rows.push(&self.producer_of, LookRow::Changed(change));
        }
        if over {
            for rows in &mut rows.by {
                exact_game_core::data::shared_sort_by_with(rows, &mut self.sort, |a, b| {
                    a.order().cmp(&b.order())
                });
                rows.dedup_by(|a, b| a.key() == b.key());
            }
        }
        // With no changed look, a producer is still synced when one of its owners moved.
        let run = || {
            if rows.by.iter().all(Vec::is_empty)
                && rows.placed.is_empty()
                && self.slots.iter().all(|slot| {
                    slot.moved.is_empty() && !(scope.is_some() && slot.registered.post.is_some())
                })
                && !self.fault(RenderFault::ProbeEveryMover)
            {
                self.reorder_scope(scope);
                return;
            }
            self.draw_looks(
                scope,
                looks,
                rows,
                breaks,
                (
                    false,
                    over,
                    crate::producer::RestartRead {
                        world: restart,
                        since,
                    },
                ),
                (tick, previous_tick, Some(world), affected),
            );
            self.reorder_scope(scope);
        };
        if over {
            // The rows taken to be given again are put back when the draw unwinds.
            let unwound = &mut Given {
                known,
                given: &given,
                drawn: false,
            };
            run();
            unwound.drawn = true;
        } else {
            run();
            if has_removed {
                for change in looks.changes(since.unwrap_or(0)) {
                    if change.look() != Place::ID && !self.producer_of.contains_key(change.look()) {
                        continue;
                    }
                    match change.change() {
                        Change::Added => {
                            known.insert((change.owner().clone(), change.look()));
                        }
                        Change::Removed => {
                            known.remove(&(change.owner().clone(), change.look()));
                        }
                        Change::Changed => {}
                    }
                }
            }
        }
    }
}

/// The rows a producer was given, put back in the renderer when the read of the
/// world's looks returns or unwinds.
struct Known<'r> {
    renderer: &'r mut Renderer,
    known: OrderedSet<(Owner, u64)>,
}

impl Drop for Known<'_> {
    fn drop(&mut self) {
        self.renderer.known = std::mem::take(&mut self.known);
    }
}

/// The rows taken to be given again when a look store started over: put back
/// in `known` when the draw unwinds before it is done.
struct Given<'k, 'g> {
    known: &'k mut OrderedSet<(Owner, u64)>,
    given: &'g OrderedSet<(Owner, u64)>,
    drawn: bool,
}

impl Drop for Given<'_, '_> {
    fn drop(&mut self) {
        // Only a build whose panics unwind reaches here with the draw unfinished.
        if cfg!(panic = "unwind") && !self.drawn {
            for key in self.given.iter() {
                self.known.insert(key.clone());
            }
        }
    }
}
