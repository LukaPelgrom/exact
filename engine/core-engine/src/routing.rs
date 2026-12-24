use super::*;
use core::ops::Range;
use exact_core_plan::RouteLinks;
use exact_route::{Router, StackPresentation, ViewportGeometry};
use exact_scene::Rows;

#[derive(Default)]
pub(super) struct Entries {
    pub rows: Rows<Entry>,
    #[cfg(all(exact_native, exact_host_appkit))]
    pub history: Option<Box<crate::input::wheel::History>>,
    inspector: Option<VisitPlacement>,
    #[cfg(exact_native)]
    search: Option<VisitPlacement>,
    undimmed: Vec<(u64, SlotId)>,
    #[cfg(exact_host_appkit)]
    inspector_column: Option<exact_route::ColumnRect>,
    #[cfg(exact_native)]
    pub pushed: alloc::collections::BTreeSet<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct VisitPlacement {
    visit: u64,
    source: u64,
    slot: SlotId,
}

impl Entries {
    #[cfg(exact_native)]
    fn project_search(&mut self, search: VisitPlacement, router: &Router) {
        let Some(tab) = router.tabs.iter().find(|t| t.name == router.tab) else {
            return;
        };
        let Some(start) = tab.stack.iter().position(|e| e.id == search.source) else {
            return;
        };
        let pages = &tab.stack[start..];
        let Some(end) = pages.iter().position(|e| e.id == search.visit) else {
            return;
        };
        self.search = Some(search);
        // A page opened from the results stays in front. A sheet still covers both.
        if self.rows[&search.visit].0.column != 0
            || self.rows[&search.visit].0.modal_group != 0
            || pages[end + 1..]
                .iter()
                .any(|e| self.rows[&e.id].0.modal_group == 0)
        {
            return;
        }
        let last = self.rows[&search.visit].0.order;
        for page in &pages[1..=end] {
            self.rows.get_mut(&page.id).unwrap().0.order -= 1;
        }
        self.rows.get_mut(&search.source).unwrap().0.order = last;
    }

    fn interaction(&mut self, visit: u64, slot: SlotId, live: bool) {
        let group = self.rows[&visit].0.modal_group;
        for (row, _) in self.rows.values_mut() {
            if row.modal_group == group {
                *row = row.with_presenter_live(live);
            }
        }
        self.undimmed.retain(|(id, _)| *id != visit);
        if live {
            self.undimmed.push((visit, slot));
        }
    }

    fn attach(&mut self, inspector: VisitPlacement) {
        // The first three partitions belong to the route's split columns.
        let row = &mut self.rows.get_mut(&inspector.visit).unwrap().0;
        row.column = 3;
        row.modal_group = 0;
        self.inspector = Some(inspector);
    }

    fn detach(&mut self, visit: u64) {
        self.inspector = None;
        let row = &mut self.rows.get_mut(&visit).unwrap().0;
        row.column = 0;
        row.modal_group = u32::try_from(visit.saturating_add(1)).unwrap_or(u32::MAX);
    }
}

fn inspected_pair(router: &Router, entries: &Entries, plan: &Plan) -> Option<(u64, u64)> {
    let tab = router.tabs.iter().find(|t| t.name == router.tab)?;
    let [.., detail, info] = tab.stack.as_slice() else {
        return None;
    };
    let base = entries.rows.get(&detail.id)?.0;
    let panel = entries.rows.get(&info.id)?.0;
    (base.modal_group == 0
        && base.column > 0
        && (panel.presentation == Presentation::Sheet as u32
            || panel.presentation == Presentation::Inspector as u32)
        && plan
            .route_inspectors
            .binary_search_by_key(&panel.route, |r| r.route.0 + 1)
            .is_ok())
    .then_some((detail.id, info.id))
}

/// The location table's spelling of a router's top visit, which an action may have written
/// in another spelling: `None` when the table refuses it. A router write is admitted by
/// this rule and a committed router's URL is spelled by it.
fn spelled(plan: &Plan, router: &Router) -> Option<String> {
    #[cfg(exact_native)]
    {
        let has_tabs = plan.routes.iter().any(|r| r.tab);
        let declared = |name: &str| {
            if has_tabs {
                plan.routes
                    .iter()
                    .any(|r| r.tab && plan.str(r.name) == name)
            } else {
                plan.routes
                    .first()
                    .is_some_and(|r| plan.str(r.name) == name)
            }
        };
        if !router.tabs.iter().all(|tab| declared(&tab.name)) {
            return None;
        }
    }
    let top = exact_route::top(router)?;
    exact_core_route::canonical_url(plan, Some(&top.location())).ok()
}

pub(super) fn viewport_geometry_from_fold(
    viewport: Constraints,
    fold: &exact_core::layout_seam::ViewportFold,
    preferences: u32,
) -> ViewportGeometry {
    let width_px = u32::try_from((viewport.width / 64).max(0)).unwrap_or(0);
    let dual_screen = fold.cols >= 2;
    if !dual_screen {
        return ViewportGeometry {
            compact_split: preferences & (1 << 30) != 0,
            ..ViewportGeometry::new(width_px, false)
        };
    }
    let vp_width = viewport.width as f32 / 64.0;
    if let Some((left_w, right_x, _right_w)) = fold.vertical_split_bounds(vp_width) {
        let hinge_x = round_u32(left_w);
        let hinge_end = round_u32(right_x);
        let hinge_w = hinge_end.saturating_sub(hinge_x);
        ViewportGeometry::with_separating_hinge(
            width_px,
            true,
            fold.separating || hinge_w == 0,
            hinge_x,
            hinge_w,
        )
    } else {
        ViewportGeometry::new(width_px, true)
    }
}

#[inline]
fn round_u32(v: f32) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    let x = f64::from(v) + 0.5;
    if x >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        x as u32
    }
}

