//! Scroll and observation handling for `CoreEngine` (split from `input.rs` to stay under the
//! 1,500-line source cap).
use super::*;
use exact_core_plan::lists::WindowTarget;
use exact_plan::EventKind::{Reachend, Reachstart, Scroll, Scrollend};

fn finite(field: &str) -> Option<f64> {
    field.parse::<f64>().ok().filter(|n| n.is_finite())
}

#[derive(Clone, Copy)]
struct ScrollOutcome {
    position: ScrollPosition,
    #[cfg(any(not(exact_native), not(exact_core_product)))]
    scrollend: Option<(u32, bool)>,
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Read the retained host offset after a refused scroll without sending another input.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn probe_window_position(&self, node: u32) -> Option<ScrollPosition> {
        let (session, id) = self.mounted_node(node)?;
        let (offset, maximum) = session.observed_window_position(id)?;
        Some(ScrollPosition { offset, maximum })
    }

    /// A desktop host with no pending input can move a buffered list in place.
    #[cfg(not(exact_core_no_std))]
    pub fn move_quiet_window(&mut self, node: u32, offset: f64) -> bool {
        if const { SELECT & WINDOWS == 0 } {
            return false;
        }
        let Some((session, id)) = self.mounted_node(node) else {
            return false;
        };
        let within = |(_, max)| (0.0..=max).contains(&offset);
        if self.covers(id, node) || !session.window_position(id).is_some_and(within) {
            return false;
        }
        let moved = self.session.as_mut().unwrap().move_quiet_window(id, offset);
        if moved {
            self.view.forget_frames();
        }
        moved
    }

    /// Safe scroll-offset interval over which active drag/deceleration frames
    /// need not wake the engine.
    pub fn scroll_quiet_interval(&self, node: u32) -> Option<(f64, f64)> {
        let (session, id) = self.mounted_node(node)?;
        let (kind, _) = self.view.sites.site(session.core(), id)?;
        if kind != Kind::Scroll || session.handler(id, EventKind::Scroll).is_some() {
            return None;
        }
        if const { SELECT & WINDOWS != 0 } && session.window_position(id).is_some() {
            return session.window_quiet_interval(id);
        }
        Some((f64::NEG_INFINITY, f64::INFINITY))
    }

    #[cfg(exact_native)]
    pub fn scroll_coast_interval(&self, node: u32) -> Option<(f64, f64)> {
        let (session, id) = self.mounted_node(node)?;
        session.window_coast_interval(id)
    }

    /// Resolve one freshly mounted button in a keyed list. A recycled
    /// position alone cannot identify the row the user pressed.
    #[cfg(not(exact_core_no_std))]
    pub fn list_press_target(
        &self,
        owner: u32,
        generation: u32,
        index: usize,
        key: &exact_core_plan::lists::program::RowKey,
    ) -> Option<(u32, u32)> {
        let session = self.session.as_ref()?;
        let reader = session.reader();
        let list = reader.resolve(owner)?;
        if self.slot_generation(list)? != generation || self.covers(list, owner) {
            return None;
        }
        let rows = reader.child_order(list);
        for n in 0..rows.len() {
            let row = rows.get(n)?;
            let children = reader.child_order(row);
            if children.len() != 1 {
                continue;
            }
            let button = children.get(0)?;
            let Some((value, i)) = session.repeated_item(button) else {
                continue;
            };
            if i != index {
                continue;
            }
            let node = reader.number(button)?;
            if !key.matches(value)
                || self.view.slot_inert(&reader, button)
                || self.view.slot_disabled(&reader, button)
                || self.covers(button, node)
                || session
                    .handler(button, exact_plan::EventKind::Press)
                    .is_none()
            {
                return None;
            }
            return Some((node, self.slot_generation(button)?));
        }
        None
    }

