//! Multi-window (`ExactApp` / `WindowHost`) and adaptive split (`SplitHost`) Swift hook
//! generation for `Links.swift` (`LLP 1212.003` D2, `P9`).
use super::SwiftSource;
use crate::build::SwiftFiles;
use std::fmt::Write;
use std::path::PathBuf;

/// Extracts `(route_one_based, width, min_pane, max_pane)` entries for `Links.swift`.
pub(super) fn route_split_specs(plan: &exact_plan::Plan) -> Vec<(u32, u32, u32, u32)> {
    plan.route_splits
        .iter()
        .map(|s| (s.route.0 + 1, s.width, s.min_pane, s.max_pane))
        .collect()
}

/// Extracts `(route_one_based, detent_words)` entries for modal routes declaring `detents="..."`
/// (`LLP 1212` D3, P9/P18: build-generated per-route sheet detents table, zero bytes when unused).
pub(super) fn route_detent_specs(plan: &exact_plan::Plan) -> Vec<(u32, Vec<String>)> {
    plan.routes
        .iter()
        .enumerate()
        .filter_map(|(idx, route)| {
            let words: Vec<_> = plan.sheet_stops(route).map(str::to_owned).collect();
            (!words.is_empty()).then_some((idx as u32 + 1, words))
        })
        .collect()
}

use exact_schema::detents::{route_order, Detent};

fn identifier(stop: Detent, route: u32, declared: usize) -> String {
    let unit = match stop {
        Detent::Medium => return ".medium".into(),
        Detent::Large => return ".large".into(),
        Detent::Fit => "fit",
        Detent::Percent(_) => "pct",
        Detent::Points(_) => "pt",
    };
    format!(".init(\"exact.route.{route}.{unit}.{declared}\")")
}

fn swift_detent(stop: Detent, route: u32, declared: usize) -> String {
    let id = identifier(stop, route, declared);
    let height = match stop {
        Detent::Medium | Detent::Large => return format!("{id}()"),
        Detent::Fit => return format!("fittedRouteDetent(self, visit, {id})"),
        Detent::Percent(v) => format!("max(1, ctx.maximumDetentValue * CGFloat({:e}))", v / 100.0),
        Detent::Points(v) => format!("min(max(1, CGFloat({v:e})), ctx.maximumDetentValue)"),
    };
    format!(".custom(identifier: {id}) {{ ctx in {height} }}")
}

/// Emit module-scope `routeInitialDetent` hook when any route's first declared detent
/// is not its shortest ascending UIKit detent (`P9`: omitted when unused).
pub(super) fn emit_initial_detent_hook(
    out: &mut String,
    window_host: bool,
    route_detents: &[(u32, Vec<String>)],
) {
    if !window_host {
        return;
    }
    let cases: Vec<String> = route_detents
        .iter()
        .filter_map(|(route, words)| {
            let stops = route_order(words);
            let &(i, stop) = stops.iter().min_by_key(|(i, _)| *i)?;
            if stops[0].0 == i {
                return None;
            }
            let initial = identifier(stop, *route, i);
            Some(format!("  case {route}: return {initial}"))
        })
        .collect();
    if cases.is_empty() {
        return;
    }
    out.push_str(
        "@MainActor func routeInitialDetent(_ view: SessionView, _ route: UInt32) -> UISheetPresentationController.Detent.Identifier? {\n  switch route {\n",
    );
    for line in cases {
        let _ = writeln!(out, "{line}");
    }
    out.push_str("  default: return nil\n  }\n}\n");
}

