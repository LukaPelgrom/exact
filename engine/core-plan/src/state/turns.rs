//! The session's turns on its core: its layout turns, the host's publication, and the
//! core's records of its transactions.
use super::{ActionIntents, Demand, Session, State};
use crate::host_facts::HostFacts;
use alloc::{borrow::ToOwned, string::String, vec::Vec};
use exact_core::layout_seam::Constraints;
use exact_core::{CoreSession, SlotId};
use exact_core_data::viewport::Sample;
use exact_core_eval::routes::ViewportGeometry;
use exact_plan::{Plan, SlotsId, Value};

impl State {
    /// Resolve the table once for both `t` and `exactTime().resolvedLocale`.
    /// Only a host resource needs the full sample and its rollback value.
    pub(super) fn stage_host_facts<'p, const DATA: bool>(
        &mut self,
        plan: &'p Plan,
        mut facts: Option<HostFacts>,
    ) -> (Option<(SlotsId, &'p str)>, Option<HostFacts>) {
        let locale = plan.locale.and_then(|slot| {
            let requested = facts.as_ref().map_or("", |f| f.locale.as_str());
            Some((slot, plan.resolve_locale(requested)?))
        });
        let previous = self.data.as_mut().filter(|_| DATA).and_then(|data| {
            if let Some((_, table)) = locale {
                data.host_facts()?;
                table.clone_into(&mut facts.get_or_insert_with(HostFacts::default).resolved_locale);
            }
            data.replace_host_facts(facts?)
        });
        (locale, previous)
    }
}