    /// Settle an initial or resized virtualized viewport on its engine owner,
    /// before freezing the revision. No additional host input or action fires.
    pub fn prepare_list_viewports(&mut self) -> Result<(), Verdict> {
        if const { SELECT & exact_core_plan::WINDOWS == 0 } {
            return Ok(());
        }
        // A linked AppKit worker prepares the target window once in place_lists.
        #[cfg(all(exact_native, exact_host_appkit))]
        if self.view.places_lists.is_some() {
            return Ok(());
        }
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        if !self.view.status.has_scene(session.core()) {
            return Ok(());
        }
        for id in session.virtualized_list_slots() {
            self.prepare_list_viewport(id, false)?;
        }
        Ok(())
    }

    fn prepare_list_viewport(&mut self, id: SlotId, placing: bool) -> Result<(), Verdict> {
        let session = self.session.as_mut().ok_or(Verdict::Ended)?;
        // Read the initial scrollTop before marking it as a reveal that supersedes the end.
        let mut preparation = session.window_preparation(id);
        if placing {
            #[cfg(exact_host_appkit)]
            session.note_list_top(id);
            preparation = session.list_preparation(id).or(preparation);
        }
        if let Some((offset, target)) = preparation {
            self.scroll_window(id, target, offset, &mut Vec::new())?;
        }
        Ok(())
    }

    /// Leave keyed reveals in the committed command stream. The display
    /// applies them after replacing the rows and owns the scroll offset.
    #[cfg(feature = "display-list-seek")]
    pub fn deliver_list_seeks(&mut self) {
        self.window.display_list_seek = true;
    }

    /// Read the list anchor after measuring the rows in the current window.
    #[cfg(feature = "display-list-seek")]
    pub fn display_list_offset(&self, node: u32) -> Option<f64> {
        let (session, id) = self.mounted_node(node)?;
        Some(session.observed_window_position(id)?.0)
    }

    /// Resolve a keyed row in the current scene, including an enclosing row
    /// when the same list occurs more than once.
    pub fn display_row(
        &self,
        list: &str,
        key: &exact_plan::Value,
        outer: Option<&exact_plan::Value>,
    ) -> Option<(u32, f64, f64)> {
        let (slot, top, height) = self.session.as_ref()?.window_row(list, key, outer)?;
        Some((self.view.numbers.held(slot)?, top, height))
    }

    /// A list's logical row count and end tolerance, for a host's native inset rules.
    /// Its placement reaches the host as scene requests (LLP 1172.002.001).
    pub fn list_rows(&self, node: u32) -> Option<exact_core_plan::ListRows> {
        if const { SELECT & exact_core_plan::WINDOWS == 0 } {
            return None;
        }
        let (session, id) = self.mounted_node(node)?;
        session.list_rows(id)
    }

    /// Mark whether subsequent scroll reports come from active user interaction.
    pub fn set_scroll_interactive(&mut self, _active: bool) {
        #[cfg(exact_native)]
        {
            self.view.scroll_live = _active;
        }
    }

    /// Measure each viewport at its intended position before running the planner
    /// (LLP 1172.002.001). A changed request needs a full projection.
    #[cfg(exact_native)]
    pub(crate) fn place_lists(&mut self, offer_end: bool) -> Result<bool, Verdict> {
        if const { !exact_core_plan::PLACES || SELECT & exact_core_plan::WINDOWS == 0 } {
            return Ok(false);
        }
        let (Some(session), Some(pixel)) = (self.session.as_ref(), self.view.places_lists) else {
            // UIKit can leave the offset at zero even when no placement consumer is linked.
            #[cfg(target_os = "ios")]
            self.prepare_list_viewports()?;
            return Ok(false);
        };
        // A later list can refuse measurement. Issue no sequence until
        // every list in this projection has completed preparation.
        let lists = session.virtualized_list_slots();
        for &id in &lists {
            self.prepare_list_viewport(id, true)?;
        }
        let session = self.session.as_mut().ok_or(Verdict::Ended)?;
        let mut moved = false;
        for id in lists {
            moved |= session.publish_list(id, pixel, offer_end);
        }
        Ok(moved)
    }