pub(super) fn emit_sheet_options(out: &mut String, hooks: &super::SwiftHooks) {
    if hooks.selected_stop && !hooks.live_routes() {
        out.push_str(r#"@MainActor func requestedSheetStop(_ view: SessionView, _ root: ExactSceneEntry) -> UISheetPresentationController.Detent.Identifier? {
  guard let row: ExactSceneChrome = view.snapshot?.row(root.node, .chrome), row.selected_detent > 0 else { return nil }
  let ids: [UISheetPresentationController.Detent.Identifier]
  switch root.route {
"#);
        for (route, words) in &hooks.route_detents {
            let Some(ids) = words
                .iter()
                .enumerate()
                .map(|(i, w)| Some(identifier(Detent::parse(w)?, *route, i)))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let ids = ids.join(", ");
            let _ = writeln!(out, "  case {route}: ids = [{ids}]");
        }
        out.push_str(
            r#"  default: return nil
  }
  let index = Int(row.selected_detent) - 1
  return ids.indices.contains(index) ? ids[index] : nil
}
"#,
        );
    }
    if hooks.selected_stop || hooks.route_grabber {
        out.push_str(r#"@MainActor func pendingSheetStops(_ view: SessionView, _ revision: Revision) -> (() -> Void)? {
  guard !revision.chrome.isEmpty, !view.modals.navigation.isEmpty else { return nil }
  let changes = revision.chrome.compactMap { row -> (node: UInt32, stop: Bool, grabber: Bool)? in
    guard let old: ExactSceneChrome = view.snapshot?.row(row.node, .chrome) else { return nil }
    let stop = row.selected_detent != 0 &&
      (old.selected_detent != row.selected_detent || old.detent_request != row.detent_request)
    let grabber = old.sheet_grabber != row.sheet_grabber
    return stop || grabber ? (row.node, stop, grabber) : nil
  }
  guard !changes.isEmpty else { return nil }
  return {
    for item in view.modalEntryGroups() {
      guard let root = item.entries.first, let change = changes.first(where: { $0.node == root.node }),
        view.routeDetents[root.route] == nil, let nav = view.modals.navigation[item.group],
        !nav.isBeingDismissed, let sheet = nav.sheetPresentationController else { continue }
"#);
        swift_sources! { out;
            hooks.route_grabber => ["      if change.grabber { applyRouteGrabber(view, root, sheet, initial: false) }\n"];
            hooks.selected_stop => [r#"      if change.stop, let id = requestedSheetStop(view, root), id != sheet.selectedDetentIdentifier {
        sheet.animateChanges { sheet.selectedDetentIdentifier = id }
        view.scheduleModalBoundsSync()
      }
"#];
        }
        out.push_str("    }\n  }\n}\n");
    }
    if !hooks.window_host || (hooks.sheet_options.is_empty() && !hooks.route_grabber) {
        return;
    }
    if hooks.route_grabber {
        out.push_str(r#"@MainActor private func applyRouteGrabber(
  _ view: SessionView, _ root: ExactSceneEntry, _ sheet: UISheetPresentationController, initial: Bool
) {
  guard let row: ExactSceneChrome = view.snapshot?.row(root.node, .chrome),
    !initial || row.sheet_grabber != 0 else { return }
  let visible = row.sheet_grabber == 1 || (row.sheet_grabber == 0 && sheet.detents.count > 1)
  if sheet.prefersGrabberVisible != visible { sheet.prefersGrabberVisible = visible }
}
"#);
    }
    out.push_str("@MainActor func routeSheetOptions(_ view: SessionView, _ root: ExactSceneEntry, _ sheet: UISheetPresentationController) {\n");
    out.when(
        hooks.route_grabber,
        "  applyRouteGrabber(view, root, sheet, initial: true)\n",
    );
    if hooks.live_routes() {
        out.push_str("  loadedRoutes(view)?.apply(root.route, to: sheet)\n}\n");
    } else if hooks.sheet_options.is_empty() {
        out.push_str("}\n");
        return;
    } else {
        out.push_str("  switch root.route {\n");
        for (row, limit) in &hooks.sheet_options {
            let route = row.route.0 + 1;
            let _ = writeln!(out, "  case {route}:");
            out.when(
                row.edge_attached,
                "    sheet.prefersEdgeAttachedInCompactHeight = true\n",
            );
            for (property, preference) in [
                (
                    "prefersScrollingExpandsWhenScrolledToEdge",
                    row.scroll_expands(),
                ),
                (
                    "widthFollowsPreferredContentSizeWhenEdgeAttached",
                    row.width_follows(),
                ),
            ] {
                if let Some(value) = preference {
                    let _ = writeln!(out, "    sheet.{property} = {value}");
                }
            }
            if let Some(id) = limit {
                let _ = writeln!(out, "    sheet.largestUndimmedDetentIdentifier = {id}");
            }
        }
        out.push_str("  default: break\n  }\n}\n");
    }
    if hooks.live_routes() || hooks.sheet_options.iter().any(|(_, id)| id.is_some()) {
        out.push_str(r#"@MainActor func reportSheetInteraction(_ view: SessionView, _ root: ExactSceneEntry, _ sheet: UISheetPresentationController) -> Int32 {
  guard let limit = sheet.largestUndimmedDetentIdentifier,
    let generation = view.snapshot?.node(root.node)?.generation, let session = view.session
  else { return 0 }
  let stops = sheet.detents.map(\.identifier)
  let selected = sheet.selectedDetentIdentifier ?? stops.first
  let live = stops.firstIndex(of: limit).flatMap { last in
    selected.flatMap { stops.firstIndex(of: $0) }.map { $0 <= last }
  } ?? false
  if root.presenterLive == live { return 0 }
  return exact_session_set_sheet_interaction(session, root.visit, ExactContentOwnerId(node: root.node, generation: generation), live)
}
"#);
    }
}

pub(super) fn sheet_options(
    plan: &exact_plan::Plan,
) -> Vec<(exact_plan::RouteSheetOptionsRow, Option<String>)> {
    plan.route_sheet_options
        .iter()
        .map(|o| {
            let route = o.route.0 + 1;
            let stop = plan.str(o.undimmed);
            let id = plan
                .sheet_stop(&plan.routes[o.route.0 as usize], stop)
                .and_then(|i| Some(identifier(Detent::parse(stop)?, route, i)));
            (o.clone(), id)
        })
        .collect()
}

#[cfg(test)]
#[path = "window_hooks_tests.rs"]
mod tests;

const BORDER_PATTERNS: &str = "apple/border/BorderPatterns.swift";

impl super::SwiftHooks {
    pub(crate) fn attach_window_sources(&self, sources: &mut Vec<PathBuf>) {
        let root = crate::root();
        if self.window_host {
            sources.push(root.join("apple/swift/Navigation.swift"));
            sources.push(root.join("apple/swift/ModalPresent.swift"));
            sources.push(root.join("apple/swift/WindowHost.swift"));
            sources.swift(self.route_split, "swift/SplitHost");
        }
        sources.swift(
            self.window_split_acceptance,
            "tests/swift/WindowSplitChecks",
        );
        if self.resident
            || self.navigation_acceptance
            || self.tabs_acceptance
            || self.notes_acceptance
        {
            sources.push(root.join("apple/development/Visibility.swift"));
        }
        if self.resident {
            sources.push(root.join("apple/development/Input.swift"));
            sources.push(root.join("apple/development/Listener.swift"));
        }
        sources.swift(self.tabs_acceptance, "development/Input");
        if self.notes_acceptance {
            let patterns = root.join(BORDER_PATTERNS);
            if !sources.contains(&patterns) {
                sources.push(patterns);
            }
            sources.push(root.join("apple/development/Input.swift"));
            sources.extend(
                [
                    "Notes",
                    "Comparison",
                    "Fixtures",
                    "Drawing",
                    "SceneChecks",
                    "Buttons",
                    "Fields",
                    "Timing",
                    "Back",
                    "WireNotes",
                ]
                .map(|name| root.join(format!("apple/tests/swift/{name}.swift"))),
            );
        }
    }
}

/// Emit `SessionView` extension methods for `WindowHost`, `SplitHost`, and `ExactApp` session
/// creation (compiling to `@inline(__always)` zero-cost stubs when unselected, `P9`).
pub(super) fn emit_session_hooks(out: &mut String, hooks: &super::SwiftHooks) {
    if hooks.window_host {
        let cases: Vec<String> = hooks
            .route_detents
            .iter()
            .filter_map(|(route, words)| {
                let exprs: Vec<_> = route_order(words)
                    .into_iter()
                    .map(|(i, s)| swift_detent(s, *route, i))
                    .collect();
                if exprs.is_empty() {
                    return None;
                }
                Some(format!("    case {route}: return [{}]", exprs.join(", ")))
            })
            .collect();
        if hooks.live_routes() {
            out.push_str("  func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController.Detent]? { loadedRoutes(self)?.detents(self, route, visit) }\n");
        } else if cases.is_empty() {
            out.push_str("  @inline(__always) func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController.Detent]? { nil }\n");
        } else {
            out.push_str("  func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController.Detent]? {\n    switch route {\n");
            for line in cases {
                let _ = writeln!(out, "{line}");
            }
            out.push_str("    default: return nil\n    }\n  }\n");
        }
        out.push_str("  private func ensureWindowHost() -> WindowHost { if let h = windowHost as? WindowHost { return h }; let h = WindowHost(); windowHost = h; return h }\n");
    } else {
        out.push_str("  @inline(__always) func declaredRouteDetents(_ route: UInt32, visit: UInt64) -> [UISheetPresentationController.Detent]? { nil }\n");
    }
    methods! { out;
        hooks.window_host, "publishWindowActivity()" => "ensureWindowHost().publishActivity(self)";
        hooks.window_host, "drainWindowIntents()" => "ensureWindowHost().drainIntents(self)";
        hooks.window_host, "syncWindowAuthFence()" => "ensureWindowHost().syncAuthFence(self)";
        hooks.window_host, "exportWindowRestorationActivity() -> NSUserActivity?" =>
            "ensureWindowHost().exportRestorationActivity(self)", "nil";
        hooks.window_host, "restoreWindowActivity(_ activity: NSUserActivity) -> Bool" =>
            "ensureWindowHost().restoreActivity(self, activity)", "false";
        hooks.window_host, "isWindowAtURL(_ url: String) -> Bool" => "ensureWindowHost().committedWebpageURL == url", "false";
    }
    let split = hooks.window_host && hooks.route_split;
    if split {
        let mut entries = String::new();
        for (route, w, min_p, max_p) in &hooks.route_splits {
            if !entries.is_empty() {
                entries.push_str(", ");
            }
            let _ = write!(entries, "{route}: (width: {w}, min: {min_p}, max: {max_p})");
        }
        let table = if entries.is_empty() {
            "[:]".to_string()
        } else {
            format!("[{entries}]")
        };
        let _ = writeln!(
            out,
            "  func routeSplitWidths() -> [UInt32: (width: CGFloat, min: CGFloat, max: CGFloat)] {{ {table} }}"
        );
        out.push_str("  private func ensureSplitHost() -> SplitHost { if let h = splitHost as? SplitHost { return h }; let h = SplitHost(); splitHost = h; return h }\n");
    } else {
        out.push_str("  @inline(__always) func routeSplitWidths() -> [UInt32: (width: CGFloat, min: CGFloat, max: CGFloat)] { [:] }\n");
    }
    methods! { out;
        split, "syncSplitColumns(_ outlet: UInt32, _ entries: [ExactSceneEntry], animatePush: Bool, _ build: (ExactSceneEntry) -> UIViewController, _ makeNav: (UInt32) -> UINavigationController) -> Bool" =>
            "ensureSplitHost().syncColumns(self, outlet: outlet, entries: entries, animatePush: animatePush, buildController: build, makeNavController: makeNav)", "false";
        split, "splitColumnCount(_ outlet: UInt32) -> Int" =>
            "(splitHost as? SplitHost)?.columnCount(outlet: outlet) ?? 0", "0";
        split, "layoutSplitColumns(_ outlet: UInt32)" =>
            "(splitHost as? SplitHost)?.layoutColumns(self, outlet: outlet)";
        split, "splitColumnNavs() -> [UINavigationController]" =>
            "(splitHost as? SplitHost)?.allSecondaryNavs() ?? []", "[]";
        split, "splitColumnOwner(_ nav: UINavigationController) -> (outlet: UInt32, column: UInt32)?" =>
            "(splitHost as? SplitHost)?.owner(of: nav)", "nil";
        split, "splitColumnNav(_ outlet: UInt32, _ column: UInt32) -> UINavigationController?" =>
            "(splitHost as? SplitHost)?.nav(outlet: outlet, column: column)", "nil";
        split, "teardownSplitColumns(_ outlet: UInt32)" =>
            "(splitHost as? SplitHost)?.teardownSecondaryColumns(outlet: outlet)";
        split, "disposeSplitHost()" => "(splitHost as? SplitHost)?.dispose(); splitHost = nil";
    }
    if hooks.window_host && hooks.in_app_abi {
        let (create_in_app, measure) = if hooks.in_app_styled {
            ("exact_session_create_styled_in_app", "measureStyledText")
        } else {
            ("exact_session_create_in_app", "measureText")
        };
        let (links, keep) = super::session_links(hooks.resident);
        let _ = writeln!(
            out,
            "  func createSessionInApp(_ app: UnsafeMutableRawPointer, _ id: UInt64, _ primary: Bool, _ rooted: Bool, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool) -> UnsafeMutableRawPointer? {{\n    let box = Unmanaged.passRetained(WeakSessionBox(self)).toOpaque()\n    let made = {create_in_app}(app, id, primary, rooted, w, h, font, {measure}, {links}, nil, 0, box, exactWakeSessionBox, exactDropSessionBox)\n    {keep}return made\n  }}"
        );
    } else {
        out.push_str("  @inline(__always) func createSessionInApp(_ app: UnsafeMutableRawPointer, _ id: UInt64, _ primary: Bool, _ rooted: Bool, _ w: Float, _ h: Float, _ font: Float, _ openAtCreation: Bool) -> UnsafeMutableRawPointer? { nil }\n");
    }
}

/// Emit top-level `ExactApp` lifecycle and RAII `WeakSessionBox` callbacks when linked.
pub(super) fn emit_app_hooks(out: &mut String, delivery: bool, carrier: bool) {
    out.push_str(
        "final class WeakSessionBox {\n  weak var view: SessionView?\n  init(_ view: SessionView) { self.view = view }\n}\n",
    );
    out.push_str(
        "func exactWakeSessionBox(_ ctx: UnsafeMutableRawPointer?) {\n  guard let ctx else { return }\n  let box = Unmanaged<WeakSessionBox>.fromOpaque(ctx).takeUnretainedValue()\n  DispatchQueue.main.async { box.view?.syncWindowAuthFence() }\n}\n",
    );
    out.push_str(
        "func exactDropSessionBox(_ ctx: UnsafeMutableRawPointer?) {\n  guard let ctx else { return }\n  Unmanaged<WeakSessionBox>.fromOpaque(ctx).release()\n}\n",
    );
    let (selected, close) = if delivery {
        out.push_str(include_str!("../../../delivery/swift/WindowDelivery.swift"));
        out.push_str(if carrier {
            include_str!("../../../delivery/swift/WindowCarrierRelease.swift")
        } else {
            r#"
private struct WindowRelease {
  let plan: Data
  init?(_ delegate: AppDelegate) {
    guard let data = DeliveryHost.loadPlan(attachedTo: delegate) else { return nil }
    plan = data
  }
}
"#
        });
        (
            "WindowDelivery.selected(for: delegate).plan ?? ",
            "  DeliveryHost.detach(from: delegate)\n",
        )
    } else {
        ("", "")
    };
    let _ = writeln!(
        out,
        r#"@MainActor
func ensureSharedExactApp(_ delegate: AppDelegate, _ slot: inout UnsafeMutableRawPointer?) -> UnsafeMutableRawPointer? {{
  if let existing = slot {{ return existing }}
  guard let data = try? {selected}loadBundledPlan() else {{ return nil }}
  let created = data.withUnsafeBytes {{ exact_app_create($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }}
  slot = created
  return created
}}
func destroySharedExactApp(_ delegate: AppDelegate, _ slot: inout UnsafeMutableRawPointer?) {{
  if let existing = slot {{ exact_app_destroy(existing) }}
{close}  slot = nil
}}"#
    );
}

#[derive(Clone, Copy, Default)]
pub(crate) struct OwnerPolicy {
    pub arrangement: bool,
    pub route_bar: bool,
    pub enabled: bool,
    pub keep_height: bool,
    pub owner_keyboard: bool,
    pub keyboard_guide: bool,
    pub keyboard_tracking: bool,
    pub chain: bool,
    pub reloadable: bool,
    pub vertical_bar: bool,
    pub sidebar: bool,
    pub bar_width: bool,
    pub view_geometry: bool,
    pub regions: bool,
    pub document_regions: bool,
    pub inspector: bool,
    pub search_detail: bool,
    pub inset_padding: bool,
    pub dynamic_inset_padding: bool,
    pub scroll_credit: bool,
    pub reorder_credit: bool,
    pub element_scroll: bool,
    pub scroll_policy: bool,
    pub scroll_content_inset: bool,
    pub view_margins: bool,
    pub controller_margins: bool,
    pub scroll_geometry: bool,
    pub scroll_indicators: bool,
    pub scroll_drag_start: bool,
    pub scroll_changes: bool,
    pub scroll_completion: bool,
    pub routed: bool,
}

impl OwnerPolicy {
    pub(crate) fn select_geometry(
        &mut self,
        plan: &exact_plan::Plan,
        resident: bool,
        dynamic_core: bool,
        canvas: bool,
    ) -> bool {
        let reloadable = resident || dynamic_core;
        self.document_regions |= reloadable;
        // The starter plan has no readers. A later plan can measure a view or scroll port.
        self.scroll_geometry |= reloadable && !canvas;
        self.view_geometry |= reloadable && !canvas;
        self.reloadable = reloadable && !canvas;
        self.enabled || resident || self.view_geometry || crate::selection::fold_env(plan)
    }

    pub(crate) fn reports_owners(self) -> bool {
        self.enabled || self.reloadable
    }

    pub(crate) fn samples_bands(self) -> bool {
        self.reloadable || self.chain || self.owner_band()
    }

    fn owner_band(self) -> bool {
        self.bar_width || self.vertical_bar || self.sidebar || self.keyboard_guide
    }
}

fn fitted_routes(specs: &[(u32, Vec<String>)]) -> impl Iterator<Item = u32> + '_ {
    specs
        .iter()
        .filter(|(_, stops)| stops.iter().any(|stop| stop == "fit-content"))
        .map(|(route, _)| *route)
}

pub(crate) fn owner_policy(plan: &exact_plan::Plan) -> OwnerPolicy {
    use exact_schema::{safe_area, PropId};
    let has = |prop| crate::selection::native_property(plan, &[prop]);
    let listens = |event| crate::selection::listens(plan, event);
    let widget = crate::selection::property_values(plan, PropId::InteractiveWidget)
        .next()
        .and_then(|code| crate::selection::literal_string(plan, code));
    let insets = crate::selection::inset_readers::inset_readers(plan);
    let routed = insets.routed;
    let regions = insets.regions;
    // A clear bar needs the controller's top edge even without a CSS inset read.
    let clear_scroll = routed
        && plan.nodes.iter().any(|node| {
            let mut clear = false;
            let mut scroll = false;
            for b in crate::selection::node_props(plan, &node) {
                if b.id == PropId::NavigationBar as u16 {
                    clear = crate::selection::literal_string(plan, b.expr)
                        .is_none_or(|s| s == "transparent");
                }
                scroll |= b.id == PropId::NavigationScroll as u16;
            }
            clear && scroll
        });
    let scroll_content_inset = has(PropId::ScrollContentInset);
    let scroll_credit = clear_scroll || insets.safe_padding || scroll_content_inset;
    let reorder_credit = scroll_credit && has(PropId::ReorderFor);
    let hatch = |name: &str| {
        routed
            && crate::selection::property_values(plan, PropId::Hatch)
                .any(|code| crate::selection::literal_string(plan, code) == Some(name))
    };
    let arrangement = hatch("arranged-panes");
    let route_bar = hatch("navigation-bar");
    let inspector = !plan.route_inspectors.is_empty();
    let keyboard_reader = exact_core_plan::geometry_keyboard(plan);
    let owner_keyboard = inspector
        || routed
            && (crate::selection::header_search(plan)
                || plan.bindings.iter().any(|b| {
                    b.kind == exact_plan::BindingKind::Style
                        && b.id == exact_schema::StyleId::SafeArea as u16
                }));
    let chain = crate::selection::native_chain(plan);
    let bar_width = exact_core_plan::geometry_bar(plan)
        || crate::selection::style_reads(plan, |_, _, s| {
            exact_kernel_style::style::env::reads_bar_inset(s)
        });
    let (vertical_bar, sidebar) = exact_core_plan::geometry_chrome(plan);
    let scroll_policy = crate::selection::native_property(plan, &safe_area::SCROLL_PROPERTIES);
    OwnerPolicy {
        chain,
        reloadable: false,
        bar_width,
        vertical_bar,
        sidebar,
        view_geometry: exact_core_plan::geometry_view(plan)
            || crate::selection::view_region_styles(plan),
        arrangement,
        route_bar,
        scroll_policy,
        scroll_content_inset,
        controller_margins: has(PropId::RespectsSystemMinimumLayoutMargins),
        view_margins: crate::selection::native_property(plan, &safe_area::MARGIN_PROPERTIES),
        enabled: chain
            || bar_width
            || vertical_bar
            || sidebar
            || scroll_policy
            || arrangement
            || widget.is_some()
            || insets.controller
            || owner_keyboard
            || keyboard_reader
            || clear_scroll
            // Fitted sheets need the controller's safe area before their content resizes.
            || fitted_routes(&route_detent_specs(plan)).next().is_some(),
        regions,
        document_regions: regions
            || crate::selection::style_reads(plan, |_, _, s| {
                crate::selection::reads_layout_region(s)
            }),
        routed,
        owner_keyboard: owner_keyboard || keyboard_reader,
        keyboard_guide: exact_core_plan::geometry_keyboard_guide(plan),
        keyboard_tracking: exact_core_plan::geometry_keyboard_tracking(plan),
        inspector,
        search_detail: owner_keyboard && has(PropId::SearchResultsPlacement),
        scroll_geometry: crate::selection::geometry_scroll(plan),
        scroll_indicators: crate::selection::scroll_indicators(plan),
        scroll_drag_start: crate::selection::scroll_drag_start(plan),
        scroll_changes: listens(exact_plan::EventKind::Scroll),
        scroll_completion: listens(exact_plan::EventKind::Scrollend),
        inset_padding: insets.padding,
        dynamic_inset_padding: insets.dynamic_padding,
        scroll_credit,
        reorder_credit,
        element_scroll: exact_core_link::plan_uses_element_scroll(plan),
        keep_height: owner_keyboard
            || (routed && keyboard_reader)
            || matches!(widget, Some("overlays-content" | "resizes-visual")),
    }
}

pub(super) fn emit_owner_hooks(out: &mut String, hooks: &super::SwiftHooks) {
    // Only the native scene catalogue declares the margin tables these writers read.
    let reloaded_margins = hooks.native_hints && (hooks.resident || hooks.development);
    let policy = hooks.owner;
    swift_sources! { out;
        hooks.window_host && (policy.controller_margins || reloaded_margins) => [include_str!("../../../swift/ControllerMargins.swift")];
        policy.view_margins || reloaded_margins => [include_str!("../../../swift/ViewMargins.swift")];
        policy.view_geometry && !hooks.canvas => [include_str!("../../../swift/ViewGeometry.swift")];
        policy.keyboard_tracking => [include_str!("../../../swift/KeyboardEdges.swift")];
    }
    if policy.keyboard_guide {
        out.push_str(
            r#"@MainActor func followsKeyboardGuide(_ screen: ScreenController) -> Bool { true }
@MainActor func readKeyboardGuide(_ view: UIView, _ band: inout ExactNativeBand) {
  guard let (kind, frame) = KeyboardHost.keyboardGuide(in: view) else { return }
  band.available = 1
  band.keyboard_kind = kind
  band.keyboard_frame = ExactSegmentRect(
    x: Float(frame.minX), y: Float(frame.minY),
    width: Float(frame.width), height: Float(frame.height))
"#,
        );
        out.when(
            policy.keyboard_tracking,
            "  KeyboardEdges.read(view, into: &band)\n",
        );
        out.push_str(
            r#"}
@MainActor func keyboardGuideMoved(_ screen: ScreenController) {
  for view in screen.sessions {
    view.scheduleViewportUpdate()
"#,
        );
        out.when(hooks.window_host, "    refreshMountedOwners(view)\n");
        out.push_str("  }\n}\n");
    }
    if policy.samples_bands() {
        if policy.reloadable {
            out.push_str(r#"@MainActor func readsNativeHierarchy(_ view: SessionView, routed: Bool = false) -> Bool {
  guard let session = view.session else { return false }
  return exact_session_reads_native_hierarchy(session, routed)
}
"#);
        } else {
            writeln!(
                out,
                "@MainActor func readsNativeHierarchy(_ view: SessionView) -> Bool {{ {} }}",
                policy.chain
            )
            .unwrap();
        }
        writeln!(
            out,
            "let readsOwnerBand = {}\nlet readsVerticalBarEdge = {}",
            policy.owner_band(),
            policy.vertical_bar || policy.bar_width
        )
        .unwrap();
    }
    if !hooks.chrome_badges {
        no_chrome_badges(out);
    }
    swift_sources! { out;
        policy.scroll_indicators || hooks.resident || (hooks.development && hooks.scroll) => [r#"@MainActor func applyScrollIndicators(_ view: UIView, _ node: ExactSceneNode) {
  guard node.flags & SceneFlag.scrolls != 0, let scroll = view as? UIScrollView else { return }
  let visible = node.flags & SceneFlag.scrollbarHidden == 0
  if scroll.showsVerticalScrollIndicator != visible { scroll.showsVerticalScrollIndicator = visible }
  if scroll.showsHorizontalScrollIndicator != visible { scroll.showsHorizontalScrollIndicator = visible }
}
"#]
            else "@inline(__always) func applyScrollIndicators(_ view: UIView, _ node: ExactSceneNode) {}\n";
    }
    let arranged = policy.arrangement && hooks.window_host && hooks.scroll;
    let route_bar = policy.route_bar && hooks.window_host;
    let detail = hooks.header_search && policy.search_detail;
    swift_sources! { out;
        hooks.hrefs && (hooks.drag_links || hooks.spring_links) => [include_str!("../../../swift/LinkHit.swift")];
        hooks.hrefs && (hooks.drag_links || hooks.menu_interactions) => [include_str!("../../../swift/LinkPreview.swift")];
        hooks.hrefs && hooks.drag_links => [
            include_str!("../../../swift/LinkOffer.swift"),
            include_str!("../../../swift/DragLinks.swift")
        ] else "@inline(__always) func bindDragLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}\n";
        hooks.hrefs && hooks.local_drops => [
            include_str!("../../../swift/LocalDrop.swift"),
            include_str!("../../../swift/DropLinks.swift")
        ] else "@inline(__always) func bindLinkDestination(_ host: SessionView, _ view: UIView) {}\n";
        hooks.hrefs && hooks.spring_links => [include_str!("../../../swift/SpringLinks.swift")]
            else "@inline(__always) func bindSpringLink(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}\n";
        arranged || detail => [include_str!("../../../swift/ContentPane.swift")];
        arranged || route_bar => [include_str!("../../../swift/ArrangementBar.swift")];
        route_bar => [include_str!("../../../swift/RouteBar.swift")];
        arranged => [include_str!("../../../swift/ArrangementHost.swift")];
    }
    let owner = policy.reports_owners();
    let live_only = policy.reloadable && !policy.enabled;
    if !detail {
        out.push_str(r#"@MainActor @inline(__always) func bindSearchPanes(_ host: SessionView, _ scene: Snapshot, _ geometry: inout [UInt32]) {}
@MainActor @inline(__always) func resultParent(_ host: SessionView, _ id: UInt32) -> UIView? { nil }
@MainActor @inline(__always) func replacedSearchRoot(_ host: SessionView, _ scene: Snapshot) -> Bool { false }
@MainActor @inline(__always) func layoutSearchPanes(_ host: SessionView) {}
@MainActor @inline(__always) func reportSearchOwners(_ host: SessionView) {}
@MainActor @inline(__always) func revealSearchResults(_ host: SessionView, _ bar: UISearchBar) {}
@MainActor @inline(__always) func searchSidebar(_ host: SessionView, _ outlet: UInt32, _ frame: CGRect) -> CGRect { frame }
"#);
    }
    let mounted = hooks.window_host || hooks.alerts;
    let flag = |out: &mut String, selected, name: &str| {
        if selected {
            writeln!(
                out,
                "@MainActor func {name}(_ view: SessionView) -> Bool {{ true }}"
            )
            .unwrap();
        }
    };
    if hooks.live_routes() {
        out.push_str(
            r#"@MainActor func usesLoadedOwners(_ view: SessionView, routed: Bool = false) -> Bool {
  if readsNativeHierarchy(view, routed: routed) { return true }
  guard let routes = loadedRoutes(view) else { return false }
  return !routes.fitted.isEmpty || (routes.insets.controller && (!routed || routes.insets.routed))
}
@MainActor func usesOwnerRegions(_ view: SessionView) -> Bool {
  loadedRoutes(view)?.insets.regions == true
}
"#,
        );
        out.push_str("@MainActor func usesOwnerViewport(_ view: SessionView) -> Bool { usesLoadedOwners(view, routed: true) }\n");
    } else {
        flag(
            out,
            owner && hooks.window_host && policy.routed,
            "usesOwnerViewport",
        );
    }
    flag(
        out,
        hooks.fold_env && policy.document_regions,
        "usesDocumentRegions",
    );
    if !hooks.live_routes() {
        flag(out, policy.regions && mounted, "usesOwnerRegions");
    }
    if owner && hooks.window_host {
        out.push_str("@MainActor func refreshMountedOwners(_ view: SessionView) {\n");
        out.when(
            live_only,
            "  guard usesLoadedOwners(view) else { return }\n",
        );
        out.when(arranged, "  reportArrangedOwners(view)\n");
        out.push_str(
            r#"  reportSearchOwners(view)
  for controller in view.controllers.values {
    if let content = controller.viewIfLoaded as? SceneContent, content.window != nil {
      view.scheduleOwnerReport(content)
    }
  }
}
"#,
        );
    }
    flag(out, policy.owner_keyboard && mounted, "usesOwnerKeyboard");
    if policy.owner_keyboard && hooks.window_host {
        out.push_str(
            r#"@MainActor func refreshOwnerKeyboards(_ view: SessionView) {
  refreshMountedOwners(view)
}
"#,
        );
    }
    flag(out, policy.keep_height, "keepsViewportHeight");
    out.when(hooks.snap, include_str!("../../../swift/SnapAreas.swift"));
    let needs_credit = hooks.live_routes()
        || (hooks.gestures && policy.reorder_credit)
        || ((hooks.snap || hooks.field) && policy.scroll_credit)
        || (policy.element_scroll && (policy.inset_padding || policy.scroll_credit));
    if needs_credit && hooks.scroll && hooks.viewport {
        out.push_str(
            r#"struct ReorderClearance: Equatable { let edges: UIEdgeInsets }
@MainActor func reorderCredit(_ view: SessionView, _ id: UInt32) -> UIEdgeInsets {
  view.scrollInsets.applied[id]?.reorder.edges ?? .zero
}
"#,
        );
    } else {
        swift_sources! { out;
            hooks.scroll && hooks.viewport => ["struct ReorderClearance: Equatable { @inline(__always) init(edges: UIEdgeInsets) {} }\n"];
            hooks.gestures || policy.element_scroll || hooks.snap || (hooks.field && hooks.scroll) => ["@inline(__always) func reorderCredit(_ view: SessionView, _ id: UInt32) -> UIEdgeInsets { .zero }\n"];
        }
    }
    if (policy.inset_padding || hooks.live_routes()) && hooks.scroll && hooks.viewport {
        for (selected, name) in [
            (!owner, "refreshScrollTerms"),
            (
                policy.dynamic_inset_padding && !hooks.live_routes(),
                "refreshUnpublishedPadding",
            ),
        ] {
            if selected {
                writeln!(out, "@MainActor func {name}(_ view: SessionView) {{\n  view.applyScrollInsets(cover: view.viewportCover, barChanges: [])\n}}").unwrap();
            }
        }
        if hooks.live_routes() {
            out.push_str(
                r#"@MainActor func usesScrollPadding(_ view: SessionView) -> Bool {
  loadedRoutes(view)?.insets.padding == true
}
@MainActor func refreshUnpublishedPadding(_ view: SessionView) {
  guard loadedRoutes(view)?.insets.dynamic_padding == true else { return }
  view.applyScrollInsets(cover: view.viewportCover, barChanges: [])
}
"#,
            );
        } else {
            flag(out, true, "usesScrollPadding");
        }
        out.push_str(r#"@MainActor func stripBacking(_ view: UIView, _ frame: CGRect) -> CGRect {
  (view as? ViewportScroll)?.stripFrame(frame) ?? frame
}
@MainActor func stripClipWidth(_ view: UIView, _ width: CGFloat) -> CGFloat {
  guard let strip = view as? ViewportScroll else { return width }
  return width - strip.stripInsets.left - strip.stripInsets.right
}
@MainActor func scrollPaddingHook(_ view: SessionView, _ revision: UInt64, _ node: UInt32) -> ExactScrollClearance? {
  guard let session = view.session else { return nil }
  var insets = ExactScrollClearance()
  return exact_session_scroll_clearance(session, revision, node, &insets) ? insets : nil
}
"#);
    }
    if hooks.scroll
        && hooks.viewport
        && (policy.scroll_policy || hooks.resident || hooks.development)
        && !hooks.canvas
    {
        out.push_str(include_str!("../../../swift/ScrollPolicy.swift"));
        if policy.scroll_content_inset || hooks.resident || hooks.development {
            out.push_str(
                r#"@MainActor func appliedScrollMarginWidth(_ view: SessionView, _ id: UInt32) -> CGFloat {
  guard let margin = view.scrollInsets.applied[id]?.policy?.content else { return 0 }
  return margin.left + margin.right
}
"#,
            );
        }
    }
    if owner && hooks.scroll {
        let active = if live_only && hooks.live_routes() {
            "usesLoadedOwners(view)"
        } else if live_only {
            "readsNativeHierarchy(view)"
        } else {
            "true"
        };
        writeln!(
            out,
            "@MainActor func usesScrollTerms(_ view: SessionView) -> Bool {{ {active} }}"
        )
        .unwrap();
        out.push_str(r#"@MainActor func refreshScrollTerms(_ view: SessionView, within owner: UIView? = nil) {
  if usesScrollTerms(view) {
    view.applyReportedInsets(within: owner)
  } else if owner == nil && usesScrollPadding(view) {
    view.applyScrollInsets(cover: view.viewportCover, barChanges: [])
  }
}
@MainActor func scrollTermsHook(_ view: SessionView, _ revision: UInt64, _ node: UInt32) -> ExactScrollTerms? {
  guard usesScrollTerms(view), let session = view.session else { return nil }
  var terms = ExactScrollTerms()
  return exact_session_scroll_terms(session, revision, node, &terms) ? terms : nil
}
"#);
    }
    if !hooks.window_host || !(hooks.modal_sheets || owner) {
        return;
    }
    out.push_str("@MainActor func sceneContentDidLayoutHook(_ view: SessionView, _ content: UIView) {\n  guard let c = content as? SceneContent else { return }\n");
    out.when(hooks.modal_sheets, "  view.sceneContentDidLayout(c)\n");
    out.when(owner, "  view.scheduleOwnerReport(c)\n");
    out.push_str("}\n");
    out.when(hooks.modal_sheets, "@MainActor func scheduleModalBoundsSyncHook(_ view: SessionView) { view.scheduleModalBoundsSync() }\n");
    let fit: Vec<_> = fitted_routes(&hooks.route_detents).collect();
    if !fit.is_empty() || hooks.live_routes() {
        let fits = |host| {
            if hooks.live_routes() {
                format!("loadedRoutes({host})?.fitted.contains(entry.route) == true")
            } else {
                format!("({fit:?} as [UInt32]).contains(entry.route)")
            }
        };
        if hooks.appearance {
            let fitted = fits("host");
            out.push_str(include_str!("../../../swift/FitSheet.swift"));
            let _ = writeln!(
                out,
                r#"@MainActor func paintFitSheet(_ host: SessionView, _ id: UInt32) {{
  guard !host.modals.navigation.isEmpty, let entry = host.entryByNode[id],
    entry.modal_group != 0, entry.presentation != ScenePresentation.fullscreen.rawValue, {fitted},
    let content = host.controllers[entry.visit]?.viewIfLoaded,
    let frame = host.snapshot?.node(id)?.frame
  else {{ return }}
  applyFitSheetGround(content, frame, host.layers[id] ?? host.views[id]?.layer)
}}"#
            );
        }
        let fitted = fits("view");
        out.push_str(include_str!("../../../swift/RouteFit.swift"));
        let _ = writeln!(
            out,
            r#"@MainActor func refreshFitOwner(_ view: SessionView, _ id: UInt32) {{
  guard let entry = view.entryByNode[id], entry.modal_group != 0,
    {fitted},
    let nav = view.modals.navigation[entry.modal_group], !nav.isBeingDismissed,
    let page = view.controllers[entry.visit], page.navigationController === nav,
    let sheet = nav.sheetPresentationController,
    let fit = objc_getAssociatedObject(sheet, RouteFit.key) as? RouteFit,
    fit.visit == entry.visit, fit.measure(view, page)
  else {{ return }}
  sheet.invalidateDetents()
}}
@MainActor func refreshFitDetents(_ view: SessionView, _ geometry: [UInt32]) {{
  guard !view.modals.navigation.isEmpty else {{ return }}
  for id in geometry {{ refreshFitOwner(view, id) }}
}}"#
        );
    }
    if owner {
        let active = if live_only {
            " && usesLoadedOwners(view)"
        } else {
            ""
        };
        writeln!(out, "@MainActor func acceptsOwner(_ view: SessionView, _ route: UInt32) -> Bool {{ route != 0{active} }}").unwrap();
    }
}