pub(super) fn width_class(viewport: Constraints) -> exact_route::WidthClass {
    let width_px = u32::try_from((viewport.width / 64).max(0)).unwrap_or(0);
    ViewportGeometry::new(width_px, false).width_class()
}

/// Inspect the committed scene reader for outlet `(x_px, width_px, rtl)` and whether any
/// `navigationSplit="placeholder"` box is mounted (`LLP 1212.003` D1).
pub(super) fn outlet_geometry<const DATA: bool, const SELECT: u32>(
    session: &Session<DATA, SELECT>,
    fallback_width: u32,
) -> (u32, u32, bool, bool) {
    let reader = session.reader();
    let mut outlet_x = 0u32;
    let mut outlet_w = fallback_width;
    let mut rtl = false;
    let mut found_outlet = false;
    let mut has_placeholder = false;
    for i in 0..reader.len() {
        let Some(node) = reader.node_at(i) else {
            continue;
        };
        if !found_outlet
            && node
                .properties
                .string(exact_core::scene_delta::StringProperty::NavigationBack)
                .is_some()
        {
            if let Some(layout) = node.layout {
                let w = u32::try_from((layout.rect.width / 64).max(0)).unwrap_or(0);
                let x = u32::try_from((layout.rect.x / 64).max(0)).unwrap_or(0);
                if w > 0 {
                    outlet_x = x;
                    outlet_w = w;
                }
                rtl = layout.direction == exact_core::style_ir::Direction::Rtl;
                found_outlet = true;
            }
        }
        if !has_placeholder && publication::is_split_placeholder(&node) {
            has_placeholder = true;
        }
    }
    (outlet_x, outlet_w, rtl, has_placeholder)
}

/// True iff resizing between `old` and `next` crosses any `plan.route_splits` `min_width`
/// threshold (`LLP 1212.000` D2; O(S), zero work when `route_splits` is empty per P1/P9).
pub(super) fn split_thresholds_crossed(plan: &Plan, old: Constraints, next: Constraints) -> bool {
    if plan.route_splits.is_empty() {
        return false;
    }
    let old_px = u32::try_from((old.width / 64).max(0)).unwrap_or(0);
    let next_px = u32::try_from((next.width / 64).max(0)).unwrap_or(0);
    plan.route_splits
        .iter()
        .any(|s| (old_px >= s.min_width) != (next_px >= s.min_width))
}

fn scene_presentation(p: StackPresentation) -> Presentation {
    match p {
        StackPresentation::Push => Presentation::Push,
        StackPresentation::Sheet | StackPresentation::ModalOnCompact => Presentation::Sheet,
        StackPresentation::FullScreen => Presentation::FullScreen,
    }
}

