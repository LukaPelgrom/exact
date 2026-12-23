use super::*;
use alloc::rc::Rc;
#[cfg(exact_tier2_text)]
use core::any::Any;
#[cfg(exact_tier2_text)]
use exact_core::layout_seam::{LayoutDriver, ShaperAttachHook};
use exact_core::layout_seam::{LayoutEnv, MeasurePoints, TextRequest};
use exact_core_plan::{viewport_data::Sample, NativeBand, NativeReport};
use exact_engine_api::{
    ContentOwnerId, EnvViewport, InsetViewport, OwnerSample, SafeAreaInsets, ViewportSample,
};
use exact_scene::{text::StyledPlatform, ClipRect, ScrollExtent, Sides};

mod keyboard;
mod owner;
mod window;

fn inset_points(edges: [i32; 4]) -> SafeAreaInsets {
    insets(edges.map(|v| v as f32 / 64.))
}

fn inset_edges(s: SafeAreaInsets) -> [f32; 4] {
    [s.top, s.right, s.bottom, s.left]
}

fn insets([top, right, bottom, left]: [f32; 4]) -> SafeAreaInsets {
    SafeAreaInsets {
        top,
        right,
        bottom,
        left,
    }
}

/// Layout policy declared by the document's first interactive-widget binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardPolicy {
    ResizeContent,
    ResizeVisual,
    Overlay,
}

pub(super) fn to_core_env(sample: &ViewportSample) -> LayoutEnv {
    LayoutEnv {
        safe_area: inset_edges(sample.safe_area),
        viewport: [sample.width, sample.height],
        regions: sample.regions,
        fold: sample.fold,
        keyboard_height: sample.keyboard_height,
        ..Default::default()
    }
}