fn no_chrome_badges(out: &mut String) {
    out.push_str(
        "@MainActor @inline(__always) func projectChromeBadge(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) {}\n\
         @MainActor @inline(__always) func refreshChromeBadges(_ host: SessionView, _ touched: Set<UInt32>?, _ ancestors: Set<UInt32>?) {}\n",
    );
}

/// Give isolated fold tests the same hooks as a linked app.
pub fn emit_fold_hooks(appearance: bool) -> String {
    let mut out = String::from("import UIKit\n");
    let hooks = super::SwiftHooks {
        fold_env: true,
        typography: true,
        appearance,
        ..Default::default()
    };
    hooks.emit_fold_hooks_body(&mut out);
    hooks.emit_scroll_links(&mut out);
    out
}

impl super::SwiftHooks {
    pub(crate) fn select_chrome_badges(&mut self, chrome: bool, sources: &mut Vec<PathBuf>) {
        self.chrome_badges = chrome && self.appearance;
        if self.chrome_badges {
            sources.push(crate::root().join("apple/swift/ChromeBadge.swift"));
            sources.swift(
                self.owner.inspector && self.window_host,
                "swift/InspectorPaint",
            );
        }
    }

    pub(crate) fn select_chrome_extras(
        &mut self,
        chrome: bool,
        plan: &exact_plan::Plan,
        reloadable: bool,
        sources: &mut Vec<PathBuf>,
    ) {
        self.select_chrome_badges(chrome, sources);
        self.chrome_readouts = chrome && (reloadable || crate::selection::status_role(plan));
        sources.swift(self.chrome_readouts, "swift/ChromeReadout");
    }

