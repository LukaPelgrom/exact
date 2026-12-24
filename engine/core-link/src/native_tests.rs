use super::*;

#[test]
fn plain_dialog_header_selects_the_row_solver_only_on_uikit() {
    let src = r#"component App:
  view:
    main:
      dialog id="sheet":
        header:
          text "Title" role="heading"
"#;
    let plan = contract::compile(src).unwrap();
    let links = emit_uikit(&plan, false, false, true, false).unwrap();
    assert!(links.contains(".with_sheet_headers()"));
    assert!(links.contains("driver_rows_without_inline"));
    assert!(links.contains("styles: Some("));
    let mut missing = crate::dynamic(StyleColumn::Ios);
    missing.product = Some(&exact_core_plan::Product {
        flex: false,
        grid: false,
        buttons: false,
        bound_edges: &[],
    });
    let flex = |host| {
        let report = missing.admit_on(host, &plan, |_, _| {}).unwrap();
        report.missing.get("layout.solver.flex").copied()
    };
    assert_eq!(flex(AdmissionHost::UIKit), Some(1));
    assert_eq!(flex(AdmissionHost::Portable), Some(1));
    assert_eq!(flex(AdmissionHost::AndroidCanvas), None);
    let current = missing.admit(&plan).unwrap();
    assert_eq!(
        current.missing.get("layout.solver.flex").copied(),
        flex(AdmissionHost::CURRENT)
    );
    let appkit = emit_appkit(&plan, false, false, true, false).unwrap();
    assert!(!appkit.contains(".with_sheet_headers()"));
    assert!(appkit.contains("driver_block_without_inline"));
    for custom in [
        src.replace("header:", "header padding=0:"),
        src.replace(" role=", " font-size=20 role="),
        src.replace("heading", "note"),
        src.replace("header:", "text \"First\"\n        header:"),
        format!("{src}          if true:\n            text \"More\"\n"),
    ] {
        let plan = contract::compile(&custom).unwrap();
        let links = emit_uikit(&plan, false, false, true, false).unwrap();
        assert!(!links.contains(".with_sheet_headers()"), "{custom}");
        assert!(links.contains("driver_block_without_inline"), "{custom}");
    }
}

#[test]
fn wide_gamut_paint_bakes_both_appearances_on_apple_hosts() {
    let src = r#"component App:
  state on = false
  action toggle:
    on = !on
  view:
    button(
      press=toggle, appearance="none", aria-label="Toggle", width=80, height=80,
      background-color="light-dark(color(display-p3 0 1 0), oklch(0.7 0.1 200 / 50%))",
      border="1px solid color(display-p3 1 0 0)"
    ):
      :active:
        background-color="color(display-p3 0 0 1)"
"#;
    let plan = contract::compile(src).unwrap();
    admit_ios(&plan, false).unwrap();
    assert!(!crate::plan_uses_colour_roles(&plan));
    let background = [0x00ff_00ff_u32, 0x40b1_b780];
    let pressed = [0x0000_ffff_u32; 2];
    let border = [0xff00_00ff_u32; 2];
    for emit in [emit_uikit, emit_appkit] {
        let links = emit(&plan, false, false, true, false).unwrap();
        assert!(!links.contains("parse_scalar_open"));
        assert!(links.contains(&format!("PaintOp::background({background:?})")));
        assert!(links.contains(&format!("PaintOp::press_background_color({pressed:?})")));
        for side in 0..4 {
            assert!(links.contains(&format!("PaintOp::border({side}, {border:?})")));
        }
    }
}

#[test]
fn capped_bodies_check_jump_targets_after_selecting_the_handlers() {
    let mut code = exact_plan::asm::Asm::new();
    let start = code.label();
    code.place(start).jump(start);
    let wire = code.finish();
    let bodies = BTreeSet::from([exact_plan::CodeSlice::borrowed(&wire)]);
    let err = capped_bodies(&mut String::new(), bodies).unwrap_err();
    assert!(err.contains("backward jump"), "{err}");
}