    /// Apply placement requests to the session's windowed lists: the host consumes
    /// them (LLP 1172.002.001), and `pixel` is its points per physical pixel, or
    /// zero when unknown. A host that does not leaves every list as it reports.
    #[cfg(exact_native)]
    pub fn set_list_placement(&mut self, on: bool, pixel: f64) {
        let pixel = if pixel.is_finite() && pixel > 0. {
            pixel
        } else {
            exact_core_plan::PLACEMENT_PIXEL
        };
        self.view.places_lists = on.then_some(pixel);
    }

    /// A host's answer to a list's placement request, as
    /// `sequence epoch run applied offset cancelled` (LLP 1172.002.001 D2).
    #[cfg(exact_native)]
    fn placed(&mut self, record: Observation, text: &str) -> Verdict {
        if const { !exact_core_plan::PLACES || SELECT & exact_core_plan::WINDOWS == 0 }
            || self.view.places_lists.is_none()
        {
            return Verdict::Dropped;
        }
        let mut fields = text.split(' ');
        let mut next = || finite(fields.next()?);
        let (Some(sequence), Some(epoch), Some(run), Some(applied), Some(offset), Some(cancelled)) =
            (next(), next(), next(), next(), next(), next())
        else {
            return Verdict::Dropped;
        };
        let whole = |n: f64| (0. ..=f64::from(u32::MAX)).contains(&n) && f64::from(n as u32) == n;
        if !whole(sequence) || !whole(epoch) || !whole(run) || !matches!(cancelled, 0. | 1.) {
            return Verdict::Dropped;
        }
        let ack = exact_core_plan::PlacementAck {
            sequence: sequence as u32,
            epoch: epoch as u32,
            run: run as u32,
            applied,
            offset,
            cancelled: cancelled == 1.,
        };
        let Some(session) = self.session.as_mut() else {
            return Verdict::Ended;
        };
        let Some(id) =
            session.shown_target(&self.view.numbers, record.node, record.node_generation)
        else {
            return Verdict::Dropped;
        };
        let ack = ack.restore_scene_total(session.list_request(id));
        let (changed, resume) = session.acknowledge_list(id, ack);
        if changed || resume.is_some() {
            self.view.status.changed(false);
        }
        if let Some(offset) = resume {
            if let Err(verdict) =
                self.scroll_window(id, WindowTarget::Prepare(None), offset, &mut Vec::new())
            {
                return verdict;
            }
        }
        Verdict::Accepted
    }

    /// The axis of a scalar host observation (LLP 1172.002 E7). A measured
    /// list reports its vertical window even when a row overflows sideways.
    pub fn reports_scroll_x(&self, node: u32) -> bool {
        let listener = || {
            let (session, id) = self.mounted_node(node)?;
            session.handler(id, Scroll)?;
            if SELECT & exact_core_plan::WINDOWS != 0 && session.window_position(id).is_some() {
                return None;
            }
            session.core().computed_style(id)
        };
        SELECT & exact_core_plan::SCROLL_ACTIONS != 0
            && listener().is_some_and(|s| s.horizontal_scroll())
    }

    // A scroll or edge action can retire the original row. Hostless input
    // also checks that the target is still interactive before delivery.
    fn scrollend_target(&self, node: u32, generation: u32, hostless: bool) -> Option<SlotId> {
        let session = self.session.as_ref()?;
        let id = session.shown_target(&self.view.numbers, node, generation)?;
        if hostless && (self.view.slot_inert(&session.reader(), id) || self.covers(id, node)) {
            return None;
        }
        session.handler(id, Scrollend).map(|_| id)
    }

