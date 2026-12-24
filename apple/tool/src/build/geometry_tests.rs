use super::owner_policy;
use crate::selection;

#[test]
fn viewport_edges_use_the_plain_inset_report_on_both_apple_hosts() {
    let compile = |field: &str| {
        let source = r#"
type V = { FIELD: number }
component App:
  resource v = exactViewport() as shape V
  view:
    text v.FIELD.toString()
"#
        .replace("FIELD", field);
        contract::compile(&source).unwrap()
    };
    for edge in [
        "safeAreaTop",
        "safeAreaRight",
        "safeAreaBottom",
        "safeAreaLeft",
    ] {
        let plan = compile(edge);
        assert!(selection::appkit_viewport(&plan), "{edge}");
        assert!(selection::viewport(&plan), "{edge}");
        assert!(!owner_policy(&plan).enabled);
        assert!(!selection::fold_env(&plan));
    }
    let width = compile("width");
    assert!(!selection::viewport(&width));
    assert!(!selection::appkit_viewport(&width));
    assert!(selection::fold_env(&compile("keyboardHeight")));
}

#[test]
fn geometry_resource_selects_controller_and_document_observations() {
    for (field, needs_insets) in [("observations: Observed?", true), ("frame: Rect?", false)] {
        let source = r#"
type Rect = { height: number }
type Insets = { top: number }
type Observed = { safeArea: Insets? }
type Box = { available: bool, FIELD }
component App
  resource box = exactGeometry("card") as shape Box
  view
    column id="card"
      text `${box.available}`
"#
        .replace("FIELD", field);
        let plan = contract::compile(&source).unwrap();
        assert_eq!(selection::viewport(&plan), needs_insets);
        assert_eq!(selection::appkit_viewport(&plan), needs_insets);
        assert_eq!(owner_policy(&plan).enabled, needs_insets);
        assert!(!owner_policy(&plan).insets.padding);
        assert!(!owner_policy(&plan).insets.regions);
        let margins = contract::compile(&source.replace("safeArea:", "layoutMargins:")).unwrap();
        assert_eq!(owner_policy(&margins).insets.regions, needs_insets);
    }
}

#[test]
fn geometry_insets_combine_independent_targets_in_either_order() {
    let source = r#"
type Insets = { top: number }
type Region = { active: bool }
type Corners = { safeAreaCorners: Insets? }
type Edges = { safeArea: Insets? }
type Card = { observations: Corners? }
type Page = { observations: Edges?, regions: Region[]? }
component App
  resource card = exactGeometry("card") as shape FIRST
  resource page = exactGeometry("page") as shape SECOND
  view
    column id="page"
      text "Contents" id="card"
"#;
    for (first, second) in [("Card", "Page"), ("Page", "Card")] {
        let plan =
            contract::compile(&source.replace("FIRST", first).replace("SECOND", second)).unwrap();
        let fixed = owner_policy(&plan);
        let loaded = exact_apple_session::inset_readers::inset_readers(&plan);
        assert!(fixed.enabled && fixed.insets.regions && fixed.insets.reserved);
        assert!(loaded.controller && loaded.regions && loaded.reserved);
        assert!(!fixed.view_geometry && !fixed.insets.padding && !loaded.padding);
    }
}

#[test]
fn geometry_resource_selects_native_chain_only_for_an_explicit_reader() {
    let plan = contract::compile(
        r#"
type Chain = { available: bool }
component Child
  resource chain = exactNativeChain("target") as shape Chain
  view
    text `${chain.available}` id="target"
component App
  view
    Child()
"#,
    )
    .unwrap();
    assert!(owner_policy(&plan).chain);
    assert!(owner_policy(&plan).enabled);
    assert!(!owner_policy(&plan).insets.regions);
    assert_eq!(selection::appkit_window_insets(&plan), (true, true));
    let plain = contract::compile("component App\n  view\n    text \"Plain\"\n").unwrap();
    assert!(!owner_policy(&plain).chain);
    assert_eq!(selection::appkit_window_insets(&plain), (false, false));
}