    fn sidebar_lists(&self) -> bool {
        self.grouped_rows
            && self.owner.inspector
            && self.window_host
            && self.route_split
            && self.chrome_badges
    }

    pub(crate) fn select_list_paint(
        &mut self,
        plan: &exact_plan::Plan,
        dynamic: bool,
        sources: &mut Vec<PathBuf>,
    ) {
        self.pinned_headers =
            self.appearance && (dynamic || crate::selection::pinned_headers(plan));
        self.grouped_rows =
            self.appearance && (dynamic || exact_core_plan::presentation::has_grouped_rows(plan));
        sources.swift(self.pinned_headers, "swift/SectionHeaders");
        if self.grouped_rows {
            sources.push(crate::root().join("apple/swift/GroupedLines.swift"));
            self.delete_rows =
                self.snap && (dynamic || exact_core_plan::presentation::has_grouped_delete(plan));
            sources.swift(self.delete_rows, "swift/DeleteDismissal");
            sources.swift(self.sidebar_lists(), "swift/SidebarList");
        }
    }

    pub(super) fn emit_scroll_base(&self, out: &mut String, scroll: &str) {
        if !self.appearance {
            return;
        }
        if self.grouped_rows {
            out.push_str(
                r#"
nonisolated private let groupedInsets: (row: CGFloat, floor: CGFloat?) = MainActor.assumeIsolated {
  let inset = UITableView(frame: .zero, style: .insetGrouped).separatorInset
  let row = max(inset.left, inset.right)
  // Starting in iOS 27 a collection list consumes the space outside its bounds.
  if #available(iOS 27, *) { return (row, UIView().layoutMargins.left) }
  return (row, nil)
}
nonisolated var groupedSeparatorEnd: CGFloat { groupedInsets.row }
@_cdecl("exact_uikit_grouped_insets")
public func exactUIKitGroupedInsets(
  _ row: UnsafeMutablePointer<Float>, _ floor: UnsafeMutablePointer<Float>
) -> Bool {
  row.pointee = Float(groupedInsets.row)
  guard let local = groupedInsets.floor else { return false }
  floor.pointee = Float(local)
  return true
}
"#,
            );
            // Only a scene with image records can name a list symbol.
            out.push_str(if self.images {
                include_str!("../../../image-pipeline/GroupedSymbol.swift")
            } else {
                "@inline(__always) func groupedSymbol(_ snapshot: Snapshot, _ child: ExactSceneNode) -> Bool { false }\n"
            });
            if !self.sidebar_lists() {
                out.push_str("struct SidebarLists {}\n");
            } else if !self.images {
                out.push_str(
                    r#"extension SessionView {
  @inline(__always) func currentImageSource(_ snapshot: Snapshot, _ id: UInt32) -> String { "" }
}
"#,
                );
            }
        } else {
            out.push_str(r#"struct GroupedLines {
  @inline(__always) func apply(_ host: SessionView, _ snapshot: Snapshot, _ touched: Set<UInt32>, _ ancestors: Set<UInt32>) {}
  @inline(__always) func retire(_ id: UInt32, _ departing: Bool) {}
}
"#);
        }
        let mut base = scroll;
        for (name, selected) in [
            ("DeleteScroll", self.delete_rows),
            ("SectionScroll", self.pinned_headers),
        ] {
            if selected {
                let _ = writeln!(out, "typealias {name}Base = {base}");
                base = name;
            }
        }
        let _ = writeln!(out, "typealias SceneScrollBase = {base}");
        out.when(!self.pinned_headers, "@inline(__always) func applySectionHeaders(_ host: SessionView, _ snapshot: Snapshot, _ owners: Set<UInt32>, _ touched: Set<UInt32>) {}\n");
    }

    fn emit_fold_hooks_body(&self, out: &mut String) {
        let (paint_lookup, paint_layers, capture_layers) = if self.appearance {
            ("host.layers[node]", "frames.compactMap { id in !replaced.contains(id) ? view.layers[id].map { (id, $0) } : nil }", "view.layers")
        } else {
            ("nil", "[]", "[:]")
        };
        let height_policy = if self.transform {
            ", heightPolicy: { id in (view.snapshot?.row(id, .transform) as ExactSceneTransform?).map { ($0.transitions & 16) == 0 && ($0.transitions & 8) != 0 } ?? false }"
        } else {
            ""
        };
        let _ = write!(
            out,
            "@MainActor func prepareFoldHost(_ view: SessionView) {{ FoldHost.ensure(on: view) }}\n\
             @MainActor func sendViewportSample(_ view: SessionView, _ session: UnsafeMutableRawPointer, _ size: CGSize, _ font: Float, _ insets: ExactSafeAreaInsets, _ changed: Bool) -> Int32? {{ FoldHost.ensure(on: view).sendSample(session: session, view: view, size: size, font: font, insets: insets, changed: changed) }}\n\
             @MainActor func engineSplitColumnFrames(_ view: SessionView, activeCols: [UInt32], height: CGFloat) -> [CGRect] {{ FoldHost.columnFrames(session: view.session, activeCols: activeCols, height: height) }}\n\
             @MainActor func settleFoldDisplay(_ view: SessionView) {{ FoldHost.attached(to: view)?.settleDisplayed() }}\n\
             @MainActor func closeFoldHost(_ view: SessionView) {{ FoldHost.detach(from: view) }}\n\
             @MainActor func foldInstantFrame(_ view: SessionView, _ id: UInt32, _ object: UIView, _ target: UIView) -> Bool {{ FoldHost.attached(to: view)?.instantFrame(id, object, target) ?? false }}\n\
             @MainActor func foldFrameView(_ view: SessionView, _ id: UInt32, _ object: UIView, _ apply: () -> Void) {{ if let host = FoldHost.attached(to: view) {{ host.recordViewFrame(id, object, apply) }} else {{ apply() }} }}\n\
             @MainActor func cancelFoldAnimations(_ host: SessionView, _ layer: CALayer, verticalOnly: Bool) {{ FoldHost.attached(to: host)?.cancelFoldAnimations(on: layer, verticalOnly: verticalOnly) }}\n\
             @MainActor func cancelFoldViewAnimations(_ host: SessionView, _ view: UIView) {{ FoldHost.attached(to: host)?.cancelFoldAnimations(on: view.layer, verticalOnly: false) }}\n\
             @MainActor func cancelFoldPaintTree(_ host: SessionView, _ layer: CALayer) {{ FoldHost.attached(to: host)?.cancelPaintTree(layer) }}\n\
             @MainActor func captureFoldPaint(_ view: SessionView, enabled: Bool) {{ FoldHost.attached(to: view)?.capturePaint(for: view, enabled: enabled, views: view.views, layers: {capture_layers}) }}\n\
             @MainActor func applyFoldLayout(_ view: SessionView, enabled: Bool, frames: [UInt32], replaced: Set<UInt32>, layout: () -> Void) {{\n\
               guard let host = FoldHost.attached(to: view) else {{ return layout() }}\n\
               host.applyLayout(view, enabled: enabled, replaced: replaced, layout: layout, viewForNode: {{ view.views[$0] }}{height_policy}) {{\n\
                 {paint_layers}\n\
               }}\n\
             }}\n"
        );
        if self.gestures {
            let _ = write!(
                out,
                "@MainActor func syncFoldGestureDrag(_ session: GestureSessionHost, _ recognizer: ExactGestureBridge, height: CGFloat) {{\n\
                   guard let host = session.sessionView, let node = UInt32(exactly: recognizer.nodeId) else {{ return }}\n\
                   let active = height.isFinite && height >= 0 && (recognizer.state == .began || recognizer.state == .changed)\n\
                   FoldHost.attached(to: host)?.syncVerticalDrag(recognizer: recognizer, node: node, view: recognizer.view, active: active, paint: {paint_lookup})\n\
                 }}\n\
                 @MainActor func cancelFoldGestureHeight(_ session: GestureSessionHost, _ view: UIView, _ paint: CALayer?) {{\n\
                   guard let host = session.sessionView, let fold = FoldHost.attached(to: host) else {{ return }}\n\
                   fold.cancelFoldAnimations(on: view.layer, verticalOnly: true)\n\
                   if let paint {{ fold.cancelFoldAnimations(on: paint, verticalOnly: true) }}\n\
                 }}\n\
                 @MainActor func clearFoldGestureDrag(_ session: GestureSessionHost, _ recognizer: AnyObject) {{\n\
                   guard let host = session.sessionView else {{ return }}\n\
                   FoldHost.attached(to: host)?.syncVerticalDrag(recognizer: recognizer, node: 0, view: nil, active: false, paint: nil)\n\
                 }}\n\
                 @MainActor func syncFoldHeightDrag(_ recognizer: ExactHeightDrag, node: UInt32, view: UIView?, active: Bool) {{\n\
                   guard let host = recognizer.session?.sessionView else {{ return }}\n\
                   FoldHost.attached(to: host)?.syncVerticalDrag(recognizer: recognizer, node: node, view: view, active: active, paint: active ? {paint_lookup} : nil)\n\
                 }}\n"
            );
        }
    }

    pub(super) fn emit_viewport_hooks(&self, out: &mut String) {
        if self.fold_env {
            self.emit_fold_hooks_body(out);
        }
        if self.field && self.scroll {
            out.push_str(
                r#"@MainActor func revealEditor(_ owner: SessionView, _ scroll: UIScrollView, _ previous: CGFloat?, _ clearance: CGFloat) {
  KeyboardHost.revealCaret(in: scroll, owner: owner, previous: previous, clearance: clearance)
}
"#,
            );
        }
        if self.field || self.fold_env || self.native_views {
            swift_sources! { out;
                self.keyboard_geometry => [r#"@MainActor func prepareKeyboardHost(_ screen: ScreenController) {
  KeyboardHost.ensure(on: screen) { view in
    guard let session = view.session else { return }
    let result = exact_session_keyboard_settled(session, FoldHost.sampleKeyboardHeight(of: view))
    if result > 0 { view.take() }
    if result < 0 { view.refuse(view.sessionError()) }
  }
}
"#]
                    else "@MainActor @inline(__always) func prepareKeyboardHost(_ screen: ScreenController) { KeyboardHost.ensure(on: screen) }\n";
            }
            out.push_str(
                "@MainActor @inline(__always) func recordKeyboardLayout(_ screen: ScreenController, _ base: CGRect, _ minY: CGFloat?) { KeyboardHost.recordLayout(on: screen, base: base, minY: minY)\n",
            );
            out.when(
                self.owner.keyboard_tracking,
                "  if KeyboardEdges.update(screen.view) { keyboardGuideMoved(screen) }\n",
            );
            out.push_str(
                "}\n\
                 @MainActor @inline(__always) func observedKeyboardOverlap(_ host: UIView) -> CGRect? { KeyboardHost.overlapRect(in: host) }\n\
                 @MainActor @inline(__always) func animatingKeyboardResize(_ view: SessionView) -> Bool { KeyboardHost.animatingResize(view) }\n",
            );
        }
    }
}