/// A committed router has a top visit and a representable order for each entry. The URL is
/// the location table's spelling of the top visit and never the raw visit: `None` when the
/// table refuses it, as it can a launch's. A product that links no router (`ROUTES` false)
/// has none, and links none of this.
pub(super) fn projection<const DATA: bool, const ROUTES: bool, const SELECT: u32>(
    plan: &Plan,
    session: &Session<DATA, SELECT>,
    geom: ViewportGeometry,
) -> Option<(String, Entries)> {
    let route = if ROUTES { session.route() } else { None };
    let Some((routes, value)) = route else {
        return Some(("/".into(), Entries::default()));
    };
    let router = routes.router(value).expect("validated router");
    let url = routes.spelled(value, |router| spelled(plan, router))??;
    let mut entries = Entries::default();
    #[cfg(all(exact_native, exact_host_appkit))]
    if plan
        .handlers
        .iter()
        .any(|h| h.event == EventKind::Historyswipe)
    {
        entries.history = Some(Box::new(crate::input::wheel::History::new(&router)));
    }
    #[cfg(exact_native)]
    let selected = routes
        .table
        .routes
        .iter()
        .position(|r| r.tab && r.name == router.tab);
    let projected = exact_route::project_stacks_with_presentation_requests(
        &routes.table,
        &router,
        routes.presentations(),
        routes.splits(),
        geom,
        |visit| session.presentation_request(visit),
    );
    #[cfg(exact_native)]
    let mut modal_group_counts: alloc::collections::BTreeMap<u32, u32> =
        alloc::collections::BTreeMap::new();
    let visits = router.tabs.iter().flat_map(|t| t.stack.iter());
    for (order, (item, visit)) in projected.iter().zip(visits).enumerate() {
        let presentation = scene_presentation(item.presentation) as u32;
        let modal_group = item.modal_group.map_or(0, |g| {
            u32::try_from(g.saturating_add(1)).unwrap_or(u32::MAX)
        });
        let mut row = Entry::new(
            item.visit_id,
            0,
            0,
            order as u32,
            presentation,
            item.route,
            modal_group,
            u32::from(item.column),
        );
        row.presented_stack = item.presented_stack;
        #[cfg(exact_native)]
        {
            if selected.is_some() {
                row.order = if item.presented_stack != 0 {
                    item.order
                } else {
                    0
                };
            }
            if modal_group == 0 {
                if selected.map_or(order > 0, |_| item.order > 0) {
                    entries.pushed.insert(item.visit_id);
                }
            } else {
                let count = modal_group_counts.entry(modal_group).or_insert(0);
                if *count > 0 {
                    entries.pushed.insert(item.visit_id);
                }
                *count += 1;
            }
        }
        entries.rows.insert(item.visit_id, (row, visit.url.clone()));
    }
    let pair = (!plan.route_inspectors.is_empty())
        .then(|| inspected_pair(&router, &entries, plan))
        .flatten();
    if let Some((_, visit)) = pair {
        entries.rows.get_mut(&visit).unwrap().0.presentation = Presentation::Inspector as u32;
    }
    // The placeholder starts its own column on the selected tab. Portable
    // entries count from the first tab, native entries from the selected root.
    if !plan.route_splits.is_empty() {
        let (outlet_x, outlet_w, rtl, has_placeholder) = outlet_geometry(session, geom.width_px);
        if has_placeholder || (cfg!(exact_host_appkit) && pair.is_some()) {
            let active = exact_route::active_split_layout(
                &router,
                &projected,
                routes.splits(),
                geom,
                outlet_x,
                outlet_w,
                rtl,
                has_placeholder,
            );
            #[cfg(exact_host_appkit)]
            if let Some((detail, _)) = pair {
                let column = entries.rows[&detail].0.column;
                entries.inspector_column = active
                    .columns
                    .into_iter()
                    .find(|c| u32::from(c.column) == column);
            }
            if let Some((ph_route, ph_col)) = active.placeholder {
                let placeholder_visit = exact_route::PLACEHOLDER_VISIT_BIT | u64::from(ph_route);
                let mut row = Entry::new(
                    placeholder_visit,
                    0,
                    0,
                    active.active_start as u32,
                    Presentation::Push as u32,
                    ph_route,
                    0,
                    u32::from(ph_col),
                );
                row.presented_stack = projected[active.active_start].presented_stack;
                #[cfg(exact_native)]
                if selected.is_some() {
                    row.order = 0;
                }
                entries.rows.insert(placeholder_visit, (row, String::new()));
            }
        }
    }
    Some((url, entries))
}

/// The orders of the selected tab's visits, where the tab is a declared one: such a stack
/// holds a visit, and an empty range is none.
pub(super) fn seat<const DATA: bool, const SELECT: u32>(
    session: &Session<DATA, SELECT>,
) -> Range<u32> {
    let Some((routes, value)) = session.route() else {
        return 0..0;
    };
    let router = routes.router(value).expect("validated router");
    let declared = &routes.table.routes;
    if !declared.iter().any(|r| r.tab && r.name == router.tab) {
        return 0..0;
    }
    let mut before = 0;
    for tab in &router.tabs {
        let visits = tab.stack.len() as u32;
        if tab.name == router.tab {
            return before..before + visits;
        }
        before += visits;
    }
    0..0
}

#[cfg(feature = "development")]
std::thread_local! {
    static LAST_ROUTER_REFUSAL: core::cell::RefCell<Option<String>> = const { core::cell::RefCell::new(None) };
}