#[test]
fn geometry_resource_selects_only_the_requested_owner_measurements() {
    for (field, keyboard) in [
        ("keyboard: Keys?", true),
        ("keyboard: Guide?", true),
        ("keyboard: Near?", true),
        ("keyboard: Away?", true),
        ("keyboard: Occupancy?", true),
        ("observations: Observed?", true),
        ("observations: Floating?", true),
        ("observations: Minimum?", false),
    ] {
        let source = r#"
type Keys = { docked: bool? }
type Guide = { guide: Rect? }
type Near = { near: Flags? }
type Away = { away: Flags? }
type Flags = { bottom: bool }
type Occupancy = { occupancy: Rect? }
type Rect = { x: number }
type Insets = { bottom: number }
type Observed = { keyboard: Insets? }
type Floating = { keyboardUndocked: Insets? }
type Minimum = { systemMinimumLayoutMargins: Insets? }
type Box = { available: bool, FIELD }
component App
  resource box = exactGeometry("probe") as shape Box
  view
    main
      text `${box.available}` id="probe"
"#
        .replace("FIELD", field);
        let plan = contract::compile(&source).unwrap();
        let policy = owner_policy(&plan);
        assert!(policy.enabled, "{field}");
        assert_eq!(policy.owner_keyboard, keyboard, "{field}");
        let tracking = matches!(field, "keyboard: Near?" | "keyboard: Away?");
        let followed = tracking
            || matches!(
                field,
                "observations: Floating?" | "keyboard: Guide?" | "keyboard: Keys?"
            );
        assert_eq!(policy.samples_bands(), followed, "{field}");
        let mut out = String::new();
        crate::build::swift_hooks::SwiftHooks {
            owner: policy,
            viewport: true,
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(out.contains("KeyboardHost.keyboardGuide(in:"), followed);
        assert_eq!(out.contains("activeWhenNearEdge:"), tracking, "{field}");
        assert_eq!(out.contains("activeWhenAwayFrom:"), tracking, "{field}");
        assert!(!policy.insets.regions && !policy.chain && !policy.insets.padding);
    }
}

#[test]
fn geometry_resource_selects_scroll_sampling_only_for_adjustment_readers() {
    for (field, selected) in [("scroll: ScrollFact?", true), ("available: bool", false)] {
        let plan = contract::compile(
            &r#"
type Insets = { top: number }
type ScrollFact = { adjustedContentInset: Insets }
type Box = { FIELD }
component App
  resource box = exactGeometry("port") as shape Box
  view
    scroll id="port" height=120
      text "Item"
"#
            .replace("FIELD", field),
        )
        .unwrap();
        let owner = owner_policy(&plan);
        assert_eq!(owner.scroll_geometry, selected);
        assert!(!owner.enabled);
        for development in [false, true] {
            let hooks = crate::build::swift_hooks::SwiftHooks {
                owner,
                scroll: true,
                viewport: true,
                development,
                ..Default::default()
            };
            let mut out = String::new();
            hooks.emit(&mut out);
            for entry in [
                "class GeometryScroll:",
                "exact_session_next_scroll_sample(",
                "exact_session_update_scroll_geometry(",
                "ReportingScrollBase = GeometryScroll",
            ] {
                assert_eq!(
                    out.contains(entry),
                    selected,
                    "{entry} development={development}"
                );
            }
        }
    }
}

#[test]
fn development_scroll_policy_requires_the_viewport_writer() {
    for (scroll, viewport) in [(false, false), (true, false), (false, true), (true, true)] {
        for native_hints in [false, true] {
            let hooks = crate::build::swift_hooks::SwiftHooks {
                development: true,
                native_hints,
                scroll,
                viewport,
                ..Default::default()
            };
            let mut out = String::new();
            hooks.emit(&mut out);
            for reader in [
                "func scrollPolicyHook(",
                "ViewportScrollInsets.Policy",
                "func appliedScrollMarginWidth(",
            ] {
                assert_eq!(
                    out.contains(reader),
                    scroll && viewport,
                    "{reader} with scroll={scroll}, viewport={viewport}, native_hints={native_hints}"
                );
            }
        }
    }
}

#[test]
fn authored_scroll_policy_selects_the_existing_viewport_writer() {
    for (declaration, selected) in [
        ("", false),
        (r#"-exact-scroll-inset-adjustment="scrollable-axes""#, true),
        (r#"-exact-scroll-content-inset="12px 0""#, true),
        (r#"-exact-scroll-indicator-adjustment="none""#, true),
        (r#"-exact-scroll-vertical-indicator-insets="2px""#, true),
        (r#"-exact-scroll-horizontal-indicator-insets="3px""#, true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=120 {declaration}\n      text \"Body\"\n"
        ))
        .unwrap();
        let owner = owner_policy(&plan);
        assert_eq!(owner.scroll_policy, selected);
        assert_eq!(owner.enabled, selected);
        let loaded = exact_apple_session::inset_readers::inset_readers(&plan);
        assert_eq!(loaded.controller, selected, "{declaration}");
        assert!(!loaded.padding && !loaded.regions && !owner.chain);
        assert_eq!(loaded.scroll_credit, owner.scroll_content_inset);
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner,
            scroll: true,
            viewport: true,
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(out.contains("ExactSceneScrollPolicy"), selected);
        assert_eq!(
            out.contains("func appliedScrollMarginWidth("),
            declaration.starts_with("-exact-scroll-content-inset=")
        );
        assert_eq!(out.contains("exact_session_scroll_terms("), selected);
        assert!(!out.contains("class GeometryScroll:"));
    }
}

#[test]
fn chrome_read_selects_only_requested_controller_measurements() {
    for (field, edge, sidebar) in [
        ("verticalBarEdge: string?", true, false),
        ("sidebarAvailable: bool?", false, true),
        (
            "verticalBarEdge: string?, sidebarAvailable: bool?",
            true,
            true,
        ),
        ("overscan: string?", false, false),
    ] {
        let plan = contract::compile(
            &r#"
type Chrome = { FIELD }
type Box = { available: bool, chrome: Chrome? }
component App
  resource box = exactGeometry("probe") as shape Box
  view
    text `${box.available}` id="probe"
"#
            .replace("FIELD", field),
        )
        .unwrap();
        let policy = owner_policy(&plan);
        assert_eq!(policy.enabled, edge || sidebar, "{field}");
        assert_eq!(policy.vertical_bar, edge);
        assert_eq!(policy.sidebar, sidebar);
        assert!(!policy.bar_width);
        assert!(!policy.chain);
        assert!(!policy.owner_keyboard && !policy.insets.regions && !policy.insets.padding);
        assert!(!selection::native_chain(&plan));
        assert_eq!(selection::appkit_window_insets(&plan), (false, false));
    }
}

#[test]
fn a_reloaded_plan_can_start_reading_native_view_guides() {
    for (source, resident, dynamic_core) in [
        (
            include_str!("../../../development/app.contract"),
            true,
            false,
        ),
        (
            include_str!("../../../../apps/hello/app.contract"),
            false,
            true,
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        for (reload, canvas) in [(true, false), (false, false), (true, true)] {
            let mut owner = owner_policy(&plan);
            let fold_env =
                owner.select_geometry(&plan, resident && reload, dynamic_core && reload, canvas);
            let hooks = crate::build::swift_hooks::SwiftHooks {
                owner,
                fold_env,
                canvas,
                resident: resident && reload,
                development: reload,
                scroll: true,
                window_host: true,
                viewport: true,
                ..Default::default()
            };
            let mut out = String::new();
            hooks.emit(&mut out);
            for entry in [
                "exact_session_reads_native_hierarchy",
                "func wantsReserved(_ view: SessionView) -> Bool { loadedRoutes(view)?.insets.reserved == true }",
                "func usesOwnerRegions(_ view: SessionView) -> Bool { loadedRoutes(view)?.insets.regions == true }",
                "func usesScrollPadding(_ view: SessionView) -> Bool { loadedRoutes(view)?.insets.padding == true }",
                "route != 0 && usesLoadedOwners(view)",
                "func usesOwnerViewport(_ view: SessionView) -> Bool { usesLoadedOwners(view, routed: true) }",
                "func usesScrollTerms(_ view: SessionView) -> Bool { usesLoadedOwners(view) }",
                "view.scheduleOwnerReport(c, layout: layout)",
                "exact_session_next_view_geometry(",
                "exact_session_update_view_geometry(",
                "FoldHost.sampleRegions(of: view",
                "exact_session_next_scroll_sample(",
            ] {
                assert_eq!(
                    out.contains(entry),
                    reload && !canvas,
                    "{entry} resident={resident} reload={reload} canvas={canvas}"
                );
            }
            assert_eq!(owner.samples_bands(), reload && !canvas);
            if !canvas {
                assert_eq!(out.contains("func usesDocumentRegions("), reload);
                assert_eq!(out.contains("func sendViewportSample("), reload);
            }
        }
    }
}

#[test]
fn view_observations_select_only_requested_native_measurements() {
    for (field, selected) in [
        ("safeArea", false),
        ("safeAreaCorners", false),
        ("systemMinimumLayoutMargins", false),
        ("layoutMargins", true),
        ("layoutMarginsCorners", true),
        ("readableContent", true),
        ("readableContentCorners", true),
        ("readableContentGuide", true),
    ] {
        let plan = contract::compile(
            &r#"
type Insets = { left: number }
type Facts = { FIELD: Insets? }
type Box = { observations: Facts? }
component App
  resource box = exactGeometry("card") as shape Box
  view
    column id="card"
      text "Contents"
"#
            .replace("FIELD", field),
        )
        .unwrap();
        let regions = field == "safeAreaCorners" || selected && field != "readableContentGuide";
        let loaded = exact_apple_session::inset_readers::inset_readers(&plan);
        assert!(loaded.controller, "{field}");
        assert_eq!(loaded.regions, regions, "{field}");
        assert_eq!(owner_policy(&plan).insets.regions, regions, "{field}");
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner: owner_policy(&plan),
            viewport: true,
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            out.contains("exact_session_update_view_geometry("),
            selected,
            "{field}"
        );
        assert!(!out.contains("class GeometryScroll:"));
    }
}

#[test]
fn authored_view_margins_select_the_writer_only_on_demand() {
    for (decl, enabled) in [
        ("", false),
        ("padding=8", false),
        (r#"-exact-layout-margins="2px 5 0 9.25""#, true),
        (r#"-exact-directional-layout-margins="0 30 0 5""#, true),
        (r#"-exact-preserves-superview-layout-margins="true""#, true),
        (
            r#"-exact-insets-layout-margins-from-safe-area="false""#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    column {decl}\n      text \"Body\"\n"
        ))
        .unwrap();
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(out.contains("ExactSceneViewMargins"), enabled);
        assert!(!out.contains("exact_session_update_view_geometry("));
    }
    for decl in [
        r#"-exact-layout-margins="nan""#,
        r#"-exact-layout-margins="0 1 2 3 4""#,
        r#"-exact-directional-layout-margins="8%""#,
        r#"-exact-directional-layout-margins="8" -exact-layout-margins="9""#,
        r#"-exact-preserves-superview-layout-margins="auto""#,
        r#"-exact-insets-layout-margins-from-safe-area="1""#,
    ] {
        assert!(
            contract::compile(&format!("component App\n  view\n    column {decl}\n")).is_err(),
            "{decl}"
        );
    }
}

#[test]
fn view_region_styles_request_measurements_without_geometry_resources() {
    for (value, enabled) in [
        ("var(--exact-layout-margins-inset-left, 4px)", true),
        ("var(--exact-layout-margins-corners-inset-left, 4px)", true),
        (
            "max(10px, var(--exact-readable-content-inset-left, 1px))",
            true,
        ),
        (
            "var(--exact-readable-content-corners-inset-left, 1px)",
            true,
        ),
        ("env(-exact-layout-margins-inset-left)", false),
        ("var(--exact-safe-area-corners-inset-left, 1px)", false),
        ("8px", false),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    column padding-left=\"{value}\"\n      text \"Body\"\n"
        ))
        .unwrap();
        let hooks = crate::build::swift_hooks::SwiftHooks {
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            out.contains("exact_session_next_view_geometry("),
            enabled,
            "{value}"
        );
        if enabled {
            assert!(selection::appearance(&plan));
        }
        assert!(!out.contains("ExactSceneViewMargins"));
    }
}

#[test]
fn controller_minimum_selects_only_the_controller_writer() {
    for (input, enabled) in [
        ("", false),
        (r#"-exact-layout-margins="2""#, false),
        (r#"-exact-additional-safe-area="20px""#, false),
        (
            r#"navigationKey="route" -exact-additional-safe-area="20px""#,
            true,
        ),
        (
            r#"-exact-respects-system-minimum-layout-margins="false""#,
            true,
        ),
        (
            r#"-exact-respects-system-minimum-layout-margins="true""#,
            true,
        ),
        (
            r#"-exact-respects-system-minimum-layout-margins="unset""#,
            true,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    main navigationKey=\"root\"\n      column {input}\n        text \"Body\"\n"
        ))
        .unwrap();
        let hooks = crate::build::swift_hooks::SwiftHooks {
            window_host: true,
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(
            out.contains("viewRespectsSystemMinimumLayoutMargins"),
            enabled,
            "{input}"
        );
        if enabled {
            assert!(!out.contains("ExactSceneViewMargins"));
            assert!(!out.contains("exact_session_update_view_geometry("));
        }
    }
    assert!(contract::compile("component App\n  view\n    column -exact-respects-system-minimum-layout-margins=\"auto\"\n").is_err());
}

#[test]
fn a_development_build_links_the_margin_writers_only_with_the_native_scene_tables() {
    let plan =
        contract::compile("component App\n  view\n    column\n      text \"Body\"\n").unwrap();
    for native_hints in [false, true] {
        let hooks = crate::build::swift_hooks::SwiftHooks {
            window_host: true,
            development: true,
            native_hints,
            owner: owner_policy(&plan),
            ..Default::default()
        };
        let mut out = String::new();
        hooks.emit(&mut out);
        for row in ["ExactSceneViewMargins", "ExactSceneControllerMargins"] {
            let (header, _) =
                crate::build::scene_headers(false, false, native_hints, false, false, false);
            assert_eq!(header.contains(row), native_hints, "{row} in Scene.h");
            assert_eq!(out.contains(row), native_hints, "{row} in Links.swift");
        }
    }
}

#[test]
fn mounted_owner_refresh_includes_each_native_pane() {
    let plan = contract::compile(include_str!(
        "../../tests/navigation/arranged_keyboard.contract"
    ))
    .unwrap();
    let owner = owner_policy(&plan);
    assert!(owner.arrangement && owner.owner_keyboard);
    for scroll in [false, true] {
        let mut out = String::new();
        crate::build::swift_hooks::SwiftHooks {
            owner,
            scroll,
            viewport: true,
            window_host: true,
            ..Default::default()
        }
        .emit(&mut out);
        let body = |name: &str| out.split_once(name).unwrap().1.split_once("\n}").unwrap().0;
        let keyboard = body("func refreshOwnerKeyboards(");
        assert!(keyboard.contains("refreshMountedOwners(view)"));
        let refresh = body("func refreshMountedOwners(");
        assert!(refresh.contains("reportSearchOwners(view)"));
        assert_eq!(refresh.contains("reportArrangedOwners(view)"), scroll);
    }
}

#[test]
fn inline_editor_uses_only_selected_scroll_credit() {
    for attr in [
        "",
        r#" padding-top="env(safe-area-inset-top)""#,
        r#" -exact-scroll-content-inset="0 0 -12px""#,
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    scroll height=140{attr}\n      input aria-label=\"Notes\"\n"
        ))
        .unwrap();
        for field in [false, true] {
            let mut out = String::new();
            crate::build::swift_hooks::SwiftHooks {
                owner: owner_policy(&plan),
                field,
                scroll: true,
                viewport: true,
                ..Default::default()
            }
            .emit(&mut out);
            assert_eq!(out.contains("func reorderCredit("), field);
            assert_eq!(out.contains("?.reorder.edges"), field && !attr.is_empty());
        }
    }
}

#[test]
fn bar_width_selects_only_the_allocation_and_edge_changes() {
    let plan = contract::compile(
        r#"
type Insets = { left: number, right: number }
type Observed = { bar: Insets? }
type Box = { available: bool, observations: Observed? }
component App
  resource box = exactGeometry("probe") as shape Box
  view
    text `${box.available}` id="probe"
"#,
    )
    .unwrap();
    let policy = owner_policy(&plan);
    assert!(policy.enabled && policy.bar_width && policy.samples_bands());
    assert!(!policy.chain && !policy.sidebar && !policy.keyboard_guide);
    assert!(!policy.insets.regions && !policy.insets.padding);
}

#[test]
fn logical_bar_style_selects_width_without_safe_padding_or_hierarchy() {
    for value in [
        "var(--exact-bar-inset-start, 0px)",
        "max(1px, var(--exact-bar-inset-end))",
    ] {
        let plan = contract::compile(&format!(
            r#"
component App
  view
    column padding-left="{value}"
"#
        ))
        .unwrap();
        let policy = owner_policy(&plan);
        assert!(policy.enabled && policy.bar_width && policy.samples_bands());
        assert!(!policy.chain && !policy.sidebar && !policy.keyboard_guide);
        assert!(!policy.insets.regions && !policy.insets.padding);
    }
}

#[test]
fn inline_lengths_request_only_their_native_measurements() {
    for (space, expected) in [
        ("window-content-safe-area", (true, false)),
        ("screen-safe-area", (false, true)),
        ("safe-area", (false, false)),
    ] {
        let source = r#"
component App
  view
    column padding-left="var(--exact-safe-area-inset-start, 0px)" padding-top="var(--exact-layout-margins-inset-end, 0px)" height="var(--exact-SPACE-inset-end, 2px)"
"#;
        let plan = contract::compile(&source.replace("SPACE", space)).unwrap();
        let policy = owner_policy(&plan);
        assert!(policy.enabled && policy.insets.padding);
        assert!(policy.view_geometry && policy.insets.regions);
        assert!(!policy.chain && !policy.bar_width && !policy.keyboard_guide);
        assert_eq!(selection::appkit_window_insets(&plan), expected);
    }
}

#[test]
fn only_navigation_hierarchy_readers_observe_stack_insets() {
    for (window, chain, live, observes) in [
        (true, true, false, true),
        (true, false, true, true),
        (true, false, false, false),
        (false, true, false, false),
    ] {
        let mut hooks = crate::build::swift_hooks::SwiftHooks::default();
        hooks.window_host = window;
        hooks.owner.enabled = true;
        hooks.owner.chain = chain;
        hooks.owner.reloadable = live;
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(out.contains("class RouteStack:"), observes);
        assert_eq!(
            out.contains("typealias RouteStack = UINavigationController"),
            !observes
        );
    }
}

#[test]
fn route_bar_settings_link_without_arranged_panes() {
    for (route, bar) in [(false, false), (true, false), (false, true), (true, true)] {
        let source = r#"
routes nav
  home "/"
component App
  action goBack
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="goBack"
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` HATCH data-bar-minimization="never" data-safe-area-adjustment="disabled"
          header
            text "Moving Edge" role="heading" aria-level=1
          scroll height=200
            text "Body"
          row BAR
            text "Filters"
"#;
        let plan = contract::compile(
            &source
                .replace(
                    "BAR",
                    if bar {
                        r#"hatch="scroll-edge-bar" data-edge="top""#
                    } else {
                        ""
                    },
                )
                .replace(
                    "HATCH",
                    if route {
                        r#"hatch="navigation-bar""#
                    } else {
                        ""
                    },
                ),
        )
        .unwrap();
        let mut out = String::new();
        crate::build::swift_hooks::SwiftHooks {
            owner: owner_policy(&plan),
            window_host: true,
            scroll: true,
            viewport: true,
            ..Default::default()
        }
        .emit(&mut out);
        assert_eq!(out.contains("func syncRouteBarSettings("), route);
        assert_eq!(out.contains("UIScrollEdgeElementContainerInteraction"), bar);
        assert!(!out.contains("UIArrangementViewController"));
    }
}

#[test]
fn reserved_regions_select_the_allocation_without_the_hierarchy() {
    let source = r#"
type Region = { active: bool }
type Box = { available: bool, regions: Region[]? }
component App
  resource box = exactGeometry("probe") as shape Box
  view
    text `${box.available}` id="probe"
"#;
    for enabled in [true, false] {
        let source = source.replace(
            ", regions: Region[]?",
            if enabled { ", regions: Region[]?" } else { "" },
        );
        let policy = owner_policy(&contract::compile(&source).unwrap());
        assert_eq!(policy.insets.reserved, enabled);
        assert_eq!(policy.samples_bands(), enabled);
        assert_eq!(policy.enabled, enabled);
        assert!(!policy.chain && !policy.keyboard_guide && !policy.insets.regions);
    }
}

#[test]
fn routed_grouped_lists_read_controller_margins_without_custom_insets() {
    for (style, section, expected) in [
        ("plain", "", false),
        ("grouped", "", true),
        ("grouped", "loop", true),
        ("inset-grouped", "", true),
        ("inset-grouped", "margin-top=12", true),
    ] {
        let source = r#"
routes nav:
  home "/"
component App:
  action back:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationScroll="places" position="absolute" inset=0:
          header:
            text "Places" role="heading" aria-level=1
          list id="places" listStyle="STYLE" height=300:
            BODY
"#;
        let body = if section == "loop" {
            "for n in range(2) key=n:\n              section:\n                row height=52".into()
        } else {
            format!("section {section}:\n              row height=52")
        };
        let plan =
            contract::compile(&source.replace("STYLE", style).replace("BODY", &body)).unwrap();
        let fixed = owner_policy(&plan);
        let loaded = exact_apple_session::inset_readers::inset_readers(&plan);
        assert_eq!(fixed.reports_owners(), expected, "{style}");
        assert_eq!(loaded.controller, expected, "{style}");
        assert!(!loaded.scroll_credit && !loaded.padding && !loaded.regions);
    }
    let standalone = contract::compile(
        "component App:\n  view:\n    list listStyle=\"inset-grouped\":\n      section:\n        row height=52\n",
    ).unwrap();
    assert!(!owner_policy(&standalone).reports_owners());
    assert!(!exact_apple_session::inset_readers::inset_readers(&standalone).controller);
}

#[test]
fn split_collapsed_is_checked_before_linking_and_again_at_load() {
    use exact_core_link::{
        dynamic, emit_android, emit_appkit, emit_appkit_development, emit_uikit,
        emit_uikit_development,
    };
    use exact_core_plan::{Admitted, StyleColumn};
    use exact_plan::Plan;

    let source = r#"
routes nav:
  home "/" split width=300:
    item "/item"
component App:
  state name = "home"
  view:
    text `${splitCollapsed(nav, "home")}`
"#;
    let query = r#"splitCollapsed(nav, "home")"#;
    for bad in [
        r#"nav, "item""#,
        r#"nav, "missing""#,
        "nav, name",
        r#"name, "home""#,
    ] {
        let err = contract::compile(&source.replace(query, &format!("splitCollapsed({bad})")))
            .err()
            .unwrap();
        assert!(err.to_string().contains("splitCollapsed"), "{err}");
    }
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"com.example.inbox","name":"Inbox"}}"#,
    )
    .unwrap();
    let preflight = |src: &str| {
        std::fs::write(app.join("app.contract"), src).unwrap();
        crate::build::resident::Resident::preflight("inbox", app)
    };
    let nonreader = source.replace(query, "true");
    preflight(&nonreader).unwrap();
    let err = preflight(source).unwrap_err().to_string();
    assert!(
        err.contains("splitCollapsed") && err.contains("standalone"),
        "{err}"
    );
    let plain = contract::compile(&nonreader).unwrap();
    let reader = contract::compile(source).unwrap();
    let plan = Plan::decode(&reader.encode()).unwrap();
    assert!(plain.resources.is_empty());
    assert_eq!(plan.resources.len(), 1);
    for emit in [
        emit_uikit,
        emit_appkit,
        emit_uikit_development,
        emit_appkit_development,
    ] {
        for (p, reads) in [(&plain, false), (&plan, true)] {
            let links = emit(p, false, false, true, false).unwrap();
            assert_eq!(links.contains(".with_split_reads()"), reads);
        }
    }
    assert_eq!(emit_android(&plan).unwrap_err(), Plan::SPLIT_REMEDY);
    for host in contract::MODULE_TARGETS {
        let result =
            contract::check_plan_target(&plan, host, None, std::path::Path::new("app.contract"));
        match *host {
            "ios" | "macos" | "linux" | "windows" => result.unwrap(),
            _ => assert_eq!(result.unwrap_err()[0].message, Plan::SPLIT_REMEDY),
        }
    }
    let load = |p: &Plan, links| Admitted::<true, { u32::MAX }>::new(p, links).is_ok();
    let links = dynamic(StyleColumn::Ios);
    assert!(load(&plain, links));
    assert!(!load(&plan, links));
    let selected = exact_core_link::split_readers(links, false);
    assert!(load(&plan, selected));
    let mut invalid = plan;
    invalid.route_splits.clear();
    assert!(!load(&invalid, selected));
}