pub const SCROLL_EDGE_HOOKS: &str = "\
@MainActor @inline(__always) func scrollEdgeFaceHook(_ view: SessionView, _ id: UInt32) { ScrollEdgeHost.sync(id, on: view) }\n\
@MainActor @inline(__always) func retireScrollEdgeHook(_ view: SessionView, _ id: UInt32, _ child: UIView?, _ departing: Bool) { ScrollEdgeHost.attached(to: view)?.retire(id, child, keepingDisplay: departing) }\n\
@MainActor @inline(__always) func resetRecycledScrollEdge(_ view: SessionView, _ id: UInt32, _ child: UIView) { ScrollEdgeHost.attached(to: view)?.resetRecycled(id, child) }\n\
@MainActor @inline(__always) func closeScrollEdgeHost(_ view: SessionView) { ScrollEdgeHost.detach(from: view) }\n";

pub(crate) fn attach_effect_hosts(
    plan: &exact_plan::Plan,
    canvas: bool,
    resident: bool,
    dynamic_core: bool,
    uses_transform: bool,
    sources: &mut Vec<PathBuf>,
) -> (bool, bool, bool) {
    let reloadable = resident || dynamic_core;
    if !canvas && (reloadable || exact_core_plan::uses_text_selection(plan)) {
        if reloadable || exact_core_plan::uses_selectable_paragraph(plan) {
            let selection = crate::root().join("apple/selection");
            sources.push(selection.join("ParagraphStorage.swift"));
            sources.push(selection.join("SelectableParagraph.swift"));
            sources.push(selection.join(
                if reloadable || exact_core_plan::presentation::uses_paragraph_links(plan) {
                    "ParagraphLinks.swift"
                } else {
                    "NoParagraphLinks.swift"
                },
            ));
        }
        if reloadable || exact_core_plan::uses_selection_group(plan) {
            sources.push(crate::root().join("apple/swift/TextSelection.swift"));
            sources.push(crate::root().join("apple/swift/TextSelectionLayout.swift"));
        }
    }
    if !canvas && (reloadable || exact_core_link::plan_uses_gradient(plan)) {
        sources.push(crate::root().join("apple/gradient/NativeGradient.swift"));
        sources.push(crate::root().join("apple/gradient/UIKitGradient.swift"));
    }
    if reloadable || exact_core_link::plan_uses_border_patterns(plan) {
        sources.push(crate::root().join(BORDER_PATTERNS));
    }
    sources.swift(
        !canvas && (reloadable || exact_core_link::plan_paints_accent(plan)),
        "accent/AccentPaint",
    );
    let box_shadow = !canvas && (reloadable || exact_core_link::plan_uses_box_shadow(plan));
    let transform = !canvas && (reloadable || uses_transform);
    let scroll_edge = !canvas && (reloadable || exact_core_link::plan_uses_scroll_edge(plan));
    sources.swift(box_shadow, "shadow/BoxShadowHost");
    sources.swift(transform, "transform/TransformHost");
    sources.swift(transform, "transform/TransitionTiming");
    sources.swift(scroll_edge, "scroll-edge/ScrollEdgeHost");
    (box_shadow, transform, scroll_edge)
}