    pub(crate) fn scroll_event(
        &mut self,
        node: u32,
        motion: ScrollMotion,
        writes: &mut Vec<Write>,
    ) -> Result<Option<ScrollPosition>, Verdict> {
        #[cfg(any(not(exact_native), not(exact_core_product)))]
        let writes_before = writes.len();
        let Some(outcome) = self.scroll(node, motion, None, writes)? else {
            return Ok(None);
        };
        #[cfg(any(not(exact_native), not(exact_core_product)))]
        if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 } {
            if let Some((generation, prior_action)) = outcome.scrollend {
                if let Some(id) = self.scrollend_target(node, generation, true) {
                    let refused_before = self.log.refused.len();
                    let verdict = self.deliver_action(id, Scrollend, None, writes);
                    if verdict != Verdict::Accepted {
                        // Reopening a checkpoint must retain an earlier scroll or edge commit.
                        if !prior_action && writes.len() <= writes_before {
                            return Err(verdict);
                        }
                        self.log.refused.truncate(refused_before);
                    }
                }
            }
        }
        Ok(Some(outcome.position))
    }

    fn scroll(
        &mut self,
        node: u32,
        motion: ScrollMotion,
        native_range: Option<(f64, bool)>,
        writes: &mut Vec<Write>,
    ) -> Result<Option<ScrollOutcome>, Verdict> {
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let native_maximum = native_range.map(|(maximum, _)| maximum);
        let reader = session.reader();
        let id = self
            .view
            .numbers
            .resolve(&reader, node)
            .ok_or(Verdict::AppRefused)?;
        if !matches!(
            self.view.sites.site(session.core(), id),
            Some((Kind::Scroll, _))
        ) {
            return Err(Verdict::AppRefused);
        }
        if self.covers(id, node) {
            return Err(Verdict::Dropped);
        }
        #[cfg(exact_native)]
        if !self.view.covered_headers.is_empty() {
            let parents =
                core::iter::successors(Some(id), |&slot| reader.get(slot)?.layout?.parent);
            let leaving: Vec<_> = parents
                .filter(|slot| self.view.covered_headers.remove(slot))
                .collect();
            if !leaving.is_empty() {
                let session = self.session.as_mut().ok_or(Verdict::Ended)?;
                let _ = session.set_covered_headers(&leaving, &[]);
            }
        }
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        // Handlers are site-static per mounted generation, so skip reader lookups without scrollend.
        #[cfg(any(not(exact_native), not(exact_core_product)))]
        let scrollend_generation = if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 }
            && self.hostless_input()
            && session.handler(id, Scrollend).is_some()
        {
            Some(self.slot_generation(id).ok_or(Verdict::AppRefused)?)
        } else {
            None
        };
        #[cfg(all(exact_native, exact_core_product))]
        let outcome = |position, _, _| ScrollOutcome { position };
        #[cfg(any(not(exact_native), not(exact_core_product)))]
        let outcome = |position, moved, prior_action| ScrollOutcome {
            position,
            scrollend: scrollend_generation
                .filter(|_| moved)
                .map(|g| (g, prior_action)),
        };
        #[cfg(test)]
        if self.tests.seed == Seed::ChildWalk {
            let _ = self.texts(node);
        }
        let apply = |old, max| {
            let at: f64 = match motion {
                ScrollMotion::Start => 0.,
                ScrollMotion::End => max,
                ScrollMotion::By(by) => old + by,
                ScrollMotion::Offset(at) => at,
            };
            at.is_finite().then_some(at).ok_or(Verdict::AppRefused)
        };
        if const { SELECT & exact_core_plan::WINDOWS != 0 } {
            let remeasures = session.window_remeasures(id);
            if let Some((offset, maximum)) = session.observed_window_position(id) {
                let mut at = apply(offset, maximum)?;
                // A window with no scroll listeners may be reporting a prefetch hint.
                let native = native_maximum
                    .filter(|_| {
                        (const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 })
                            && (session.handler(id, Scroll).is_some()
                                || session.handler(id, Scrollend).is_some())
                    })
                    .map(|maximum| ScrollPosition {
                        offset: at.clamp(0., maximum),
                        maximum,
                    });
                if let Some(position) = native {
                    at = position.offset;
                }
                // AppKit owns the clip while a gesture runs. A settled jump to
                // the end can instead follow the final measurement, provided
                // the landing cannot request another page.
                let target = match native_range {
                    Some((limit, completed))
                        if cfg!(exact_host_appkit)
                            && limit > 0.
                            && at == limit
                            && session.handler(id, Reachend).is_none()
                            && session.handler(id, Reachstart).is_none() =>
                    {
                        WindowTarget::NativeEnd { completed }
                    }
                    Some(_) if cfg!(exact_host_appkit) => WindowTarget::NativeClip,
                    _ if matches!(motion, ScrollMotion::End) => WindowTarget::End,
                    _ => WindowTarget::Anchor,
                };
                let shift = native.and_then(|_| session.list_shift(id));
                let session = self.session.as_mut().ok_or(Verdict::Ended)?;
                // The listener sees the host clip. Only row selection includes
                // the displacement the host has yet to apply.
                #[cfg(exact_native)]
                if let (Some(limit), Some(pixel)) = (native_maximum, self.view.places_lists) {
                    at = session.report_list(id, at, limit, self.view.scroll_live, pixel);
                }
                let mut maximum = maximum;
                if remeasures && at > maximum && !matches!(motion, ScrollMotion::End) {
                    // Measure the current rows before clamping a jump to a stale extent.
                    let (window, _) = session.window_position(id).ok_or(Verdict::AppRefused)?;
                    self.scroll_window(id, WindowTarget::Anchor, window, writes)?;
                    let session = self.session.as_ref().ok_or(Verdict::Ended)?;
                    let (offset, measured) = session
                        .observed_window_position(id)
                        .ok_or(Verdict::AppRefused)?;
                    maximum = measured;
                    if native_maximum.is_none() {
                        at = apply(offset, maximum)?;
                    } else if !at.is_finite() {
                        return Err(Verdict::AppRefused);
                    }
                }
                let Some(position) =
                    self.scroll_window(id, target, at.clamp(0., maximum), writes)?
                else {
                    return Ok(None);
                };
                // The index settles a window of real rows. The host can travel
                // farther when it reserves space below the last one.
                let mut shown = native.unwrap_or(position);
                let session = self.session.as_mut().ok_or(Verdict::Ended)?;
                // A reach action can move the reading row before the scroll
                // listener runs. Preserve the host's extra trailing travel.
                if let Some(before) = shift {
                    if let Some(after) = session.list_shift(id).filter(|&now| now != before) {
                        shown.maximum = (shown.maximum + position.maximum - maximum).max(0.);
                        shown.offset = (shown.offset + (after - before)).clamp(0., shown.maximum);
                    }
                }
                if shown.offset != position.offset {
                    session.observe_native_offset(id, shown.offset);
                    self.view.forget_frames();
                }
                let dispatched = self.scroll_action(id, offset, shown, false, writes)?;
                return Ok(Some(outcome(position, shown.offset != offset, dispatched)));
            }
        }
        let core = session.core();
        let layout = core.layout_output(id).ok_or(Verdict::AppRefused)?;
        let extended = core.layout_extended(id);
        let port = layout.scroll_port(extended);
        let style = core.computed_style(id).ok_or(Verdict::AppRefused)?;
        let horizontal = style.horizontal_scroll();
        // A host reports its adjusted range. For a command or an offset alone,
        // use the reachable overflow and end padding in the published document.
        let maximum = if let Some(maximum) = native_maximum {
            maximum
        } else if extended.and_then(|e| e.scroll()).is_some() {
            if horizontal {
                port.horizontal_maximum
            } else {
                port.maximum
            }
        } else {
            let (origin, client, side) = if horizontal {
                (port.left, port.width, 1)
            } else {
                (port.top, port.height, 2)
            };
            let padding = match style.padding[side] {
                exact_core::style_ir::StyleValue::Length(units) => f64::from(units) / 64.,
                _ => 0.,
            };
            let order = session.reader().child_order(id);
            let mut extent = 0.0_f64;
            for child in (0..order.len()).filter_map(|i| core.layout_output(order.get(i)?)) {
                let r = child.rect;
                let edge = if horizontal {
                    r.x + r.width
                } else {
                    r.y + r.height
                };
                extent = extent.max(f64::from(edge) / 64. - f64::from(origin));
            }
            (extent + padding - f64::from(client)).max(0.)
        };
        drop(style);
        let previous = self.view.numbers.reported_scroll_offset(id);
        let next = apply(previous.max(0.), maximum)?;
        let offset = next.clamp(0.0, maximum);
        let reported = if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 }
            && native_maximum.is_some()
            && !horizontal
            && next < 0.
            && session.handler(id, Scroll).is_some()
        {
            next
        } else {
            offset
        };
        self.view.numbers.remember_offset(id, reported);
        if previous != reported {
            self.view.forget_frames();
        }
        let observed = ScrollPosition {
            offset: reported,
            maximum,
        };
        let prior_action = self.scroll_action(id, previous, observed, horizontal, writes)?;
        Ok(Some(outcome(
            ScrollPosition { offset, maximum },
            previous.max(0.) != offset,
            prior_action,
        )))
    }

    fn scroll_action(
        &mut self,
        id: SlotId,
        previous: f64,
        position: ScrollPosition,
        horizontal: bool,
        writes: &mut Vec<Write>,
    ) -> Result<bool, Verdict> {
        if const { SELECT & exact_core_plan::SCROLL_ACTIONS == 0 } || previous == position.offset {
            return Ok(false);
        }
        let session = self.session.as_ref().ok_or(Verdict::Ended)?;
        let Some(handler) = session.handler_row(id, Scroll) else {
            return Ok(false);
        };
        let (left, top) = if horizontal {
            (position.offset, 0.)
        } else {
            (0., position.offset)
        };
        let (x, y) = (Value::Number(left), Value::Number(top));
        // Contract accepts the two offsets and an optional trailing ScrollEvent.
        let params = self.plan.action(handler.action).params.len;
        let record = if params.checked_sub(handler.args.len) == Some(3) {
            let port = session.core().scroll_port(id).ok_or(Verdict::Dropped)?;
            let (w, h) = (f64::from(port.width), f64::from(port.height));
            let (key, within) = session
                .first_visible_row(id, top, h)
                .unwrap_or((Value::NONE, 0.));
            Some(Value::record(alloc::vec![
                Value::Number(left),
                Value::Number(top),
                Value::Number(if horizontal { w + position.maximum } else { w }),
                Value::Number(if horizontal { h } else { h + position.maximum }),
                Value::Number(w),
                Value::Number(h),
                key,
                Value::Number(within),
            ]))
        } else {
            None
        };
        let verdict = match record {
            Some(record) => self.deliver_action_args(id, Scroll, &[x, y, record], writes),
            None => self.deliver_action_args(id, Scroll, &[x, y], writes),
        };
        match verdict {
            Verdict::Accepted => Ok(true),
            other => Err(other),
        }
    }

    #[inline(never)]
    fn scroll_window(
        &mut self,
        id: SlotId,
        mut target: WindowTarget,
        mut offset: f64,
        writes: &mut Vec<Write>,
    ) -> Result<Option<ScrollPosition>, Verdict> {
        let first_write = writes.len();
        let mut initial = None;
        for _ in 0..10_000 {
            let session = self.session.as_mut().unwrap();
            let frame = session
                .measure_window(id, offset, target)
                .map_err(|error| {
                    use exact_core::{CoreFault, CoreVerdict, RefusalCause};
                    use exact_core_plan::ActionError;
                    let reason = match error {
                        ActionError::Core(
                            CoreVerdict::Refused(RefusalCause::Fault(f))
                            | CoreVerdict::InvalidPlan(f),
                        ) => refusal::Reason::Named(match f {
                            CoreFault::IntegerOverflow => "list.extent-range",
                            CoreFault::LayoutRefused(k) => k.key(),
                            _ => "list.window-layout",
                        }),
                        ActionError::Core(_) => refusal::Reason::Named("list.window-layout"),
                        _ => refusal::Reason::delivery(None, error).0,
                    };
                    self.log.refused.push((self.recorded(), reason));
                    Verdict::CommitRefused
                })?;
            // A window can move within the mounted rows without a scene edit.
            self.view.forget_frames();
            let session = self.session.as_ref().unwrap();
            self.view.status.scrolled(session.core());
            if let Some(kind) = frame.edge {
                if matches!(target, WindowTarget::NativeClip) {
                    target = WindowTarget::Anchor;
                }
                let repeated = initial.is_some();
                let before = initial.get_or_insert_with(|| {
                    let action = session.handler(id, kind).expect("edge receiver");
                    self.plan
                        .action(action)
                        .writes
                        .iter()
                        .filter_map(|row| {
                            let slot = self.plan.write(row).slot;
                            Some((slot, session.slot(slot)?.clone()))
                        })
                        .collect::<alloc::collections::BTreeMap<_, _>>()
                });
                let verdict = self.deliver_action(id, kind, None, writes);
                if repeated {
                    writes.truncate(first_write);
                    let session = self.session.as_ref().unwrap();
                    for (&slot, old) in before.iter() {
                        let current = session.slot(slot).expect("live root slot");
                        if old != current {
                            let after = journal::write(&self.plan, slot, current);
                            if after.value != journal::write(&self.plan, slot, old).value {
                                writes.push(after);
                            }
                        }
                    }
                }
                if verdict != Verdict::Accepted {
                    self.session.as_mut().unwrap().rearm_window(id, kind);
                    return Err(verdict);
                }
            }
            let session = self.session.as_ref().unwrap();
            let Some((corrected, maximum)) = session.window_position(id) else {
                return Ok(None);
            };
            let next = match target {
                WindowTarget::End
                | WindowTarget::PrepareEnd
                | WindowTarget::NativeEnd { completed: true } => maximum,
                // Once measured, accept the anchor's subpixel end adjustment.
                WindowTarget::NativeClip | WindowTarget::NativeEnd { .. } if !frame.measured => {
                    offset.min(maximum)
                }
                // Re-clamp the absolute request until the measured end covers it
                // within the list's own follow tolerance.
                WindowTarget::Prepare(Some(top)) => {
                    let requested = top.clamp(0., maximum);
                    let slack = session.list_rows(id).map_or(0., |p| p.end_slack);
                    if frame.measured && corrected == maximum && maximum - requested < slack {
                        maximum
                    } else {
                        requested
                    }
                }
                _ => corrected.clamp(0., maximum),
            };
            if frame.edge.is_none()
                && frame.measured
                && next == frame.offset
                && maximum == frame.maximum
            {
                return Ok(Some(ScrollPosition {
                    offset: next,
                    maximum,
                }));
            }
            offset = next;
        }
        self.log.refused.push((
            self.recorded(),
            refusal::Reason::Named("list.window-settlement"),
        ));
        Err(Verdict::AppRefused)
    }

    // Both the image companion and the normal scene validate the displayed target
    // before arriving here. The final scroll action can itself retire that target.
    pub(crate) fn report_scroll(
        &mut self,
        record: Observation,
        text: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let (offset, maximum) = match text.split_once('/') {
            Some((value, range)) => {
                let Some(maximum) = finite(range).filter(|m| *m >= 0.) else {
                    return Verdict::Dropped;
                };
                (value, Some(maximum))
            }
            None => (text, None),
        };
        let Some(offset) = finite(offset) else {
            return Verdict::Dropped;
        };
        let completed = record.phase == exact_scene::Phase::Completed as u32;
        let range = maximum.map(|limit| (limit, completed));
        match self.scroll(record.node, ScrollMotion::Offset(offset), range, writes) {
            Ok(Some(_)) => {}
            Ok(None) => return Verdict::Accepted,
            Err(Verdict::CommitRefused) => return Verdict::CommitRefused,
            Err(_) => return Verdict::Dropped,
        }
        if const { SELECT & exact_core_plan::SCROLL_ACTIONS != 0 } && completed {
            if let Some(id) = self.scrollend_target(record.node, record.node_generation, false) {
                return self.deliver_action(id, Scrollend, None, writes);
            }
        }
        Verdict::Accepted
    }

    pub(super) fn observed(
        &mut self,
        record: Observation,
        value: &[u8],
        writes: &mut Vec<Write>,
    ) -> Verdict {
        use exact_scene::{Observed, Phase};
        let is_scroll = Observed::of(record.kind) == Some(Observed::Scroll);
        // A placement answer can follow the publication the host still shows.
        #[cfg(exact_native)]
        let is_scroll = is_scroll
            || (SELECT & exact_core_plan::WINDOWS != 0
                && Observed::of(record.kind) == Some(Observed::Placement));
        let shown = {
            let scene = self.view.scene.snapshot();
            // While the worker prepares a new publication the host can still
            // scroll the acknowledged one. Earlier revisions have been retired.
            let rev_ok = record.revision == scene.header.revision
                || (is_scroll
                    && record.revision != 0
                    && record.revision == self.view.status.acknowledged_revision());
            rev_ok
                && scene
                    .item(record.node)
                    .is_some_and(|item| item.node.generation == record.node_generation)
        };
        if !shown || self.view.status.recovering() {
            return Verdict::Dropped;
        }
        let Ok(text) = exact_engine_api::observation_text(record, value) else {
            return Verdict::Dropped;
        };
        match (Observed::of(record.kind), Phase::of(record.phase)) {
            #[cfg(exact_native)]
            (Some(Observed::Composition | Observed::Value), Some(phase))
                if self.receiver.captured || self.view.sites.field_policy =>
            {
                self.field_observation(record, phase, text, value, writes)
            }
            (Some(Observed::Composition | Observed::Value), Some(phase)) => {
                if !self
                    .view
                    .scene
                    .snapshot()
                    .item(record.node)
                    .is_some_and(|item| item.node.flags & exact_scene::flag::EDITABLE != 0)
                {
                    return Verdict::Dropped;
                }
                if (Observed::of(record.kind) == Some(Observed::Composition)
                    && matches!(phase, Phase::Began | Phase::Changed))
                    || phase == Phase::Cancelled
                {
                    Verdict::Accepted
                } else {
                    self.dispatch(
                        &mut Event::Text {
                            node: record.node,
                            text: text.into(),
                        },
                        writes,
                    )
                }
            }
            (Some(Observed::Focus), Some(_))
            | (Some(Observed::Navigation | Observed::Scroll), Some(Phase::Cancelled)) => {
                Verdict::Accepted
            }
            (Some(Observed::Navigation), Some(Phase::Completed)) if self.plan.router.is_some() => {
                self.back(writes)
            }
            (Some(Observed::Navigation), Some(_)) => Verdict::Accepted,
            (Some(Observed::Scroll), Some(_)) => self.report_scroll(record, text, writes),
            #[cfg(exact_native)]
            (Some(Observed::Placement), Some(_)) if SELECT & exact_core_plan::WINDOWS != 0 => {
                self.placed(record, text)
            }
            _ => Verdict::Dropped,
        }
    }
}

/// A list's outstanding placement request as its scene row (LLP 1172.002.001).
#[cfg(exact_native)]
pub(crate) fn placement_row<const SELECT: u32>(
    sides: &mut exact_scene::Sides,
    node: u32,
    kind: Kind,
    core: &exact_core_plan::paint::Reader<'_>,
    id: SlotId,
) {
    use exact_core_plan::PlacementPayload;
    use exact_scene::ScrollPlacement;
    if const { !exact_core_plan::PLACES || SELECT & exact_core_plan::WINDOWS == 0 }
        || kind != Kind::Scroll
    {
        return;
    }
    let Some(row) = core.list_request(id) else {
        return;
    };
    let (kind, run, total) = match row.payload {
        PlacementPayload::End => (0, 0, 0.),
        PlacementPayload::Delta { run, total } => (1, run, total as f32),
    };
    let placement = ScrollPlacement::new(node, row.sequence, row.input_epoch, kind, run, total);
    crate::publication::side(sides, placement);
}

#[cfg(all(test, exact_native))]
#[path = "scroll_input_tests.rs"]
mod tests;