pub(super) fn from_core_env(env: &LayoutEnv, font: f32) -> ViewportSample {
    ViewportSample {
        width: env.viewport[0],
        height: env.viewport[1],
        font,
        safe_area: insets(env.safe_area),
        regions: env.regions,
        keyboard_height: env.keyboard_height,
        fold: env.fold,
        preferences: 0,
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Install the launch sample before opening, or consume it with the next resize.
    #[cfg(exact_material_type)]
    pub fn stage_window_font(&mut self, font: Option<BodyFont>) {
        if let (None, Some(body)) = (&self.session, font) {
            self.window.body = body;
        } else {
            self.window.next_font = font;
        }
    }

    /// Keyboard and fold changes reuse the last committed conversions.
    #[cfg(exact_material_type)]
    fn window_font(&mut self, plain: BodyFont) -> BodyFont {
        let font = self.window.next_font.take().unwrap_or(self.window.body);
        if font.points() == plain.points() {
            font
        } else {
            plain
        }
    }

    /// Replace the snapshot only between turns. Every mounted leaf keeps the previous
    /// generation until the transaction that installs its replacement commits.
    #[cfg(exact_button_metrics)]
    pub fn set_button_metrics(
        &mut self,
        next: Rc<exact_core::layout_seam::ButtonMetrics>,
    ) -> Verdict {
        if self
            .host
            .buttons
            .as_ref()
            .is_some_and(|old| old.generation >= next.generation)
        {
            return Verdict::Idle;
        }
        if self.session.is_some() {
            self.drain();
        }
        if let Some(session) = &mut self.session {
            if session.replace_button_metrics(next.clone()).is_err() {
                return Verdict::CommitRefused;
            }
            self.view.status.changed(true);
        }
        self.host.buttons = Some(next);
        Verdict::Accepted
    }

    /// Install the display scale before opening or reflow the mounted window.
    #[cfg(exact_host_appkit)]
    pub fn set_text_scale(&mut self, scale: f32) -> Verdict {
        if !scale.is_finite() || scale <= 0. {
            return Verdict::AppRefused;
        }
        if self.host.text_scale.get() == scale {
            return Verdict::Idle;
        }
        if self.session.is_some() {
            self.drain();
        }
        let previous = self.host.text_scale.replace(scale);
        if let Some(session) = &mut self.session {
            if session.remeasure_text().is_err() {
                self.host.text_scale.set(previous);
                return Verdict::CommitRefused;
            }
            // Even unchanged layout boxes must snap to the new grid.
            self.view.status.changed(true);
        }
        Verdict::Accepted
    }

    /// The plan fixes the keyboard policy. Each owner supplies its own geometry.
    pub fn keyboard_policy(&self) -> Option<KeyboardPolicy> {
        *self.view.sites.keyboard_policy.get_or_init(|| {
            #[cfg(test)]
            self.tests
                .policy_scans
                .set(self.tests.policy_scans.get() + 1);
            let binding = self.plan.bindings.iter().find(|b| {
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_core_plan::vocab::PropId::InteractiveWidget as u16
            })?;
            match exact_core_plan::literal_value(&self.plan, &binding)?.as_str()? {
                "resizes-content" => Some(KeyboardPolicy::ResizeContent),
                "resizes-visual" => Some(KeyboardPolicy::ResizeVisual),
                "overlays-content" => Some(KeyboardPolicy::Overlay),
                _ => None,
            }
        })
    }

    /// For a tab list that spans the window's bottom edge, whether the page ends where the list
    /// begins. `None` leaves any other list to the authored layout.
    #[cfg(exact_native)]
    pub fn tab_bar_slot(&self, bar: &exact_scene::TabBar) -> Option<bool> {
        let snapshot = self.view.scene.snapshot();
        let path = |node| core::iter::successors(Some(node), |&n| snapshot.parent(n));
        let edges = |node| {
            let items = path(node).filter_map(|n| snapshot.item(n));
            let top: f32 = items.map(|item| item.node.y).sum();
            Some((top, top + snapshot.item(node)?.node.height))
        };
        let (top, bottom) = edges(bar.node)?;
        let env = self.window.layout_env();
        let [_, safe_right, safe_bottom, safe_left] = env.safe_area;
        let below = env.viewport[1] - bottom;
        let items = path(bar.node).filter_map(|n| snapshot.item(n));
        let left: f32 = items.map(|item| item.node.x).sum();
        let right = env.viewport[0] - left - snapshot.item(bar.node)?.node.width;
        if below.abs() > 1. && (below - safe_bottom).abs() > 1.
            || left > safe_left + 1.
            || right > safe_right + 1.
        {
            return None;
        }
        let entries = snapshot.rows::<exact_scene::Entry>().values();
        let page = entries
            .map(|(entry, _)| entry)
            .filter(|entry| entry.modal_group == 0 && entry.outlet == bar.outlet)
            .max_by_key(|entry| (entry.presented_stack != 0, entry.stack_order()))?;
        // Below their common parent, any box around the page can end above the list.
        let mut boxes = path(page.node).take_while(|&node| path(bar.node).all(|n| n != node));
        if boxes.any(|node| edges(node).is_some_and(|(_, end)| end <= top + 1.)) {
            return Some(true);
        }
        // Padding in the page or its scroll view can keep the last row above the list as well.
        let mut nodes = vec![page.node];
        let mut end = 0f32;
        while let Some(node) = nodes.pop() {
            let item = snapshot.item(node)?;
            if item.children.is_empty() || item.node.flags & exact_scene::flag::SCROLLS != 0 {
                let port = self
                    .published_target(snapshot.header.revision, node, exact_scene::flag::SCROLLS)
                    .and_then(|slot| self.session.as_ref()?.core().scroll_port(slot));
                end = end.max(edges(node)?.1 - port.map_or(0., |port| port.padding[2]));
            } else {
                nodes.extend(&item.children);
            }
        }
        Some(end <= top + 1. && end > top - (bottom - top))
    }

    fn published_target(&self, revision: u64, node: u32, flags: u32) -> Option<exact_core::SlotId> {
        if self.view.status.dirty() || self.view.status.recovering() || revision == 0 {
            return None;
        }
        let snapshot = self.view.scene.snapshot();
        let item = snapshot.item(node)?;
        if snapshot.header.revision != revision || item.node.flags & flags == 0 {
            return None;
        }
        let session = self.session.as_ref()?;
        session.shown_target(&self.view.numbers, node, item.node.generation)
    }

    /// A desktop display can follow a growing, non-virtual vertical scroll.
    pub fn scroll_follows_end(&self, revision: u64, node: u32) -> bool {
        self.published_target(revision, node, exact_scene::flag::SCROLLS)
            .and_then(|slot| self.session.as_ref()?.node_site(slot))
            .is_some_and(|site| {
                exact_core_plan::lists::plain_follow_end(&self.plan, &self.plan.node(site))
                    == Ok(true)
            })
    }

    /// A padding length can pay only for the edge it reads.
    pub fn scroll_padding(&self, revision: u64, node: u32) -> Option<SafeAreaInsets> {
        self.scroll_clearance(revision, node)
            .map(|value| value.credit)
    }

    /// Read both quantities from the same publication. Equal lengths can
    /// have different sources without moving a single row.
    pub fn scroll_clearance(&self, revision: u64, node: u32) -> Option<ScrollClearance> {
        self.navigation_clearance(revision, node)
            .map(|v| ScrollClearance {
                padding: v.padding,
                credit: v.credit,
            })
    }

    pub fn navigation_clearance(&self, revision: u64, node: u32) -> Option<NavigationClearance> {
        use exact_scene::flag::{FIELDMULTILINE, SCROLLS};
        let slot = self.published_target(revision, node, SCROLLS | FIELDMULTILINE)?;
        let core = self.session.as_ref()?.core();
        let style = core.computed_style(slot)?;
        let (used, limits) = core.layout_driver()?.scroll_padding(slot);
        let direct = style.window_inset_padding();
        let safe = self.window.layout_env().safe_area;
        let mut edges = 0;
        let credit = |i: usize| {
            if matches!(style.padding[i], exact_core::style_ir::StyleValue::Math(_)) {
                limits[i].map(|limit| used[i].min(limit) as f32 / 64.)
            } else {
                direct[i].map(|units| (units as f32 / 64.).min(safe[i]))
            }
            .inspect(|_| edges |= 1 << i)
            .unwrap_or_default()
        };
        Some(NavigationClearance {
            padding: inset_points(used),
            credit: insets(core::array::from_fn(credit)),
            edges,
        })
    }

    /// Query only a scroll port in the published scene, including a revision being applied.
    pub fn scroll_terms(&self, revision: u64, node: u32) -> Option<ScrollTerms> {
        let slot = self.published_target(revision, node, exact_scene::flag::SCROLLS)?;
        let session = self.session.as_ref()?;
        let env = self.window.layout_env();
        let document = exact_core_plan::OwnerBlock::from_points(
            env.viewport[0],
            env.viewport[1],
            env.safe_area,
            true,
        )?;
        let (mut overlap, reach, gap, local) = session.port_observation(slot, Some(document))?;
        // System clearance must not create travel on a clipped axis. Under
        // `always` UIKit adjusts every edge, so keep the full overlap.
        let [clip_x, clip_y] = session
            .core()
            .computed_style(slot)
            .map_or([false; 2], |s| s.overflow.map(|v| matches!(v, 1 | 4)));
        if clip_x || clip_y {
            use exact_core::scene_delta::columns::Value;
            let always = session
                .reader()
                .get(slot)
                .and_then(|row| row.properties.carried())
                .is_some_and(|set| {
                    matches!(
                        set.get(exact_schema::PropId::ScrollInsetAdjustment as u16),
                        Some(Value::Str(text)) if text.with_str(|s| s.trim() == "always")
                    )
                });
            if clip_y && !always {
                overlap[0] = 0;
                overlap[2] = 0;
            }
            if clip_x && !always {
                overlap[1] = 0;
                overlap[3] = 0;
            }
        }
        let mut keyboard = SafeAreaInsets::default();
        let height = local.map_or(env.keyboard_height - env.keyboard_gap, |depth| {
            depth as f32 / 64.
        });
        if height > 0. {
            // A route may retain its frame behind the keyboard. Only the
            // overlap still reaching the port needs a scrolling allowance.
            let adjust = match self.keyboard_policy() {
                Some(KeyboardPolicy::Overlay) => false,
                Some(KeyboardPolicy::ResizeVisual) => true,
                _ => local.is_some(),
            };
            if adjust {
                keyboard.bottom = (height - gap as f32 / 64.).max(0.);
            }
        }
        Some(ScrollTerms {
            reach: inset_points(reach),
            overlap: inset_points(overlap),
            keyboard,
        })
    }

    /// Current local observation for a mounted box under a reported route.
    pub fn local_safe_area(&self, target: ContentOwnerId) -> Option<SafeAreaInsets> {
        let (session, slot) = self.shown_node(target.node, target.generation)?;
        session.local_safe_area(slot).map(inset_points)
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn resize_recorded_viewport(
        &mut self,
        viewport: Viewport,
        recorded: Option<Arrival>,
    ) -> (Verdict, Option<Arrival>) {
        if recorded.is_some_and(|at| {
            !at.ms().is_finite() || at.ms() < 0. || at.ms() > exact_core_plan::MAX_CLOCK
        }) {
            return (Verdict::AppRefused, None);
        }
        match self.resize_viewport_at::<false, true>(viewport, None, recorded) {
            (Verdict::Accepted | Verdict::Idle, arrival) => (Verdict::Accepted, arrival),
            (refused, _) => (refused, None),
        }
    }

    pub(super) fn resize_viewport<const WITH_INSETS: bool>(
        &mut self,
        viewport: Viewport,
        insets: Option<[i32; 4]>,
    ) -> Verdict {
        self.resize_viewport_at::<WITH_INSETS, true>(viewport, insets, None)
            .0
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn resize_viewport_posted(&mut self, viewport: Viewport) -> Verdict {
        match self
            .resize_viewport_at::<false, false>(viewport, None, None)
            .0
        {
            Verdict::Idle => Verdict::Accepted,
            verdict => verdict,
        }
    }

    fn resize_inputs(&mut self, viewport: Viewport) -> Option<(Constraints, BodyFont)> {
        let (next, body) = sample(viewport)
            .inspect_err(|&key| self.log.resize_refused = Some(key))
            .ok()??;
        #[cfg(exact_material_type)]
        let body = self.window_font(body);
        Some((next, body))
    }

    fn resize_error(&mut self, error: ActionError) -> Verdict {
        let ActionError::Core(e) = error else {
            return Verdict::AppRefused;
        };
        if let CoreVerdict::Refused(RefusalCause::Fault(CoreFault::LayoutRefused(key))) = e {
            self.log.resize_refused = Some(key);
        }
        Verdict::CommitRefused
    }

    fn finish_resize(
        &mut self,
        viewport: Viewport,
        next: Constraints,
        body: BodyFont,
        changed: bool,
        split: bool,
    ) {
        if self.session.is_some() && (changed || split) {
            if DATA && self.window.points.is_some() {
                self.work_events();
                #[cfg(not(exact_core_no_std))]
                self.retire_clock_arm();
            }
            self.view.status.changed(split);
        }
        #[cfg(exact_engine_development)]
        if let Some(dev) = &mut self.inspect.dev {
            dev.viewport = viewport;
        }
        self.window.points = self
            .window
            .points
            .map(|_| [viewport.width, viewport.height]);
        self.window.viewport = next;
        self.window.body = body;
    }

    fn resize_viewport_at<const WITH_INSETS: bool, const DRAIN: bool>(
        &mut self,
        viewport: Viewport,
        insets: Option<[i32; 4]>,
        recorded: Option<Arrival>,
    ) -> (Verdict, Option<Arrival>) {
        if !WITH_INSETS {
            if DRAIN {
                self.drain();
            }
            self.log.resize_refused = None;
        }
        let Some((next, body)) = self.resize_inputs(viewport) else {
            return (Verdict::AppRefused, None);
        };
        let points = [viewport.width, viewport.height];
        let viewport_changed = next != self.window.viewport
            || body != self.window.body
            || self.window.points.is_some_and(|old| points != old);
        let insets = if WITH_INSETS {
            insets.filter(|value| *value != self.window.insets)
        } else {
            None
        };
        let linked = self
            .links
            .styles
            .is_some_and(|style| style.insets.is_some());
        if !viewport_changed && insets.is_none() && recorded.is_none() {
            return (Verdict::Idle, None);
        }

        if WITH_INSETS && DRAIN {
            self.drain();
        }
        let mut published = false;
        #[cfg(not(exact_core_no_std))]
        let live_now = match recorded {
            Some(at) => Some(at.ms()),
            None => self.read_live_now(),
        };
        let width_changed = ROUTES
            && (routing::width_class(next) != routing::width_class(self.window.viewport)
                || routing::split_thresholds_crossed(&self.plan, self.window.viewport, next));
        // An inspector uses the column rectangle even within one width class.
        #[cfg(exact_host_appkit)]
        let width_changed = width_changed
            || (ROUTES
                && next.width != self.window.viewport.width
                && self.inspector_column().is_some());
        if let Some(session) = &mut self.session {
            #[cfg(not(exact_core_no_std))]
            if let Some(now) = live_now {
                clock_arm::advance_to(session, now);
                session.set_change_key(Some(now));
            }
            let epoch = session.reader().epoch();
            let resized = if let Some(values) = insets.filter(|_| linked) {
                session.resize_sample_using(&self.view.sites.roots, next, body, points, |turn| {
                    turn.set_safe_area(values)
                })
            } else if viewport_changed && linked && self.window.env.is_some() {
                let mut core_env = self.window.layout_env();
                core_env.viewport = points;
                session.resize_sample_using(&self.view.sites.roots, next, body, points, |turn| {
                    turn.set_layout_env(core_env)
                })
            } else if viewport_changed {
                session.resize_sample(&self.view.sites.roots, next, body, points)
            } else {
                Ok(())
            };
            #[cfg(not(exact_core_no_std))]
            session.set_change_key(None);
            if let Err(error) = resized {
                return (self.resize_error(error), None);
            }
            published = epoch != session.reader().epoch()
                || (insets.is_some() && session.reads_safe_geometry());
            if width_changed {
                self.reproject(self.window.split_geometry_at(next));
            }
        }
        self.finish_resize(
            viewport,
            next,
            body,
            viewport_changed || published,
            width_changed,
        );
        if let Some(values) = insets {
            self.window.insets = values;
        }
        if let Some(boxed) = self.window.env.as_deref_mut() {
            boxed.env.viewport = points;
            boxed.font = viewport.font;
            if let Some(values) = insets {
                boxed.env.safe_area = values.map(|v| v as f32 / 64.);
            }
        }
        #[cfg(not(exact_core_no_std))]
        let arrival = recorded.or_else(|| live_now.and_then(|t| Arrival::try_from(t).ok()));
        #[cfg(exact_core_no_std)]
        let arrival = {
            let _ = recorded;
            None
        };
        if viewport_changed || published || self.session.is_none() || recorded.is_some() {
            #[cfg(exact_engine_development)]
            if DRAIN && !WITH_INSETS {
                // The viewport sample itself is replayed between recorded turns.
                let verdict = self.present_authored(Verdict::Accepted, &mut Vec::new());
                if verdict != Verdict::Accepted {
                    return (verdict, arrival);
                }
            }
            #[cfg(any(exact_orientationlock, feature = "development"))]
            self.refresh_orientation();
            (Verdict::Accepted, arrival)
        } else {
            (Verdict::Idle, None)
        }
    }

    /// Atomically apply a complete [`ViewportSample`] (size, font, safe area, regions,
    /// keyboard height, and canonical [`exact_engine_api::ViewportFold`]) in one staged turn,
    /// rolling back all copies (`LayoutEnv`, `exactViewport()`, and split geometry) on refusal
    /// (`LLP 1245.000` S1).
    pub fn resize_with_sample(&mut self, sample_in: ViewportSample) -> Verdict {
        let gap = self
            .window
            .env
            .as_deref()
            .map_or(0., |b| b.env.keyboard_gap);
        self.resize_placed(sample_in, gap)
    }

    /// Change the preferences alone. The host has not measured a keyboard by reporting them.
    pub fn resize_preferences(&mut self, preferences: u32) -> Verdict {
        let mut next = self.viewport_sample();
        next.preferences = preferences;
        let gap = self.window.layout_env().keyboard_gap;
        self.resize_placed_at::<true>(next, gap, None, None, false)
    }

    /// Commit the host measurement and the clearance already supplied by placement together.
    pub fn resize_placed(&mut self, sample_in: ViewportSample, gap: f32) -> Verdict {
        self.resize_placed_at::<true>(sample_in, gap, None, None, true)
    }

    /// Install the document's native targets and viewport as a single sample.
    pub fn resize_placed_chain(
        &mut self,
        sample: ViewportSample,
        gap: f32,
        bands: &[NativeBand],
    ) -> Verdict {
        self.resize_native(sample, gap, NativeReport::chain(bands))
    }

    pub fn resize_native(
        &mut self,
        sample: ViewportSample,
        gap: f32,
        bands: NativeReport<'_>,
    ) -> Verdict {
        if !bands.valid() {
            return Verdict::AppRefused;
        }
        self.resize_placed_at::<true>(sample, gap, None, Some(bands), true)
    }

    fn resize_placed_at<const DRAIN: bool>(
        &mut self,
        sample_in: ViewportSample,
        gap: f32,
        window: Option<exact_engine_api::WindowInsets>,
        document: Option<NativeReport<'_>>,
        reports_keyboard: bool,
    ) -> Verdict {
        self.log.resize_refused = None;
        if !gap.is_finite() || gap < 0. || sample_in.validate().is_err() {
            return Verdict::AppRefused;
        }
        let viewport = sample_in.viewport();
        let Some((next, body)) = self.resize_inputs(viewport) else {
            return Verdict::AppRefused;
        };
        let mut core_env = to_core_env(&sample_in);
        core_env.keyboard_gap = gap.min(sample_in.keyboard_height);
        let Some(next_insets) = core_env.safe_area_units() else {
            return Verdict::AppRefused;
        };
        let prev_env = self.window.layout_env();
        if let Some(window) = window {
            core_env.window_content = window.content.map(inset_edges);
            core_env.screen = window.screen.map(inset_edges);
            if core_env.validate().is_err() {
                return Verdict::AppRefused;
            }
        } else {
            core_env.window_content = prev_env.window_content;
            core_env.screen = prev_env.screen;
        }
        // Keep one immutable answer through layout and publication. Updates to
        // unrelated viewport facts (for example a keyboard event) retain it.
        let previous = self.window.env.as_deref().and_then(|e| e.chain.as_ref());
        let bands = if window.is_some() || document.is_some() {
            document.filter(|entries| !entries.bands.is_empty())
        } else {
            previous.map(|p| p.report())
        };
        let chain_changed = previous.map(|p| p.report()) != bands;
        let had_keyboard = self
            .window
            .env
            .as_deref()
            .is_some_and(|e| e.keyboard_reported);
        let keyboard_reported = had_keyboard
            || (reports_keyboard
                && DATA
                && self.session.as_ref().map_or_else(
                    || exact_core_plan::geometry_keyboard(&self.plan),
                    |s| s.reads_keyboard_geometry(),
                ));
        let keyboard_changed = keyboard_reported
            && (!had_keyboard
                || core_env.keyboard_height != prev_env.keyboard_height
                || core_env.keyboard_gap != prev_env.keyboard_gap);
        let chain = if chain_changed {
            bands.and_then(NativeReport::snapshot)
        } else {
            previous.cloned()
        };
        let points = [sample_in.width, sample_in.height];
        let viewport_changed = next != self.window.viewport
            || body != self.window.body
            || self.window.points.is_some_and(|old| points != old);
        let env_changed = core_env != prev_env
            || next_insets != self.window.insets
            || sample_in.preferences != self.window.preferences();
        let next_split_geom =
            routing::viewport_geometry_from_fold(next, &core_env.fold, sample_in.preferences);
        let prev_split_geom = self.window.split_geometry();
        let split_changed = ROUTES
            && (next_split_geom != prev_split_geom
                || routing::width_class(next) != routing::width_class(self.window.viewport)
                || routing::split_thresholds_crossed(&self.plan, self.window.viewport, next));
        if !viewport_changed && !env_changed && !split_changed {
            if !chain_changed && !keyboard_changed {
                return Verdict::Idle;
            }
            // An ancestor can move without changing any layout constraints.
            if self.window.env.is_some() {
                if DRAIN {
                    self.drain();
                }
                let env = self.window.env.as_deref_mut().unwrap();
                env.chain = chain;
                env.keyboard_reported = keyboard_reported;
                if keyboard_changed
                    || self
                        .session
                        .as_ref()
                        .is_some_and(|s| s.reads_native_chain())
                {
                    self.view.status.changed(false);
                    return Verdict::Accepted;
                }
                return Verdict::Idle;
            }
        }
        if DRAIN {
            self.drain();
        }
        let linked_env = self
            .links
            .styles
            .is_some_and(|style| style.insets.is_some());
        let mut published = false;
        #[cfg(not(exact_core_no_std))]
        let live_now = self.read_live_now();
        if let Some(session) = &mut self.session {
            #[cfg(not(exact_core_no_std))]
            if let Some(now) = live_now {
                clock_arm::advance_to(session, now);
                session.set_change_key(Some(now));
            }
            let epoch = session.reader().epoch();
            let vp_sample = Sample {
                preferences: sample_in.preferences,
                ..Sample::from_env(&core_env)
            };
            let resized = session.resize_env_sample(
                &self.view.sites.roots,
                next,
                body,
                vp_sample,
                linked_env.then_some(core_env),
                ROUTES.then_some(next_split_geom),
            );
            #[cfg(not(exact_core_no_std))]
            session.set_change_key(None);
            if let Err(error) = resized {
                return self.resize_error(error);
            }
            published = epoch != session.reader().epoch()
                || keyboard_changed
                || (session.reads_native_chain() && chain_changed)
                || ((core_env.safe_area != prev_env.safe_area
                    || core_env.regions != prev_env.regions)
                    && session.reads_safe_geometry());
            if split_changed {
                self.reproject(next_split_geom);
            }
        }
        self.finish_resize(
            viewport,
            next,
            body,
            viewport_changed || published,
            split_changed,
        );
        self.window.insets = next_insets;
        let default_fold = exact_core::layout_seam::ViewportFold::continuous();
        if chain.is_some()
            || keyboard_reported
            || core_env.window_content.is_some()
            || core_env.screen.is_some()
            || core_env.regions.present
            || (self.window.points.is_some() && sample_in.safe_area != inset_points(next_insets))
            || core_env.fold != default_fold
            || core_env.keyboard_height != 0.0
            || sample_in.preferences != 0
            || self.window.env.is_some()
        {
            self.window.env = Some(Box::new(state::BoxedEnv {
                chain,
                keyboard_reported,
                announced_keyboard: self
                    .window
                    .env
                    .as_ref()
                    .map_or(0., |v| v.announced_keyboard),
                env: core_env,
                preferences: sample_in.preferences,
                font: sample_in.font,
            }));
        }
        if viewport_changed || published || split_changed || self.session.is_none() {
            #[cfg(any(exact_orientationlock, feature = "development"))]
            self.refresh_orientation();
            Verdict::Accepted
        } else {
            Verdict::Idle
        }
    }

    /// Return the current committed [`ViewportSample`] held by this engine (`LLP 1245.000` S1).
    pub fn viewport_sample(&self) -> ViewportSample {
        let env = self.window.layout_env();
        ViewportSample {
            preferences: self.window.preferences(),
            ..from_core_env(&env, self.window.font_points())
        }
    }

    /// Return the current committed canonical [`exact_engine_api::ViewportFold`].
    pub fn viewport_fold(&self) -> exact_engine_api::ViewportFold {
        *self.window.fold()
    }

    /// Publish primary scrolls and multiline fields with matching inset reads.
    /// A zero credit still needs a slot for a later same-revision update.
    #[cfg(exact_native)]
    pub fn navigation_scroll_clearances(&self) -> Vec<(u32, NavigationClearance)> {
        let snapshot = self.view.scene.snapshot();
        let measured = |node| self.navigation_clearance(snapshot.header.revision, node);
        let primary = snapshot
            .rows::<exact_scene::Chrome>()
            .values()
            .filter_map(|(row, _)| (row.scroll != 0).then_some(row.scroll));
        let editors = snapshot
            .rows::<exact_scene::FieldHints>()
            .values()
            .filter_map(|(row, _)| {
                let item = snapshot.item(row.node)?;
                if item.node.flags & exact_scene::flag::FIELDMULTILINE == 0 {
                    return None;
                }
                let value = measured(row.node)?;
                (value.edges != 0).then_some((row.node, value))
            });
        primary
            .filter_map(|node| Some((node, measured(node)?)))
            .chain(editors)
            .collect()
    }

    /// The first viewport sample can precede open. Once mounted, use the session's
    /// cached request so layout callbacks do not scan the plan.
    pub fn reads_native_hierarchy(&self, routed: bool) -> bool {
        if routed && self.plan.router.is_none() {
            return false;
        }
        self.session.as_ref().map_or_else(
            || exact_core_plan::geometry_hierarchy(&self.plan),
            |s| s.reads_native_hierarchy(),
        )
    }

    /// The document root owns the window fit, even when a nested route declares its own.
    #[cfg(exact_native)]
    pub fn viewport_cover(&self) -> bool {
        let Some(session) = &self.session else {
            return exact_core_plan::native_tables::opening_viewport_cover(&self.plan);
        };
        // The host fits an opened route before taking its first scene.
        self.view
            .sites
            .roots
            .first()
            .and_then(|&root| session.reader().get(root))
            .and_then(|row| row.properties.carried())
            .and_then(|set| {
                carried::column_text(set.as_ref(), PropId::ViewportFit).map(|word| *word == "cover")
            })
            .unwrap_or(false)
    }

    /// Monotonic layout pass stamp for host diagnostics.
    pub fn viewport_layout_pass(&self) -> u64 {
        self.session
            .as_ref()
            .map_or(0, |session| session.reader().epoch())
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> EnvViewport
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn resize_with_sample(&mut self, sample: ViewportSample) -> Verdict {
        CoreEngine::resize_with_sample(self, sample)
    }
}

/// The run style of a measured text before its own rows: the kernel's initial run style,
/// written out because building it from the style rows links the whole row table.
#[cfg(not(exact_core_no_std))]
pub(super) fn measure_style() -> exact_schema::TextStyle {
    exact_schema::TextStyle::initial()
}

/// The paragraph of a measured text before its own rows: the kernel's initial paragraph,
/// with `strut` as its strut.
#[cfg(not(exact_core_no_std))]
pub(super) fn measure_paragraph(strut: exact_schema::TextStyle) -> exact_schema::Paragraph {
    exact_schema::Paragraph::initial(strut)
}

#[cfg(not(exact_core_no_std))]
pub(super) fn paragraph_hyphens(value: u8) -> exact_schema::Hyphens {
    value
        .checked_sub(1)
        .and_then(exact_schema::Hyphens::from_wire)
        .unwrap_or_default()
}

#[cfg(not(exact_core_no_std))]
pub(super) fn compact_white_space(value: u8) -> exact_schema::WhiteSpace {
    use exact_schema::WhiteSpace::*;
    match value {
        1 => Nowrap,
        2 => Pre,
        3 => PreWrap,
        4 => PreLine,
        _ => Normal,
    }
}

#[cfg(not(exact_core_no_std))]
pub(super) fn text_white_space(
    field: bool,
    markdown: bool,
    authored: exact_schema::WhiteSpace,
) -> exact_schema::WhiteSpace {
    if (field && !authored.preserves())
        || (markdown && authored == exact_schema::WhiteSpace::Normal)
    {
        exact_schema::WhiteSpace::PreWrap
    } else {
        authored
    }
}

/// The kernel's request for one run of resolved text: the size, effective weight and line
/// height the core resolved, on the default style.
#[cfg(not(exact_core_no_std))]
pub(super) fn measure_points<const SELECT: u32>(
    platform: Box<dyn StyledPlatform>,
) -> MeasurePoints {
    use exact_schema::{
        AxisOffer, Direction, FontStyle, OverflowWrap, Paragraph, TextAlign, TextMeasureRequest,
        TextOverflow, TextRun, TextStyle, TextWrapStyle, WhiteSpace,
    };
    let base = measure_style();
    let plain = measure_paragraph(base);
    Rc::new(move |r: &TextRequest<'_>| {
        let style = TextStyle {
            font_size: r.size,
            font_weight: r.weight,
            font_style: FontStyle::from_wire(r.face.slant).unwrap_or_default(),
            font_family: r.face.family,
            font_variant_numeric: r.face.numeric,
            line_height: r.leading,
            letter_spacing: f32::from_bits(r.typography.spacing),
            ..base
        };
        let direction = match r.direction {
            exact_core_plan::Direction::Ltr => Direction::Ltr,
            exact_core_plan::Direction::Rtl => Direction::Rtl,
        };
        let alignment = r
            .alignment
            .checked_sub(1)
            .and_then(TextAlign::from_wire)
            .unwrap_or(TextAlign::Start);
        let hyphens = paragraph_hyphens(r.typography.hyphens);
        let single_run;
        let multi_runs;
        let runs: &[TextRun<'_>] = if r.runs.is_empty() {
            #[cfg(exact_no_markdown)]
            let displayed = alloc::borrow::Cow::Borrowed(r.text);
            #[cfg(not(exact_no_markdown))]
            let displayed = if SELECT & exact_core_plan::CARRIED != 0 && r.markdown {
                alloc::borrow::Cow::Owned(crate::carried::markdown_text(r.text))
            } else {
                alloc::borrow::Cow::Borrowed(r.text)
            };
            let shown = hyphens.shown(displayed);
            single_run = [TextRun::new(shown, style)];
            &single_run
        } else {
            multi_runs = r
                .runs
                .iter()
                .map(|run| {
                    let run_style = TextStyle {
                        font_size: run.size,
                        font_weight: run.weight,
                        font_style: FontStyle::from_wire(run.face.slant).unwrap_or_default(),
                        font_family: run.face.family,
                        font_variant_numeric: run.face.numeric,
                        line_height: run.leading.or(r.leading),
                        letter_spacing: run.letter_spacing,
                        ..base
                    };
                    let shown = hyphens.shown(alloc::borrow::Cow::Borrowed(run.text));
                    TextRun::new(shown, run_style)
                })
                .collect::<Vec<_>>();
            &multi_runs
        };
        let request = TextMeasureRequest {
            runs,
            paragraph: Paragraph {
                strut: style,
                direction,
                text_align: alignment.physical(direction),
                line_clamp: r.typography.clamp,
                text_overflow: if r.typography.overflow != 0 {
                    TextOverflow::from_wire(r.typography.overflow).unwrap_or_default()
                } else if r.text_overflow == 1 {
                    TextOverflow::Ellipsis
                } else {
                    plain.text_overflow
                },
                overflow_wrap: OverflowWrap::from_wire(r.typography.overflow_wrap)
                    .unwrap_or_default(),
                text_box_trim: exact_schema::TextBoxTrim::from_wire(r.typography.text_box_trim())
                    .unwrap_or_default(),
                text_box_edge: exact_schema::TextBoxEdge::from_wire(r.typography.text_box_edge())
                    .unwrap_or_default(),
                text_wrap_style: TextWrapStyle::from_wire(r.typography.text_wrap_style)
                    .unwrap_or_default(),
                hyphens,
                white_space: text_white_space(
                    r.field,
                    r.markdown,
                    if r.typography.whitespace != 0 {
                        WhiteSpace::from_wire(r.typography.whitespace).unwrap_or_default()
                    } else {
                        compact_white_space(r.white_space)
                    },
                ),
                ..plain
            },
            width: if r.min_content {
                AxisOffer::MinContent
            } else if r.width.is_finite() {
                AxisOffer::Definite(r.width)
            } else {
                AxisOffer::MaxContent
            },
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        };
        let m = if r.single_line_field {
            platform.measure_single_line_field(&request)
        } else if r.field {
            platform.measure_field(&request)
        } else {
            platform.measure(&request)
        };
        [m.width, m.height, m.baseline]
    })
}

#[cfg(exact_core_no_std)]
pub(super) fn measure_points<const SELECT: u32>(
    platform: Box<dyn StyledPlatform>,
) -> MeasurePoints {
    use exact_scene::text::{AxisOffer, Measurement, ResolvedStyle, TextRun};
    Rc::new(move |r: &TextRequest<'_>| {
        let single_run;
        let multi_runs;
        let runs: &[TextRun<'_>] = if r.runs.is_empty() {
            single_run = [TextRun::new(r.text, ResolvedStyle { font_size: r.size })];
            &single_run
        } else {
            multi_runs = r
                .runs
                .iter()
                .map(|run| {
                    TextRun::new(
                        run.text,
                        ResolvedStyle {
                            font_size: run.size,
                        },
                    )
                })
                .collect::<Vec<_>>();
            &multi_runs
        };
        let m = platform.measure(&Measurement {
            runs,
            width: if r.min_content {
                AxisOffer::MinContent
            } else if r.width.is_finite() {
                AxisOffer::Definite(r.width)
            } else {
                AxisOffer::MaxContent
            },
        });
        [m.width, m.height, m.baseline]
    })
}

/// The room a turn list keeps after a host forgets turns: what it holds, and at least as
/// many as a list that has held one turn has room for, so a list a backlog grew gives the
/// backlog's room back and one a host empties turn by turn reallocates nothing.
pub(super) fn release_room<T>(list: &mut Vec<T>) {
    const KEPT: usize = 4;
    if list.capacity() > KEPT.max(list.len()) * 4 {
        list.shrink_to(KEPT);
    }
}

/// A layout refused by a solver, as a host reads it: the refusal's public name and what
/// the author does about it.
pub(super) fn layout_refusal(key: LayoutRefusalKey) -> Refusal {
    Refusal {
        reason: Reason::Table,
        detail: key.key().into(),
        fix: key.fix(),
    }
}

/// One release queue polled after another is empty.
pub(super) fn after(
    first: Option<LayoutRetirement>,
    then: Option<LayoutRetirement>,
) -> Option<LayoutRetirement> {
    match (first, then) {
        (Some(mut first), Some(mut then)) => Some(Box::new(move || first() && then())),
        (first, then) => first.or(then),
    }
}

/// A host's sample as the session takes it: its viewport and its body font. `None` is a
/// viewport that is not representable or a body of zero; a body outside the range of
/// a font size is the range's refusal.
pub(super) fn sample(v: Viewport) -> Result<Option<(Constraints, BodyFont)>, LayoutRefusalKey> {
    let Some(space) = Constraints::from_points(v.width, v.height) else {
        return Ok(None);
    };
    match BodyFont::at(v.font) {
        Ok(body) => Ok(body.map(|body| (space, body))),
        Err(CoreFault::LayoutRefused(key)) => Err(key),
        Err(_) => Ok(None),
    }
}

#[cfg(exact_tier2_text)]
pub(super) enum Tier2DriverHook {
    Override(Box<dyn FnMut() -> Box<dyn LayoutDriver>>),
    Attach(Box<dyn FnMut() -> ShaperAttachHook>),
}

#[cfg(exact_tier2_text)]
impl Tier2DriverHook {
    pub(super) fn apply(&mut self, inputs: &mut SessionInputs) {
        match self {
            Self::Override(make) => inputs.driver_instance = Some(make()),
            Self::Attach(make) => inputs.shaper_attach = Some(make()),
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
{
    /// Install a per-session Tier-2 layout driver factory and opaque host handle
    /// (for example the session's font catalogue) used when opening this engine
    /// under dynamic links.
    #[cfg(exact_tier2_text)]
    pub fn set_tier2_layout_factory(
        &mut self,
        factory: Box<dyn FnMut() -> Box<dyn LayoutDriver>>,
        host_handle: Box<dyn Any>,
    ) {
        self.host.tier2_driver = Some(Tier2DriverHook::Override(factory));
        self.host.tier2_handle = Some(host_handle);
    }

    /// Install a per-session Tier-2 late-bound shaper attachment hook and opaque host
    /// handle for generated Tier-2 products whose `links.layout` is `driver_*_tier2`
    /// (`LLP 1236.000` D1, `P9`).
    #[cfg(exact_tier2_text)]
    pub fn set_tier2_shaper_attach(
        &mut self,
        attach: Box<dyn FnMut() -> ShaperAttachHook>,
        host_handle: Box<dyn Any>,
    ) {
        self.host.tier2_driver = Some(Tier2DriverHook::Attach(attach));
        self.host.tier2_handle = Some(host_handle);
    }

    /// Borrow the session-local Tier-2 host handle installed by the platform adapter.
    #[cfg(exact_tier2_text)]
    pub fn tier2_host_handle(&self) -> Option<&dyn Any> {
        self.host.tier2_handle.as_deref()
    }

    pub fn set_layout_env_revision(&mut self, rev: u64) {
        if let Some(session) = self.session.as_mut() {
            session.set_layout_env_revision(rev);
            #[cfg(exact_tier2_text)]
            self.view.status.force_whole_projection();
        }
    }

    /// The work counted at the loops that can grow with a table: zero in a release build
    /// and before boot.
    pub fn table_work(&self) -> Option<exact_core::table_work::TableCounters> {
        Some(self.session.as_ref()?.core().table_work().read())
    }

    /// The session's development work counters: zero in a release build and before boot.
    pub fn work(&self) -> Option<crate::Counters> {
        let core = self.session.as_ref()?.core();
        Some((
            core.counters(),
            core.layout_counters(),
            core.demand_counters(),
        ))
    }
}

#[cfg(all(test, not(exact_core_no_std)))]
mod tests;

/// On each overflowing axis the document fills the owner. Only travel beyond the inner
/// clip adds travel. The host adjusts its own safe area separately.
pub(super) fn publish_overflow<const SELECT: u32>(
    core: &exact_core_plan::paint::Reader<'_>,
    sides: &mut Sides,
    host: &exact_core::scene_names::HostRow,
    clips: bool,
    drag_start: bool,
    extended: Option<exact_core::layout_seam::Extended>,
    item: &exact_scene::Node,
    style: Option<&exact_core::style_ir::ComputedStyle>,
) -> Result<(), &'static str> {
    use super::publication::side;
    use exact_core::scene_delta::columns::Value;
    let (node, row) = (host.node, &host.row);
    let (width, height) = (item.width, item.height);
    if item.flags & exact_scene::flag::SCROLLS == 0 {
        // An overflow clip can have no scrollport. Its padding edge is
        // the inner edge of each painted border, even without travel.
        // Text paints its own ink. Module children live in the platform view tree.
        if !host.children.is_empty()
            || item.kind == Kind::Text as u32
            || (cfg!(exact_native) && item.kind == Kind::NativeView as u32)
        {
            let [top, right, bottom, left] = extended
                .map_or_else(Default::default, |e| e.border)
                .widths
                .map(f32::from_bits);
            side(
                sides,
                ClipRect::new(
                    node,
                    left,
                    top,
                    (width - left - right).max(0.),
                    (height - top - bottom).max(0.),
                ),
            );
        }
        return Ok(());
    }
    let dismissal = if const { SELECT & exact_core_plan::CARRIED != 0 } {
        let props = row.properties.carried();
        match props
            .as_ref()
            .and_then(|props| props.get(exact_core_plan::vocab::PropId::KeyboardDismissMode as u16))
        {
            Some(Value::Str(mode)) => mode.with_str(|name| match name {
                "on-drag" => 1,
                "interactive" => 2,
                "on-drag-with-accessory" => 3,
                "interactive-with-accessory" => 4,
                _ => 0,
            }),
            _ => 0,
        }
    } else {
        0
    };
    // A native offset is scalar. Send the same axis that will interpret it,
    // even when all travel comes from insets and the layout has no overflow.
    let report_axis = if SELECT & exact_core_plan::SCROLL_ACTIONS == 0
        || item.flags & (exact_scene::flag::SCROLLCHANGES | exact_scene::flag::SCROLLCOMPLETION)
            == 0
    {
        0
    } else if extended.is_some_and(|e| e.horizontal_scroll())
        && (SELECT & exact_core_plan::WINDOWS == 0 || core.list_total_count(row.id).is_none())
    {
        1
    } else {
        2
    };
    let publish = |sides: &mut Sides, width, height| {
        if dismissal != 0 || report_axis != 0 || drag_start || width > 0. || height > 0. {
            let row = ScrollExtent::new(node, width, height, dismissal, report_axis);
            #[cfg(exact_native)]
            let row = ScrollExtent {
                drag_start: drag_start.into(),
                ..row
            };
            side(sides, row);
        }
    };
    if !clips || host.children.is_empty() {
        publish(sides, 0., 0.);
        return Ok(());
    }
    let p = row
        .layout
        .ok_or("missing scrollport layout")?
        .scroll_port(extended);
    side(sides, ClipRect::new(node, p.left, p.top, p.width, p.height));
    // A short document can be smaller than the owner. Filling the port
    // there would turn UIKit's adjusted insets into extra travel.
    let span = |owner, travel: f64| {
        if travel > 0. {
            owner + travel as f32
        } else {
            0.
        }
    };
    let clipped = |axis: usize| style.is_some_and(|s| matches!(s.overflow[axis], 1 | 4));
    // Zero lets the host infer horizontal travel from clipped descendants.
    let content_width = if clipped(0) {
        width
    } else {
        span(width, p.horizontal_maximum)
    };
    // Bound hidden overflow without stretching short content under native insets.
    let content_height = if p.maximum > 0. && clipped(1) {
        height
    } else {
        span(height, p.maximum)
    };
    publish(sides, content_width, content_height);
    Ok(())
}