pub(crate) fn select_menus(
    out: &mut String,
    sources: &mut Vec<PathBuf>,
    chrome: bool,
    menus: bool,
    contexts: bool,
    images: bool,
) {
    if chrome && menus {
        sources.push(crate::root().join("apple/swift/BarMenu.swift"));
        sources.push(crate::root().join("apple/swift/BarSelection.swift"));
        out.push_str("@MainActor @inline(__always) func settleBarSelection(_ host: SessionView, _ accepted: Bool) { BarPop.settle(host, accepted) }\n");
    } else if chrome {
        out.push_str("@MainActor @inline(__always) func barMenu(_ host: SessionView, _ id: UInt32, _ item: UIBarButtonItem) -> UIMenu? { nil }\n");
    }
    if menus {
        sources.push(crate::root().join("apple/swift/ButtonMenu.swift"));
        out.push_str("@MainActor func menuSymbol(_ host: SessionView, _ scene: Snapshot, _ id: UInt32) -> UIImage? {\n");
        swift_sources! { out;
            contexts && images => ["var ids = [id] + scene.children(id)\nreturn host.buttonSymbol(scene, &ids)?.1\n"]
                else "return nil\n";
        }
        out.push_str("}\n");
    } else {
        out.push_str("@inline(__always) func bindButtonMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}\n");
    }
    if menus && contexts {
        sources.push(crate::root().join("apple/swift/LinkMenu.swift"));
    } else {
        out.push_str("@inline(__always) func bindLinkMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {}\n");
    }
}

#[cfg(test)]
#[path = "geometry_tests.rs"]
mod geometry_tests;
