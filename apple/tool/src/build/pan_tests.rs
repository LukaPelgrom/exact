use super::{super::layout_pan, SwiftHooks};

#[test]
fn seeded_a_layout_pan_only_covers_its_own_pan_handlers() {
    for (child, missing) in [
        ("view", None),
        ("view longpress=hold", Some("handlers.event.longpress")),
        ("view panrelease=shift", Some("handlers.event.panrelease")),
        (r#"view gesture="long-press" longpress=hold"#, None),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state x = 0
  action shift(dx: number, dy: number):
    x = x + dx
  action hold:
    x = 0
  view:
    column pan=shift panrelease=shift pancancel=hold:
      {child}
"#,
        ))
        .unwrap();
        let result = crate::admit::admit_ios_plan(&plan, &crate::root(), false);
        if let Some(key) = missing {
            let errors = result.unwrap_err();
            assert!(
                errors.iter().any(|error| error.key.as_deref() == Some(key)),
                "{errors:?}"
            );
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn a_pan_without_styles_selects_input_and_the_uikit_scroll_policy() {
    let plan = contract::compile("component App:\n  state x = 0\n  action shift(dx: number, dy: number):\n    x = x + dx\n  view:\n    view pan=shift\n").unwrap();
    assert!(crate::selection::uses_box_transforms(&plan));
    assert!(super::super::plan_uses_gesture_commits(&plan));
    assert!(!exact_apple_stamp::gesture::needs_gesture_bridge(&plan));
    let captured =
        crate::build::captured_inputs::CapturedInputs::for_plan(&plan, false, false, false, false)
            .unwrap();
    assert!(captured.shown);
    crate::admit::admit_ios_plan(&plan, &crate::root(), false).unwrap();
    crate::admit::ios_links(&plan, false, false, true, true).unwrap();
    assert!(exact_core_link::emit_native(&plan, false, false, true, true).is_err());
    exact_core_link::emit_appkit(&plan, false, false, true, true).unwrap();
    let mut wired = String::new();
    SwiftHooks {
        transform: true,
        layout_pan: layout_pan(&plan, false),
        ..Default::default()
    }
    .emit(&mut wired);
    assert!(wired.contains("host.nativeInput(target, .pancancel"));
    assert!(wired.contains("target.target.generation == generation"));
    assert!(!wired.contains("ExactGestureBridge"));

    let mut passive = String::new();
    SwiftHooks {
        transform: true,
        gesture_commits: true,
        ..Default::default()
    }
    .emit(&mut passive);
    assert!(passive.contains("return ScrollPolicyPan("));
    assert!(!passive.contains("return LayoutPan"));
}

#[test]
fn a_pan_cannot_share_a_moving_box_or_select_a_canvas() {
    let plan = contract::compile(
        r#"component App:
  state x = 0
  action shift(dx: number, dy: number):
    x = x + dx
  view:
    column:
      view pan=shift
      view pan=shift gesture="swipe(both, knee=28, commit=56)"
"#,
    )
    .unwrap();
    assert_eq!(crate::selection::style_refusals(&plan), vec![(2, "pan")]);
    assert_eq!(
        crate::selection::style_refusals_for_product(&plan, false, true),
        vec![(1, "pan"), (2, "pan")]
    );
}

#[test]
fn only_a_layout_pan_with_an_axis_links_early_scroll_arbitration() {
    for (view, axis) in [
        (r#"view translate="8px 0px""#, false),
        ("view pan=shift", false),
        (r#"view touch-action="pan-y""#, false),
        (r#"view pan=shift touch-action="auto""#, false),
        (r#"view pan=shift touch-action="none""#, false),
        ("view pan=shift:\n      view touch-action=\"pan-y\"", false),
        (r#"view pan=shift touch-action="pan-x""#, true),
        (r#"view pan=shift touch-action="pan-y""#, true),
    ] {
        check_pan_links(view, axis, false);
    }
}

#[test]
fn pan_selection_follows_possible_descendants() {
    check_pan_links(
        r#"view pan=shift touch-action="pan-y":
      text "Word" user-select="text""#,
        true,
        true,
    );
    for (view, selection) in [
        (r#"text "Word" user-select="text""#, false),
        (
            r#"view pan=shift:
      text "Word" user-select="text""#,
            true,
        ),
        (
            r#"view pan=shift:
      column user-select="text":
        text "Word""#,
            true,
        ),
        (
            r#"column:
      view pan=shift:
        text "Plain"
      text "Outside" user-select="text""#,
            false,
        ),
        (
            r#"column:
      text "Outside" user-select="text"
      view pan=shift:
        column:
          if x > 0:
            text "Dynamic""#,
            true,
        ),
        (
            r#"column:
      view pan=shift:
        Label(value="One")
        Label(value="Two")
        Label(value="Three")
      text "Outside" user-select="text"

component Label(value: string):
  derive caption = `${value}!`
  view:
    text caption"#,
            true,
        ),
        (
            r#"column:
      Frame():
        text "One"
      Frame():
        text "Two" user-select="text"

component Frame:
  slot
  state x = 0
  action shift(dx: number, dy: number):
    x = x + dx
  view:
    view pan=shift:
      children"#,
            true,
        ),
    ] {
        check_pan_links(view, false, selection);
    }
}

fn check_pan_links(view: &str, axis: bool, selection: bool) {
    let source = format!(
        r#"component App:
  state x = 0
  action shift(dx: number, dy: number):
    x = x + dx
  view:
    {view}
"#
    );
    let plan = contract::compile_at_tier(&source, contract::ComponentTier::Frames).unwrap();
    if view.contains("component Label") {
        assert!(!plan.component_uses.is_empty());
    }
    if view.contains("component Frame") {
        assert!(!plan.component_slots.is_empty());
    }
    for reloadable in [false, true] {
        let mut hooks = SwiftHooks {
            transform: crate::selection::uses_box_transforms(&plan),
            layout_pan: layout_pan(&plan, reloadable),
            ..Default::default()
        };
        let mut sources = Vec::new();
        hooks.attach_optional_bridges(
            &crate::root(),
            false,
            &plan,
            reloadable,
            &mut String::new(),
            &mut sources,
        );
        let mut links = String::new();
        hooks.emit(&mut links);
        let pan = exact_core_plan::presentation::hears_pan(&plan);
        let selected = selection || (reloadable && pan);
        let linked = |file: &str| sources.iter().any(|path| path.ends_with(file));
        let case = format!("{view}, reloadable={reloadable}");
        assert_eq!(linked("AxisLayoutPan.swift"), axis, "{case}");
        assert_eq!(
            links.contains("func scrollDirection("),
            pan && !axis,
            "{case}"
        );
        assert_eq!(linked("PanSelection.swift"), selected, "{case}");
        assert_eq!(
            links.contains("typealias PanSelection = ScrollPolicyPan"),
            pan && !selected,
            "{case}"
        );
    }
}