pub(super) fn refresh_rows(rows: &[usize]) -> ActionIntents {
    ActionIntents {
        demands: rows.iter().map(|&i| (i, Demand::Refresh)).collect(),
        ..Default::default()
    }
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Take the layout release queue at shutdown, leaving the session ready to drop.
    pub fn take_layout_retirement(&mut self) -> Option<exact_core::layout_seam::LayoutRetirement> {
        self.core.take_layout_retirement()
    }
    /// The reservation bounds for this session's turns.
    pub fn limits(&mut self) -> &mut exact_core::journal::Limits {
        self.core.limits()
    }
    pub fn core(&self) -> &CoreSession {
        &self.core
    }
    /// Opt-in native button caption sizing policy (`LLP 1258.003` D1).
    pub fn set_native_button_sizing(&mut self, enabled: bool) {
        self.core.set_native_button_sizing(enabled);
    }
    /// Opt-in font-size intrinsic sizing for standalone `symbol:` images on path-drawing hosts.
    pub fn set_portable_symbols(&mut self, enabled: bool) {
        self.core.set_portable_symbols(enabled);
    }
    /// Bump the layout driver's environment revision (Dynamic Type, Bold Text,
    /// locale, or registered fonts changed) so cached text runs re-shape.
    pub fn set_layout_env_revision(&mut self, rev: u64) {
        self.core.set_layout_env_revision(rev);
    }
    #[cfg(exact_button_metrics)]
    pub fn replace_button_metrics(
        &mut self,
        next: alloc::rc::Rc<exact_core::layout_seam::ButtonMetrics>,
    ) -> Result<(), exact_core::CoreVerdict> {
        self.core.replace_button_metrics(next)
    }
    #[cfg(exact_host_appkit)]
    pub fn remeasure_text(&mut self) -> Result<(), exact_core::CoreVerdict> {
        self.core.remeasure_text()
    }
    /// The mounted ancestor a height handle can resize, checked again
    /// when a queued gesture arrives.
    pub fn height_owner(&self, handle: SlotId) -> Option<SlotId> {
        use exact_core::scene_delta::columns::Value;
        let reader = self.reader();
        let row = reader.get(handle)?;
        let columns = row.properties.carried()?;
        let Value::Str(name) = columns.get(exact_schema::PropId::HeightDragFor as u16)? else {
            return None;
        };
        use exact_core::scene_delta::StringProperty;
        use exact_core::style_ir::{Display, StyleValue};

        if name.with_str(str::is_empty) {
            return None;
        }
        let mut row = row;
        let mut owner = None;
        loop {
            let layout = row.layout?;
            if layout.display == Display::None
                || row.properties.flag(exact_schema::PropId::Disabled as u16) == Some(true)
            {
                return None;
            }
            if row.id != handle && row.properties.string(StringProperty::Id).as_ref() == Some(name)
            {
                if owner.is_some() {
                    return None;
                }
                owner = Some(row.id);
            }
            let Some(parent) = layout.parent else { break };
            row = reader.get(parent)?;
        }
        let owner = owner?;
        let style = self.core.computed_style(owner)?;
        let points = match style.height {
            StyleValue::Length(units) => units as f32 / 64.,
            StyleValue::Points(bits) => f32::from_bits(bits),
            _ => return None,
        };
        (style.border_box && points.is_finite() && points >= 0.).then_some(owner)
    }

    pub fn present_height(
        &mut self,
        id: SlotId,
        height: Option<f32>,
    ) -> Result<(), exact_core::CoreVerdict> {
        self.core.turn(|turn| turn.present_height(id, height))
    }

    /// Constrain every root to a new viewport in one layout turn.
    pub fn resize_roots(
        &mut self,
        roots: &[SlotId],
        space: Constraints,
    ) -> Result<(), exact_core::CoreVerdict> {
        self.core.resize_roots(roots, space)
    }
    /// Set or clear host-reported container bounds (in points) for a presented modal group
    /// (`modal_group != 0`), re-applying modal pane layout constraints in one turn (`P1`).
    /// Passing `None` clears the override and restores authored pane styles.
    /// Returns `Err(CoreVerdict::Refused(InvalidPlan))` when `bounds` are not representable as
    /// positive layout constraints (`P13`), and rolls back pane bookkeeping on turn refusal.
    pub fn set_modal_container_bounds(
        &mut self,
        modal_group: u32,
        bounds: Option<(f32, f32)>,
    ) -> Result<bool, exact_core::CoreVerdict> {
        if modal_group == 0 || self.plan.router.is_none() {
            return Ok(false);
        }
        let next = match bounds {
            Some((w, h)) => {
                let Some(c) =
                    Constraints::from_points(w, h).filter(|c| c.width > 0 && c.height > 0)
                else {
                    return Err(exact_core::CoreVerdict::Refused(
                        exact_core::RefusalCause::Fault(exact_core::CoreFault::InvalidPlan),
                    ));
                };
                Some((c.width, c.height))
            }
            None => None,
        };
        let Some(state) = self.state.as_mut() else {
            return Ok(false);
        };
        let prev_entry = state
            .split_saved_styles
            .modal_bounds
            .get(&modal_group)
            .copied();
        if prev_entry == next {
            return Ok(false);
        }
        let snapshot = state.split_saved_styles.clone();
        match next {
            Some(pair) => {
                state
                    .split_saved_styles
                    .modal_bounds
                    .insert(modal_group, pair);
            }
            None => {
                state.split_saved_styles.modal_bounds.remove(&modal_group);
            }
        }
        let geom = state.split_geometry.unwrap_or_default();
        let plan = &self.plan;
        let result = self
            .core
            .turn(|turn| super::splits::apply_column_styles(plan, state, None, turn, geom));
        if result.is_err() {
            state.split_saved_styles = snapshot;
            return result.map(|()| false);
        }
        Ok(true)
    }
    /// Constrain every root to a new viewport at a new body font in one layout turn.
    pub fn resize_session(
        &mut self,
        roots: &[SlotId],
        space: Constraints,
        body: exact_core::style_ir::BodyFont,
    ) -> Result<(), exact_core::CoreVerdict> {
        self.resize_sample(
            roots,
            space,
            body,
            [space.width as f32 / 64., space.height as f32 / 64.],
        )
        .map_err(|error| match error {
            super::ActionError::Core(verdict) => verdict,
            _ => exact_core::CoreVerdict::Refused(exact_core::RefusalCause::Fault(
                exact_core::CoreFault::InvalidPlan,
            )),
        })
    }
    pub fn resize_sample(
        &mut self,
        roots: &[SlotId],
        space: Constraints,
        body: exact_core::style_ir::BodyFont,
        points: [f32; 2],
    ) -> Result<(), super::ActionError> {
        self.resize_sample_using(roots, space, body, points, |_| Ok(()))
    }

    pub fn resize_sample_using(
        &mut self,
        roots: &[SlotId],
        space: Constraints,
        host: exact_core::style_ir::BodyFont,
        points: [f32; 2],
        change: impl FnOnce(&mut exact_core::Turn<'_>) -> Result<(), exact_core::CoreFault>,
    ) -> Result<(), super::ActionError> {
        let width = (space.width / 64).max(0) as u32;
        let split = self
            .state
            .as_ref()
            .and_then(|s| s.split_geometry)
            .map(|prev| {
                let mut next = match prev.hinge {
                    Some(h) => ViewportGeometry::with_separating_hinge(
                        width,
                        prev.dual_screen,
                        true,
                        h.x_px,
                        h.width_px,
                    ),
                    None => ViewportGeometry::new(width, prev.dual_screen),
                };
                next.compact_split = prev.compact_split;
                next
            });
        self.resize_with(
            roots,
            space,
            host,
            split,
            |sample| Sample { points, ..sample },
            |turn| {
                change(turn)?;
                turn.set_font_viewport(points)
            },
        )
    }

    /// Atomically apply a complete viewport, `LayoutEnv`, `exactViewport()` sample, and
    /// split geometry in one staged turn (`LLP 1245.000` S1), rolling back all copies
    /// on refusal.
    pub fn resize_env_sample(
        &mut self,
        roots: &[SlotId],
        space: Constraints,
        host: exact_core::style_ir::BodyFont,
        viewport_sample: Sample,
        env: Option<exact_core::layout_seam::LayoutEnv>,
        split_geom: Option<ViewportGeometry>,
    ) -> Result<(), super::ActionError> {
        self.resize_with(
            roots,
            space,
            host,
            split_geom,
            |_| viewport_sample,
            |turn| {
                if let Some(env) = env {
                    turn.set_layout_env(env)
                } else {
                    turn.set_font_viewport(viewport_sample.points)
                }
            },
        )
    }

    fn resize_with(
        &mut self,
        roots: &[SlotId],
        space: Constraints,
        host: exact_core::style_ir::BodyFont,
        split_geom: Option<ViewportGeometry>,
        next_sample: impl FnOnce(Sample) -> Sample,
        change: impl FnOnce(&mut exact_core::Turn<'_>) -> Result<(), exact_core::CoreFault>,
    ) -> Result<(), super::ActionError> {
        let body = self.state.effective(host)?;
        let edit = move |turn: &mut exact_core::Turn<'_>| {
            change(turn)?;
            turn.set_body_font(roots, body)?;
            roots
                .iter()
                .try_for_each(|&id| turn.constrain_root(id, space))
        };
        let prev_split_geom = if self.plan.router.is_some() {
            split_geom.and_then(|next_geom| {
                let state = self.state.as_mut()?;
                let prev = state.split_geometry.replace(next_geom);
                Some((prev, next_geom))
            })
        } else {
            None
        };
        let previous = if DATA {
            self.state
                .as_mut()
                .and_then(|s| s.data.as_mut())
                .and_then(|d| d.viewport_sample_mut())
                .and_then(|sample| sample.resize(next_sample(*sample), host.points()))
        } else {
            None
        };
        let Some(previous) = previous else {
            let plan = &self.plan;
            let mut state_ref = self.state.as_mut();
            let pane_before = prev_split_geom
                .as_ref()
                .and_then(|_| state_ref.as_deref().map(|s| s.split_saved_styles.clone()));
            let result = self
                .core
                .turn(|turn| {
                    edit(turn)?;
                    if let (Some(state), Some((_, geom))) =
                        (state_ref.as_deref_mut(), prev_split_geom)
                    {
                        super::splits::apply_column_styles(plan, state, None, turn, geom)?;
                    }
                    Ok(())
                })
                .map_err(super::ActionError::Core);
            if result.is_err() {
                if let (Some(state), Some((prev, _))) = (self.state.as_mut(), prev_split_geom) {
                    state.split_geometry = prev;
                    if let Some(saved) = pane_before {
                        state.split_saved_styles = saved;
                    }
                }
            }
            return self.state.resized(host, result);
        };
        let result = self.settle(
            &Default::default(),
            |_, state| {
                let data = state.data.as_ref().expect("viewport source");
                Ok(refresh_rows(data.sampled_rows()))
            },
            |turn, _| edit(turn),
        );
        if result.is_err() {
            let state = self.state.as_mut().expect("sampled viewport");
            if let Some((prev, _)) = prev_split_geom {
                state.split_geometry = prev;
            }
            *state
                .data
                .as_mut()
                .and_then(|d| d.viewport_sample_mut())
                .expect("viewport source") = previous;
        }
        self.state.resized(host, result.map(drop))
    }

    /// Update the synchronous `exactSurface("terminal")` sample without triggering a layout
    /// resize (LLP 1211 D6).
    pub fn update_terminal_surface(
        &mut self,
        next: exact_core_data::terminal_surface::Sample,
    ) -> Result<bool, super::ActionError> {
        let Some(data) = self.data_mut() else {
            return Ok(false);
        };
        let Some(previous) = data.replace_terminal_surface(next) else {
            return Ok(false);
        };
        let intents = refresh_rows(data.surface_rows());
        let result = self.settle_intents(intents);
        if result.is_err() {
            self.data_mut()
                .expect("terminal surface source")
                .replace_terminal_surface(previous);
        }
        result.map(|_| true)
    }

    pub(super) fn settle_intents(
        &mut self,
        intents: ActionIntents,
    ) -> Result<Vec<SlotsId>, super::ActionError> {
        self.settle(&Default::default(), |_, _| Ok(intents), |_, _| Ok(()))
    }

    /// Force-refresh all mounted resources backed by `sources` (or all non-runner-owned
    /// resources when `sources` is empty) without requiring a dummy `terminal.seq` argument
    /// (`ibex3` LLP 0016.001 §3.3).
    pub fn refresh_terminal_sources(
        &mut self,
        sources: &[&str],
    ) -> Result<bool, super::ActionError> {
        if !DATA {
            return Ok(false);
        }
        let mut intents = ActionIntents::default();
        for (i, row) in self.plan.resources.iter().enumerate() {
            let name = self.plan.str(row.source);
            if !exact_plan::runner_owned_source(name)
                && (sources.is_empty() || sources.contains(&name))
            {
                intents.demands.insert(i, Demand::Refresh);
            }
        }
        if intents.demands.is_empty() {
            return Ok(false);
        }
        self.settle_intents(intents).map(|_| true)
    }

    /// Current host-owned facts held by the session's data book, when linked.
    pub fn host_facts(&self) -> Option<&HostFacts> {
        self.data()?.host_facts()
    }

    /// Change only the subscribed page rows. Large surface answers stay in place.
    pub fn set_window_page(
        &mut self,
        page: exact_plan::page::Page,
    ) -> Result<bool, super::ActionError> {
        let Some(data) = self.state.as_mut().and_then(|s| s.data.as_mut()) else {
            return Ok(false);
        };
        let current = data
            .host_facts()
            .and_then(|f| f.window_page)
            .unwrap_or_default();
        if current == page {
            return Ok(false);
        }
        let mut intents = ActionIntents::default();
        for &i in data.host_fact_rows() {
            let row = &self.plan.resources[i];
            if crate::host_facts::reads_window(&self.plan, row, Some((current, page))) {
                intents.demands.insert(i, Demand::Refresh);
            }
        }
        if intents.demands.is_empty() {
            return Ok(false);
        }
        let previous = data.replace_window_page(Some(page));
        let result = self.settle_intents(intents);
        if result.is_err() {
            if let Some(data) = self.state.as_mut().and_then(|s| s.data.as_mut()) {
                data.replace_window_page(previous);
            }
        }
        result.map(|_| true)
    }

    /// Settle the locale, host resources and live time elements in one turn.
    pub fn update_host_facts(&mut self, next: HostFacts) -> Result<bool, super::ActionError> {
        let Some(state) = self.state.as_mut() else {
            return Ok(false);
        };
        let next_ctx = state
            .live_times
            .as_ref()
            .map(|_| crate::live_time::TimeContext::from_host_facts(&next));
        let (locale, previous) = state.stage_host_facts::<DATA>(&self.plan, Some(next));
        let mut intents = match &state.data {
            Some(data) if previous.is_some() => refresh_rows(data.host_fact_rows()),
            _ => ActionIntents::default(),
        };
        if let Some((slot, table)) = locale {
            if self.slot(slot).and_then(Value::as_str) != Some(table) {
                intents.writes.push((slot, Value::str(table)));
            }
        }
        if previous.is_none() && intents.writes.is_empty() {
            return next_ctx.map_or(Ok(false), |ctx| self.set_time_context(ctx));
        }
        let prev_ctx = self
            .state
            .as_mut()
            .and_then(|s| s.live_times.as_mut())
            .zip(next_ctx)
            .map(|(lt, ctx)| {
                lt.context_changed = *lt.context != ctx;
                core::mem::replace(&mut lt.context, ctx.into())
            });
        let result = self.settle_intents(intents);
        if result.is_err() {
            if let Some(state) = self.state.as_mut() {
                if let (Some(data), Some(previous)) = (state.data.as_mut(), previous) {
                    data.replace_host_facts(previous);
                }
                if let (Some(lt), Some(prev_ctx)) = (state.live_times.as_mut(), prev_ctx) {
                    lt.context = prev_ctx;
                    lt.context_changed = false;
                }
            }
        }
        result.map(|_| true)
    }

    /// Update `<time datetime=...>` wall-clock and locale context in a presentation turn.
    pub fn set_time_context(
        &mut self,
        next_ctx: crate::live_time::TimeContext,
    ) -> Result<bool, super::ActionError> {
        self.stage_live_times(Some(&next_ctx))
    }

    /// Presentation-only tick for due `<time datetime=...>` nodes.
    pub(super) fn tick_live_times(&mut self) -> Result<Vec<SlotsId>, super::ActionError> {
        self.stage_live_times(None)?;
        Ok(Vec::new())
    }

    fn stage_live_times(
        &mut self,
        next: Option<&crate::live_time::TimeContext>,
    ) -> Result<bool, super::ActionError> {
        let Some(times) = self.state.as_mut().and_then(|s| s.live_times.as_mut()) else {
            return Ok(false);
        };
        if next == Some(&times.context) {
            return Ok(false);
        }
        let context = next.unwrap_or(&times.context);
        let mut names = self.mounted.names.clone();
        let now_ms = self.now_ms;
        let (next_lt, mutated) = self
            .core
            .turn(|turn| times.stage(turn, &mut names, now_ms, context))
            .map_err(super::ActionError::Core)?;
        self.mounted.names = names;
        **times = next_lt;
        Ok(mutated)
    }
    /// Freeze the reader for a host revision just taken.
    pub fn taken(
        &mut self,
        host: &mut exact_core::HostPublication,
        revision: Option<u64>,
    ) -> Result<(), exact_core::CoreFault> {
        host.taken(&mut self.core, revision)
    }
    /// Settle the host's receipt for the revision in flight: present it, or recover.
    pub fn settle_receipt(
        &mut self,
        host: &mut exact_core::HostPublication,
        revision: u64,
        present: bool,
    ) -> Result<(), exact_core::CoreFault> {
        host.settle(&mut self.core, revision, present)
    }
    /// Append a line to the session's journal buffer.
    pub fn push_log(&mut self, line: String) {
        self.journal.push(line);
    }

    pub fn reader(&self) -> exact_core::scene_delta::ReaderProjection {
        self.core.reader()
    }
    pub fn take_revision(&mut self) -> Option<exact_core::scene_delta::PublishedRevision> {
        self.core.take_revision()
    }
    pub fn acknowledge(&mut self, epoch: u64) -> Result<(), exact_core::CoreFault> {
        self.core.acknowledge(epoch)
    }
    /// Give back what a bulk revision grew the pending delta's records to, once it is
    /// taken.
    pub fn release_records(&mut self) {
        self.core.release_records();
    }
    /// Forget the core's record of every settled transaction but the last refusal's, which
    /// the core reports as its status: what a host that forgets the turns it has read leaves.
    pub fn forget_outcomes(&mut self) {
        self.core.forget_settled_outcomes();
    }
}