#[cfg(feature = "development")]
pub(super) fn take_router_refusal() -> Option<String> {
    LAST_ROUTER_REFUSAL.with(|slot| slot.borrow_mut().take())
}

#[cfg(feature = "development")]
fn clear_router_refusal() {
    LAST_ROUTER_REFUSAL.with(|slot| *slot.borrow_mut() = None);
}

#[cfg(feature = "development")]
fn set_router_refusal(plan: &Plan, router: Option<Router>) {
    let reason = router.and_then(|router| {
        let top = exact_route::top(&router)?;
        let url = top.location();
        let err = exact_core_route::canonical_url(plan, Some(&url)).err()?;
        Some(format!(
            "the location table refuses `{url}` (route `{}`): {err}",
            top.name
        ))
    });
    LAST_ROUTER_REFUSAL.with(|slot| *slot.borrow_mut() = reason);
}

/// Check a router link, or drop it at compile time: a run-time drop keeps its tables linked.
pub(super) fn link<const ROUTES: bool>(links: &mut Links) {
    let check = |routes| if ROUTES { Some(checked(routes)) } else { None };
    links.routes = links.routes.take().and_then(check);
}

/// The router link an engine's session runs: the product's, and beside its check the
/// location table's check of the visit a written router selects. A turn that writes a URL
/// the table refuses (a repeated query parameter, a path parameter that encodes a
/// separator, a fragment) is a refused turn, as it is on the current engine, whose router
/// makes the same check in each commit (`engine/interim/src/checked.rs`).
pub fn checked(routes: RouteLinks) -> RouteLinks {
    RouteLinks {
        location: Some(|plan, routes, value| {
            let spelling = routes.spelled(value, |router| spelled(plan, router));
            let ok = spelling.is_some_and(|spelling| spelling.is_some());
            #[cfg(feature = "development")]
            if ok {
                clear_router_refusal();
            } else {
                set_router_refusal(plan, routes.router(value));
            }
            ok
        }),
        ..routes
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Route writes require a URL for the top entry. If the table cannot
    /// spell it here, keep the last URL and entries together so the host
    /// only sees URLs supplied by the table.
    pub(super) fn reproject(&mut self, geom: ViewportGeometry) {
        if !ROUTES {
            return;
        }
        let session = self.session.as_ref().expect("committed session");
        let plan = &self.plan;
        let entries = &mut self.view.entries;
        self.view.covered.clear();
        if let Some((next_url, mut next)) = projection::<DATA, ROUTES, SELECT>(plan, session, geom)
        {
            for &(visit, slot) in &entries.undimmed {
                if session.reader().get(slot).is_some()
                    && next.rows.get(&visit).is_some_and(|(r, _)| {
                        r.modal_group != 0 && r.route == entries.rows[&visit].0.route
                    })
                {
                    next.interaction(visit, slot, true);
                }
            }
            let router = || {
                session
                    .route()
                    .and_then(|(routes, value)| routes.router(value))
            };
            let live = |held: &VisitPlacement| session.reader().get(held.slot).is_some();
            #[cfg(exact_native)]
            if let Some(search) = entries.search.filter(live) {
                if let Some(router) = router() {
                    next.project_search(search, &router);
                }
            }
            if let Some(held) = entries.inspector.filter(live) {
                let pair = router().and_then(|r| inspected_pair(&r, &next, plan));
                if pair == Some((held.source, held.visit)) {
                    next.attach(held);
                }
            }
            #[cfg(all(exact_native, exact_host_appkit))]
            if let (Some(now), Some(before)) = (&mut next.history, entries.history.take()) {
                now.follow(*before);
            }
            (self.url, *entries) = (next_url, next);
        }
    }

    pub(super) fn navigate_link(
        &mut self,
        id: SlotId,
        value: &str,
        link_target: Option<&str>,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let session = self.session.as_ref().expect("mounted target");
        let reader = session.reader();
        let kind = EventKind::Navigate;
        let handler = reader.ancestor(id, |i| session.handler(i, kind).is_some());
        // A Mac window owns its route. Only local navigation goes to the source's router.
        if let Some(verdict) = link_target
            .filter(|_| cfg!(exact_host_appkit) || handler.is_none())
            .and_then(|t| self.open_link_target(value, t))
        {
            verdict
        } else if let Some(id) = handler {
            self.deliver_action(id, kind, Some(Value::str(value)), writes)
        } else {
            self.go(value, writes)
        }
    }

    pub(super) fn go(&mut self, location: &str, writes: &mut Vec<Write>) -> Verdict {
        self.navigate(
            |routes, router| {
                exact_route::go(&routes.table, router, &routes.resolve_redirect(location)).0
            },
            writes,
        )
    }

    /// Replace the active visit with `location`, resolving static redirects and minting a fresh
    /// visit ID when route, path parameter, or declared identity query changes (LLP 1212 D1/D3).
    pub fn replace(&mut self, location: &str) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.navigate(
            |routes, router| {
                let id_qs: Vec<&str> = routes
                    .identity_queries()
                    .iter()
                    .map(String::as_str)
                    .collect();
                exact_route::replace_entity(
                    &routes.table,
                    router,
                    &routes.resolve_redirect(location),
                    &id_qs,
                )
                .0
            },
            &mut writes,
        );
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    /// Atomically discard every tab stack and open `location` with fresh visit IDs
    /// strictly continuing above `router.next` (LLP 1212 D1, LLP 1172.007 step 3).
    pub fn reset(&mut self, location: &str) -> Verdict {
        self.reset_to(location, true)
    }

    fn reset_to(&mut self, location: &str, broadcast: bool) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.navigate(
            |routes, router| {
                exact_route::reset(&routes.table, router, &routes.resolve_redirect(location)).0
            },
            &mut writes,
        );
        if broadcast && verdict == Verdict::Accepted && self.window.record_reset(&self.plan) {
            #[cfg(not(exact_core_no_std))]
            Self::discard_android_urls(self.session.as_mut(), &mut self.window);
            self.broadcast_auth_fence_if_attached();
        }
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    // A keyed lookup can replace a pane without a router write. Clear the
    // old placement before publishing the new mount, even on a delta turn.
    pub(super) fn expire_placements(&mut self) {
        if let Some(session) = &self.session {
            let entries = &mut self.view.entries;
            while let Some(&(visit, slot)) = entries
                .undimmed
                .iter()
                .find(|(_, s)| session.reader().get(*s).is_none())
            {
                entries.interaction(visit, slot, false);
                self.view.covered.clear();
                self.view.status.changed(true);
            }
            #[cfg(exact_native)]
            if entries
                .search
                .is_some_and(|s| session.reader().get(s.slot).is_none())
            {
                self.reproject(self.window.split_geometry());
                self.view.status.changed(true);
            }
        }
        let (Some(held), Some(session)) = (self.view.entries.inspector, &self.session) else {
            return;
        };
        if session.reader().get(held.slot).is_none() {
            self.view.entries.detach(held.visit);
            self.view.covered.clear();
            self.view.status.changed(true);
        }
    }

    /// Use the same projection as the inspector request, including the outlet origin.
    #[cfg(exact_host_appkit)]
    pub fn inspector_column(&self) -> Option<exact_route::ColumnRect> {
        self.view.entries.inspector_column
    }

    /// Accept the native sheet's current interaction policy only for its mounted root.
    pub fn set_sheet_interaction(
        &mut self,
        visit: u64,
        owner: ContentOwnerId,
        live: bool,
    ) -> Verdict {
        self.drain();
        let Some((_, slot)) = self.shown_node(owner.node, owner.generation) else {
            return Verdict::Idle;
        };
        let Some(&(root, _)) = self.view.scene.snapshot().rows::<Entry>().get(&visit) else {
            return Verdict::Idle;
        };
        let entries = &mut self.view.entries;
        if root.node != owner.node
            || root.modal_group == 0
            || !entries.rows.get(&visit).is_some_and(|(r, _)| {
                r.modal_group == root.modal_group
                    && r.route == root.route
                    && r.presenter_live() != live
            })
            || !self
                .plan
                .route_sheet_options
                .iter()
                .any(|o| o.route.0 + 1 == root.route && !self.plan.str(o.undimmed).is_empty())
            || entries.rows.values().any(|(r, _)| {
                r.modal_group == root.modal_group && r.stack_order() < root.stack_order()
            })
        {
            return Verdict::Idle;
        }
        entries.interaction(visit, slot, live);
        self.view.covered.clear();
        self.view.status.changed(true);
        Verdict::Accepted
    }

    /// Project the native search source above the selection it covers on collapse.
    /// The router keeps its original order and URL.
    pub fn set_search_selection(
        &mut self,
        visit: u64,
        field: ContentOwnerId,
        active: bool,
    ) -> Verdict {
        #[cfg(not(exact_native))]
        {
            let _ = (visit, field, active);
            Verdict::Idle
        }
        #[cfg(exact_native)]
        {
            self.drain();
            let Some((_, slot)) = self.shown_node(field.node, field.generation) else {
                return Verdict::Idle;
            };
            let scene = self.view.scene.snapshot();
            let Some((item, _)) = scene.row::<exact_scene::ChromeItem>(field.node) else {
                return Verdict::Idle;
            };
            let rows = scene.rows::<Entry>();
            let Some((source, _)) = rows.values().find(|(e, _)| e.node == item.route) else {
                return Verdict::Idle;
            };
            let Some((detail, _)) = rows.get(&visit) else {
                return Verdict::Idle;
            };
            let report = VisitPlacement {
                source: source.visit,
                visit,
                slot,
            };
            let prior = self.view.entries.search;
            if active == (prior == Some(report)) {
                return Verdict::Idle;
            }
            if active
                && (item.flags & 4 == 0
                    || source.column != 0
                    || detail.column != 1
                    || source.outlet != detail.outlet
                    || source.modal_group != 0
                    || detail.modal_group != 0)
            {
                return Verdict::Idle;
            }
            self.view.entries.search = active.then_some(report);
            if detail.column != 0 {
                return Verdict::Idle;
            }
            self.reproject(self.window.split_geometry());
            self.view.status.changed(true);
            Verdict::Accepted
        }
    }

    /// Only the controller hosting the presented visit can settle its placement.
    pub fn attach_inspector(
        &mut self,
        visit: u64,
        owner: ContentOwnerId,
        attached: bool,
    ) -> Verdict {
        self.drain();
        let Some((session, slot)) = self.shown_node(owner.node, owner.generation) else {
            return Verdict::Idle;
        };
        let Some((detail, top)) = session
            .route()
            .and_then(|(routes, value)| routes.router(value))
            .and_then(|router| inspected_pair(&router, &self.view.entries, &self.plan))
        else {
            return Verdict::Idle;
        };
        if top != visit
            || !self
                .view
                .scene
                .snapshot()
                .rows::<Entry>()
                .get(&visit)
                .is_some_and(|(row, _)| row.node == owner.node)
        {
            return Verdict::Idle;
        }
        let report = VisitPlacement {
            visit,
            source: detail,
            slot,
        };
        let entries = &mut self.view.entries;
        let was_attached = entries.inspector == Some(report);
        if attached == was_attached {
            return Verdict::Idle;
        }
        if attached {
            entries.attach(report);
        } else {
            entries.detach(visit);
        }
        self.view.covered.clear();
        self.view.status.changed(true);
        Verdict::Accepted
    }

    fn live_inspector(&self) -> Option<VisitPlacement> {
        let held = self.view.entries.inspector?;
        self.session.as_ref()?.reader().get(held.slot)?;
        Some(held)
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn inspected_detail(&self, top: u64) -> Option<u64> {
        self.live_inspector()
            .filter(|i| i.visit == top)
            .map(|i| i.source)
    }

    /// Pop the selected stack, leaving a root unchanged.
    pub(super) fn back(&mut self, writes: &mut Vec<Write>) -> Verdict {
        #[cfg(test)]
        if self.tests.seed == Seed::InertBack {
            return Verdict::Accepted;
        }
        let step = self.back_step();
        self.navigate(|routes, router| step(&routes.table, router), writes)
    }

    pub(super) fn back_step(
        &self,
    ) -> impl FnOnce(&exact_route::Table, Router) -> Router + use<DATA, EDITS, ROUTES, SELECT> {
        let inspector = self.live_inspector();
        let tab = self.tab_return().map(|(_, name)| String::from(name));
        move |table, router| {
            if let Some(i) =
                inspector.filter(|i| exact_route::top(&router).is_some_and(|e| e.id == i.visit))
            {
                return exact_route::dismiss_group(table, router, i.source).0;
            }
            if let Some(name) = tab {
                return exact_route::select(table, router, &name).0;
            }
            exact_route::back(table, router).0
        }
    }

    /// Atomically dismiss a modal presentation group rooted at `modal_root_visit`,
    /// removing the modal root and every pushed descendant above it in one turn (LLP 1212 D3).
    pub fn dismiss_modal(&mut self, modal_root_visit: u64) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.dismiss_modal_writes(modal_root_visit, &mut writes);
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    pub(super) fn dismiss_modal_writes(
        &mut self,
        modal_root_visit: u64,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        self.navigate(
            |routes, router| exact_route::dismiss_group(&routes.table, router, modal_root_visit).0,
            writes,
        )
    }

    /// Atomically dismiss the topmost modal group for the current viewport width class,
    /// falling back to `back` when no modal is presented (LLP 1212 D3).
    pub fn dismiss(&mut self) -> Verdict {
        let width = width_class(self.window.viewport);
        let mut writes = Vec::new();
        let verdict = self.navigate(
            |routes, router| {
                exact_route::dismiss(&routes.table, router, routes.presentations(), width).0
            },
            &mut writes,
        );
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    /// Set the router to `router` as one navigation turn: how a test brings a fresh session
    /// to a committed stack without the history that numbered its visits.
    #[cfg(test)]
    pub(super) fn set_router(&mut self, router: Router) -> Verdict {
        let mut writes = Vec::new();
        let verdict = self.set_router_value(router, &mut writes);
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    #[cfg(any(test, feature = "ssr"))]
    pub(super) fn set_router_value(&mut self, router: Router, writes: &mut Vec<Write>) -> Verdict {
        self.navigate(|_, _| router, writes)
    }

    /// Apply the router's next value through the transactional route setter.
    fn navigate(
        &mut self,
        step: impl FnOnce(&exact_core_route::Routes, Router) -> Router,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        // Boot refuses a router a product does not link, so without one there is no route.
        if !ROUTES {
            return Verdict::CommitRefused;
        }
        let sample = self.sample_turn_clock();
        let session = self.session.as_mut().expect("open document");
        let Some((routes, current)) = session.route() else {
            return Verdict::CommitRefused;
        };
        let router = routes.router(current).expect("settled router");
        let value = routes.value(&step(routes, router));
        if &value == current {
            return Verdict::Accepted;
        }
        self.commit_router(value, sample, writes, false)
    }

    fn commit_router(
        &mut self,
        value: Value,
        sample: Option<f64>,
        writes: &mut Vec<Write>,
        _forced: bool,
    ) -> Verdict {
        let session = self.session.as_mut().expect("open document");
        if session.set_route(value, sample).is_err() {
            return Verdict::CommitRefused;
        }
        let slot = self.plan.router.unwrap();
        writes.push(journal::write(
            &self.plan,
            slot,
            session.slot(slot).unwrap(),
        ));
        #[cfg(test)]
        if !_forced && self.tests.seed == Seed::StaleRoute {
            self.view.status.changed(true);
            return Verdict::Accepted;
        }
        self.reproject(self.window.split_geometry());
        self.view.status.changed(true);
        self.sync_window_target();
        Verdict::Accepted
    }

    /// Replace the router with a validated restored snapshot (`LLP 1212.000` D4,
    /// `LLP 1212.001` D2). When `force_hold` is true, forces a `set_route` turn even
    /// if the restored router equals the current one so Phase 2 guard evaluation seats
    /// `@route_hold = true` atomically.
    #[cfg(not(exact_core_no_std))]
    pub(super) fn apply_restored_router(&mut self, router: Router, force_hold: bool) -> Verdict {
        let mut writes = Vec::new();
        let verdict = if force_hold && ROUTES {
            let sample = self.sample_turn_clock();
            let session = self.session.as_mut().expect("open document");
            let Some((routes, _)) = session.route() else {
                return Verdict::CommitRefused;
            };
            let value = routes.value(&router);
            self.commit_router(value, sample, &mut writes, true)
        } else {
            self.navigate(|_, _| router, &mut writes)
        };
        self.record(Cause::Open(self.url.clone()), verdict, writes);
        verdict
    }

    /// Apply a sibling auth-fence reset locally without re-broadcasting (`LLP 1212.000` D4).
    #[cfg(not(exact_core_no_std))]
    pub(super) fn apply_local_fence_reset(&mut self, location: &str) -> Verdict {
        self.reset_to(location, false)
    }

    /// Selected tab's entry-order range for tabbed routers (`None` when untabbed).
    pub fn selected_tab_orders(&self) -> Option<Range<u32>> {
        let session = self.session.as_ref()?;
        let range = seat(session);
        (!range.is_empty()).then_some(range)
    }

    /// Select the Android system Back policy before opening the window.
    pub fn set_back_to_first_tab(&mut self, enabled: bool) {
        self.window.back_to_first_tab = enabled;
    }

    /// Keep each route's header and tablist drawn where they are authored, for a host that
    /// puts no native bar over them. Set it before the first revision: a change that leaves
    /// the bars alone keeps them as published.
    pub fn set_drawn_bars(&mut self, enabled: bool) {
        self.view.sites.drawn_bars = enabled;
    }

    fn tab_return(&self) -> Option<(u64, &str)> {
        if !ROUTES || !self.window.back_to_first_tab || self.window.rooted {
            return None;
        }
        let (routes, value) = self.session.as_ref()?.route()?;
        routes.tab_return(value)
    }

    /// The outgoing visit for a pop or an opted-in tab switch.
    pub fn back_top_visit(&self) -> Option<u64> {
        let (r, v) = ROUTES.then(|| self.session.as_ref()?.route())??;
        r.back_top_visit(v)
            .or_else(|| self.tab_return().map(|(visit, _)| visit))
    }

    /// Visit ids removed if `Event::Back` fires right now, including live inspector
    /// `dismiss_group` truncation (`LLP 1212.003` D3). A `--back-to-first-tab` root switch
    /// has no predecessor on the selected stack and pops no visits.
    #[cfg(not(exact_core_no_std))]
    pub fn back_popped_visits(&self) -> Vec<u64> {
        let Some((r, v)) = ROUTES.then(|| self.session.as_ref()?.route()).flatten() else {
            return Vec::new();
        };
        let dismiss_root = r
            .back_top_visit(v)
            .and_then(|top| self.inspected_detail(top));
        r.back_popped_visits(v, dismiss_root)
    }

    /// Queue an Android-fenced `Event::Back`: checked inside `run()` immediately before dispatch
    /// (after auth-fence sync and due timer work) against pending `showModal` commands and, when
    /// `expected_visit` is `Some`, against the live top visit. Plain `post(Event::Back)` (used by
    /// hosts whose native stack pops before notifying the engine) is unaffected.
    #[cfg(exact_back_fence_active)]
    pub fn post_back_fenced(&mut self, expected_visit: Option<u64>) -> Verdict {
        self.receiver.dispatched = Verdict::Idle;
        let v = ROUTES
            .then(|| self.post(Event::Back))
            .unwrap_or(Verdict::Dropped);
        if v == Verdict::Queued {
            self.push_queue_fence(expected_visit);
        }
        v
    }

    /// Fail-closed fallback when `--cfg exact_back_fence` / `exact_dialogs` is not linked (`P9`, `P13`):
    /// syncs auth fences first, refuses Back when a dialog show is pending or prior inputs / armed
    /// deadlines sit ahead of it, and checks the live top visit when `expected_visit` is given.
    #[cfg(all(not(exact_core_no_std), not(exact_back_fence_active)))]
    pub fn post_back_fenced(&mut self, expected_visit: Option<u64>) -> Verdict {
        if !ROUTES {
            return Verdict::Dropped;
        }
        self.sync_auth_fence();
        #[cfg(exact_native)]
        if self.has_pending_dialog_show() {
            return Verdict::Dropped;
        }
        if !self.queue.is_empty() || self.deadline().is_some() {
            return Verdict::Dropped;
        }
        if let Some(want) = expected_visit {
            if self.back_top_visit() != Some(want) {
                return Verdict::Dropped;
            }
        }
        self.post(Event::Back)
    }

    /// Dispatch verdict of the most recent input processed by `run()`, independent of any
    /// unrelated due-timer refusal returned in the same turn.
    #[cfg(exact_dispatch_receipt)]
    pub fn last_dispatch_verdict(&self) -> Verdict {
        self.receiver.dispatched
    }

    /// Fence the most recently queued input against pending `showModal` commands at dispatch time
    /// (used by Android light-dismiss `RequestClose` so a due timer opening a stacked dialog drops
    /// the dismissal before invoking `cancel`).
    #[cfg(all(exact_native, exact_back_fence_active))]
    pub fn fence_last_queued_for_dialog(&mut self) {
        self.push_queue_fence(None);
    }

    #[cfg(exact_back_fence_active)]
    fn push_queue_fence(&mut self, expected_visit: Option<u64>) {
        if let Some(len) = self.queue.len().checked_sub(1) {
            let seq = self.back_fences.0.wrapping_add(len as u64);
            self.back_fences.1.push((seq, expected_visit));
        }
    }

    #[cfg(exact_back_fence_active)]
    pub(super) fn advance_back_fence_on_pop(&mut self) -> Option<Option<u64>> {
        if !self.back_fences.1.is_empty() {
            let seq = self.back_fences.0;
            self.back_fences.0 = seq.wrapping_add(1);
            while self.back_fences.1.first().is_some_and(|&(k, _)| k < seq) {
                self.back_fences.1.remove(0);
            }
            self.back_fences
                .1
                .first()
                .is_some_and(|&(k, _)| k == seq)
                .then(|| self.back_fences.1.remove(0).1)
        } else {
            None
        }
    }

    #[cfg(exact_core_no_std)]
    pub(crate) fn sync_window_target(&self) {}

    #[cfg(exact_core_no_std)]
    pub(crate) fn broadcast_auth_fence_if_attached(&mut self) {}

    #[cfg(exact_core_no_std)]
    pub(crate) fn sync_auth_fence(&mut self) -> bool {
        false
    }
}

impl WindowState {
    pub(super) fn record_reset(&mut self, plan: &Plan) -> bool {
        let guarded = !plan.route_guards.is_empty();
        #[cfg(all(not(exact_core_no_std), any(exact_data_actor, not(exact_core_product))))]
        if !guarded || self.app.is_none() {
            self.navigation_epoch += 1;
        }
        guarded
    }
}