fn android_targets() -> [NativeTarget; 2] {
    [AdmissionHost::AndroidCanvas, AdmissionHost::AndroidHybrid].map(|host| NativeTarget {
        host,
        scene_admission: None,
    })
}

#[test]
fn android_links_both_colours_of_a_grouped_button_with_bound_disabled() {
    let plan = contract::compile(
        r#"component App
  state busy = false
  state shown = true
  action go:
    busy = !busy
  view:
    column:
      list(listStyle="inset-grouped"):
        section:
          button((busy ? "Saving…" : "Save"), press=go, disabled=busy)
      if shown:
        list(listStyle="inset-grouped"):
          section:
            button("Delete", press=go, destructive=true, disabled=(busy == true))
"#,
    )
    .unwrap();
    let colour = plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::TextColor as u16
        })
        .unwrap();
    for target in android_targets() {
        let (links, _) = emit_for(&plan, false, false, false, Some(target), false, false).unwrap();
        for (name, role) in [
            ("-exact-tertiary-label", "-exact-tertiary-label"),
            ("-exact-grouped-action-color", "AccentColor"),
            ("-exact-grouped-destructive-color", "-exact-system-red"),
        ] {
            let expected =
                crate::parse_style(&plan, &colour, &exact_plan::Value::str(role)).unwrap();
            let arm = format!("Some({name:?}) => Some({expected:?})");
            assert!(links.contains(&arm), "{arm}");
        }
        assert!(!links.contains("parse_scalar_open"));
    }
}

#[test]
fn android_links_the_reader_for_open_vector_paint_and_colour_scheme() {
    let app = |scheme: &str, paint: &str| {
        let src = format!(
            r##"component App:
  state tint = "#16a34a"
  state mode = "dark"
  state on = false
  action set(colour: string, scheme: string):
    tint = colour
    mode = scheme
    on = !on
  view:
    column color-scheme={scheme}:
      button "Red" press=set("#dc2626", "light")
      svg viewBox="0 0 24 24" width=48 height=48:
        path d="M4 12 L20 12" {paint}
"##
        );
        contract::compile(&src).unwrap()
    };
    let closed_fill = r##"fill=(on ? "#dc2626" : "#16a34a")"##;
    let closed_stroke = r##"stroke=(on ? "#dc2626" : "#16a34a")"##;
    let closed_scheme = r#"(on ? "light" : "dark")"#;
    for (scheme, paint, open) in [
        (r#""dark""#, "fill=tint", Some(true)),
        (r#""dark""#, "stroke=tint", Some(true)),
        ("mode", closed_fill, Some(false)),
        (closed_scheme, closed_fill, None),
        (closed_scheme, closed_stroke, None),
    ] {
        let plan = app(scheme, paint);
        for target in android_targets() {
            let (links, _) =
                emit_for(&plan, false, false, false, Some(target), false, false).unwrap();
            assert_eq!(
                links.contains("dynamic_bound_with"),
                open.is_some(),
                "{scheme} {paint}"
            );
            for srgb in [false, true] {
                let reader = format!("parse_scalar_open_with::<{srgb}>");
                let linked = open == Some(srgb);
                assert_eq!(
                    links.contains(&reader),
                    linked,
                    "{scheme} {paint}: {reader}"
                );
            }
        }
    }
    for (paint, id) in [
        ("fill=tint", StyleId::Fill),
        ("stroke=tint", StyleId::Stroke),
    ] {
        let plan = app(r#""dark""#, paint);
        let binding = plan.bindings.iter().find(|b| b.is_style(id)).unwrap();
        for colour in [
            "blue",
            "#abc",
            "rgb(255 0 0 / 50%)",
            "light-dark(blue, #16a34a)",
            "none",
            "currentcolor",
        ] {
            let value = exact_plan::Value::str(colour);
            let expected = crate::parse_style(&plan, &binding, &value);
            assert!(expected.is_some(), "{paint}: {colour}");
            let open = exact_core_plan::parse_scalar_open(&plan, &binding, &value);
            assert_eq!(open, expected, "{paint}: {colour}");
        }
    }
}

#[test]
fn bundled_page_refuses_navigation_without_changing_its_sandbox() {
    let source = r#"component App
  state note = ""
  action receive(data: string)
    note = data
  action went(e: FrameNavigation)
    note = e.destination
  view
    iframe "/deck/index.html" sandbox="allow-scripts allow-same-origin" message=receive navigate=went
"#;
    let check =
        |src: &str| crate::reader::bundled_entry(&contract::compile(src).unwrap()).map(|_| ());
    let error = check(source).unwrap_err();
    assert!(
        error.contains("does not support the `navigate=` handler") && !error.contains("sandbox"),
        "{error}"
    );
    check(&source.replace(" navigate=went", "")).unwrap();
}

#[test]
fn android_links_refuse_navigation_on_a_passive_frame() {
    let plan = contract::compile(
        r#"component App
  state last = ""
  action went(e: FrameNavigation)
    last = e.destination
  view
    iframe "data:text/html,Hello" sandbox="" navigate=went
"#,
    )
    .unwrap();
    for target in android_targets() {
        let error = require_presenters(&plan, Some(target)).unwrap_err();
        assert!(
            error.contains("`navigate=`") && error.contains("iframe"),
            "{error}"
        );
    }
}

#[test]
fn android_links_refuse_range_inputs_even_without_explicit_bounds() {
    let plan = contract::compile(
        r#"component App:
  view:
    input type="range" aria-label="Level"
"#,
    )
    .unwrap();
    for host in [AdmissionHost::AndroidCanvas, AdmissionHost::AndroidHybrid] {
        let target = NativeTarget {
            host,
            scene_admission: None,
        };
        let error = emit_for(&plan, false, false, false, Some(target), false, false)
            .expect_err("Android has no range presenter");
        assert!(
            error.contains("range") && error.contains("button"),
            "{error}"
        );
    }
}

#[test]
fn android_links_refuse_missing_canvas_effects() {
    for (style, reason) in [
        (r#"transition="translate 1s, color 1s""#, "translate"),
        (
            r#"transform-origin="top left" scale=1.2 transition="translate 1s""#,
            "translate",
        ),
        (r#"transition="all 1s, translate 0s, rotate 0s""#, "opacity"),
        (r#"transition="all 1s, translate 0s, opacity 0s""#, "rotate"),
        (
            r#"transition=(on ? "opacity 2s steps(2)" : "none")"#,
            "opacity",
        ),
        ("transition=timing", "literal"),
        (r#"border-right-style="dashed""#, "solid"),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state on = false
  state timing = "none"
  action update(value: string):
    timing = value
  view:
    view {style}
"#
        ))
        .unwrap();
        for target in android_targets() {
            let message = require_presenters(&plan, Some(target)).expect_err(style);
            assert!(message.contains(reason), "{style} received {message}");
        }
    }
}

#[test]
fn android_links_refuse_a_transition_on_a_dragged_photo() {
    let plan = contract::compile(
        r#"component App:
  state width = 0
  action measure(cw: number, ch: number, pw: number, ph: number):
    width = cw
  action place(x: number, y: number, scale: number, vx: number, vy: number, vs: number):
    width = x
  view:
    column overflow="hidden":
      column id="photo" transition="translate 1s":
        column transformDragFor="photo" transformgeometry=measure transformrelease=place
"#,
    )
    .unwrap();
    for target in android_targets() {
        let message = require_presenters(&plan, Some(target)).unwrap_err();
        assert!(message.contains("translate"), "{message}");
    }
}

fn feedback_plan(fixture: &str) -> Plan {
    contract::compile(&format!(
        r#"keyframes breathe:
  0%, 100% opacity=1
  50% opacity=0.4

component App:
  state count = 0
  action reload:
    count = count + 1
  view:
    column:
      {fixture}
"#
    ))
    .unwrap()
}

#[test]
fn links_without_a_refresh_presenter_refuse_either_attribute_and_suggest_a_button() {
    for owner in [
        "scroll height=120 refresh=reload",
        "list height=120 refreshing=false",
    ] {
        let plan = feedback_plan(owner);
        let [canvas, hybrid] = android_targets();
        for target in [Some(canvas), Some(hybrid), None] {
            let error =
                emit_for(&plan, false, false, false, target, false, false).expect_err(owner);
            if target.is_none() {
                assert!(error.contains("Table::Refresh"), "{error}");
            }
            assert!(
                error.contains("Remove `refresh` and `refreshing`") && error.contains("button"),
                "{error}"
            );
        }
    }
}

#[test]
fn android_link_checks_both_animation_bindings() {
    for key in ["animation", "-exact-exit-animation"] {
        let source = format!("view {key}=`breathe 1s ${{count}}ms`");
        let refusal = emit_android(&feedback_plan(&source)).unwrap_err();
        assert!(refusal.contains("complete animation string"), "{refusal}");
    }
}

#[test]
fn open_and_baked_button_families_preserve_explicit_inheritance() {
    let plan = contract::compile(
        r#"component App:
  state fam = "inherit"
  view:
    button "Go" appearance="auto" font-family=fam
"#,
    )
    .unwrap();
    let binding = plan
        .bindings
        .iter()
        .find(|b| b.is_style(StyleId::FontFamily))
        .unwrap();
    for family in ["inherit", "unset", ""] {
        let value = exact_plan::Value::str(family);
        let inherited = Some(exact_core_plan::Declaration::Set(
            exact_core_plan::StyleValue::Auto,
        ));
        assert_eq!(
            crate::parse_style(&plan, &binding, &value),
            inherited,
            "{family}"
        );
        assert_eq!(
            exact_core_plan::parse_scalar_open(&plan, &binding, &value),
            inherited,
            "{family}"
        );
    }
}

#[test]
fn android_links_press_feedback_and_omits_unplayed_keyframe_tracks() {
    for (fixture, refusal) in [
        (
            r#"button "Press" press=reload -exact-press-opacity=0.5"#,
            "Table::PressFeedback",
        ),
        (
            r#"button appearance="none" press=reload:
        :active:
          scale=0.97
        text "Press""#,
            "Table::PressFeedback",
        ),
        (
            r#"text "Pulse" animation="breathe 1s infinite""#,
            "Table::KeyframeAnim",
        ),
        (
            r#"text "Exit" -exact-exit-animation="breathe 1s""#,
            "Table::KeyframeAnim",
        ),
    ] {
        let plan = feedback_plan(fixture);
        for target in android_targets() {
            let (links, _) =
                emit_for(&plan, false, false, false, Some(target), false, false).unwrap();
            assert!(!links.contains("AnimEntry"), "{fixture}");
        }
        let refused = require_presenters(&plan, None).unwrap_err();
        assert!(refused.contains(refusal), "{fixture}: {refused}");
        if refusal == "Table::KeyframeAnim" {
            let links = emit_uikit(&plan, false, false, true, false).unwrap();
            assert!(links.contains("AnimEntry"), "{fixture}");
        }
    }
}

#[test]
fn android_placement_keeps_the_screen_and_clipboard_providers() {
    let plan = contract::compile(
        r#"component App:
  action copy:
    copyText("hi")
  view:
    column wakelock="screen"
      button "Copy" press=copy
"#,
    )
    .unwrap();
    assert_eq!(
        provider_mask(AdmissionHost::AndroidCanvas, &plan),
        exact_core_plan::WAKELOCK | exact_core_plan::CLIPBOARD_WRITER
    );
    // A build without screen support must refuse the same plan on both targets.
    let [canvas, hybrid] = android_targets()
        .map(|target| emit_for(&plan, false, false, false, Some(target), false, false));
    assert_eq!(canvas, hybrid);
}

#[test]
fn only_a_heading_beside_a_named_family_links_its_text_style_weight() {
    use exact_plan::code_links::FAMILY_HEADINGS;
    for (body, linked) in [
        (r#"h2 "Title" font-family="monospace""#, true),
        (
            r#"column font-family="monospace":
      input role="heading" aria-label="Title""#,
            true,
        ),
        (
            r#"text "Title" role=(narrow ? "heading" : "status") font-family="monospace""#,
            true,
        ),
        (
            r#"h2 "Title" font-family=(narrow ? "monospace" : "system-ui")"#,
            true,
        ),
        (r#"h2 "Title" font-weight=500"#, false),
        (r#"h2 "Title" font-family="system-ui""#, false),
        (r#"h2 "Title" font-family="inherit""#, false),
        (r#"h2 "Title" font-family="unset""#, false),
        (r#"button "Go" font-family="monospace" press=go"#, false),
        (
            r#"text "Note" font-family="monospace" font-weight=500"#,
            false,
        ),
    ] {
        let source = format!(
            "component App:\n  state narrow = true\n  action go:\n    narrow = false\n  view:\n    {body}\n"
        );
        let plan = contract::compile(&source).unwrap();
        for emit in [emit_uikit, emit_appkit] {
            let mut links = emit(&plan, false, false, true, false).unwrap();
            assert_eq!(links.contains(FAMILY_HEADINGS), linked, "{body}");
            enable_plan_updates(&mut links);
            assert_eq!(links.matches(FAMILY_HEADINGS).count(), 1, "{body}");
        }
    }
}

#[test]
fn runtime_translations_select_the_place_without_a_data_source() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (file, localized) in [
        ("semantics/corpus/localized/texts.contract", true),
        ("apps/hello/app.contract", false),
    ] {
        let plan = contract::compile_path(&root.join(file)).unwrap();
        let links = emit_uikit(&plan, false, false, true, false).unwrap();
        assert_eq!(links.contains("calls::t,"), localized);
        assert!(links.contains("data: None,"));
        assert_eq!(exact_origin_state::time::reads_wall_clock(&plan), localized);
    }
}

#[test]
fn grouped_link_badges_resolve_default_and_supplied_fills() {
    use exact_kernel_style::style::roles;
    use AdmissionHost::{AndroidCanvas, AndroidHybrid, AppKit, UIKit};

    let source = r#"use Badge from "exact:content"

component Inbox:
  view:
    list listStyle="inset-grouped":
      section:
        link href="/inbox":
          text "Inbox" flex=1 min-width=0
          Badge(label="128", tint=none)
          image "symbol:forward-chevron"
        link href="/sent":
          text "Sent" flex=1 min-width=0
          Badge(label="0", tint=some("-exact-system-green"))
          image "symbol:forward-chevron"
"#;
    let plan = contract::compile_path_source(std::path::Path::new("app.contract"), source).unwrap();
    let mut missing = Vec::new();
    for (label, host) in [
        ("iOS", UIKit),
        ("macOS", AppKit),
        ("Android", AndroidCanvas),
        ("hybrid", AndroidHybrid),
    ] {
        let apple = matches!(host, UIKit | AppKit);
        let target = NativeTarget {
            host,
            scene_admission: apple.then_some(true),
        };
        let (links, _) = emit_for(&plan, false, true, false, Some(target), apple, false).unwrap();
        // Orange occurs only in the test for a light fill.
        assert!(!links.contains("-exact-system-orange"));
        for name in ["-exact-tertiary-fill", "-exact-system-green"] {
            let id = roles::role(name).unwrap();
            let op = if apple {
                let role = roles::role_of(id).unwrap();
                format!("background({:?})", [role.light, role.dark])
            } else {
                format!(
                    "role(exact_core_plan::paint::PaintField::Background, {})",
                    id + 1
                )
            };
            let arm =
                format!("Some({name:?}) => Some(Paint(exact_core_plan::paint::PaintOp::{op}))");
            if !links.contains(&arm) {
                missing.push((label, name));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn grouped_header_records_its_named_font_reader() {
    let plan = contract::compile(
        r#"component App:
  view:
    list listStyle="inset-grouped":
      section:
        header:
          text "Card"
        row:
          text "Amount"
"#,
    )
    .unwrap();
    let mut named = false;
    each_uikit_style(&plan, &mut |id, key| {
        if key == "named font" {
            let value = exact_core_plan::literal_value(&plan, &plan.binding(id)).unwrap();
            named |= value.as_str() == Some("-exact-grouped-header-font");
        }
    })
    .unwrap();
    assert!(named);
}
