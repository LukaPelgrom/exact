//! The captured corpus observations and typed refusals (LLP 1177 §3).
//! Kept separate from CLI integration tests so the gate can run them alone.

#[path = "support/core_runner.rs"]
pub(crate) mod exact_runner;

#[path = "it/corpus.rs"]
mod corpus;

#[path = "it/rejects.rs"]
mod rejects;

#[path = "read_after_write.rs"]
mod read_after_write;

#[path = "control_names.rs"]
mod control_names;

#[path = "behavior/conditional_attribute_selection.rs"]
mod conditional_attribute_selection;

#[path = "../../tests/account.rs"]
mod account;

#[path = "behavior/action_bodies.rs"]
mod action_bodies;

#[path = "behavior/duo_lab.rs"]
mod duo_lab;

#[test]
fn watch_buttons_can_disable_reset_at_zero() {
    let source = include_str!("../../../host/trials/watchos/Counter.contract");
    let counter = contract_syntax::parse(source).unwrap();
    contract::watch::check(&counter).unwrap();
}

#[test]
fn conditional_description_uses_the_runner_region_links() {
    use exact_engine_api::{Engine, Viewport};
    let plan = contract::compile(
        r#"component App:
  state shown = true
  view:
    view font-size=16:
      view height=8
      if shown:
        dl:
          dt:
            text "Day"
          dd:
            text "24 h"
      view height=8
"#,
    )
    .unwrap();
    let viewport = Viewport {
        width: 200.,
        height: 100.,
        font: 16.,
    };
    let mut engine = exact_runner::from_plan_viewport(plan, 1, viewport).unwrap();
    engine.open("/").unwrap();
    let scene = engine.take_revision().unwrap().unwrap();
    let list = scene.nodes.iter().find(|n| n.children_count == 2).unwrap();
    let detail = scene.children[list.children_offset as usize + 1];
    let row = scene.nodes.iter().find(|n| n.node == detail).unwrap();
    assert_eq!((list.y, row.x, row.width), (24., 40., 160.));
}

#[path = "it/app_json.rs"]
mod app_json;

#[test]
fn notification_targets_admit_only_bound_operations() {
    let path = std::path::Path::new("tests/fixtures/standard_modules/reminders.contract");
    let mut admitted = Vec::new();
    for (imports, action) in [
        (
            "scheduleLocal",
            r#"  action notify:
    scheduleLocal(id="note", title="Review note", body="Chapter 3", requestPermission=true)"#,
        ),
        (
            "PushSubscription, subscribePush",
            "  mutation registered as shape PushSubscription
  action notify:
    send registered = subscribePush()",
        ),
        (
            "unsubscribePush",
            "  action notify:
    unsubscribePush()",
        ),
    ] {
        let source = format!(
            r#"use {imports} from "@exact/notifications"
component App:
{action}
  view:
    button "Notify" press=notify
"#
        );
        let (plan, map) = contract::compile_path_source_mapped(path, &source).unwrap();
        for target in ["web", "windows", "macos", "linux"] {
            match contract::check_plan_target(&plan, target, Some(&map), path) {
                Ok(()) => admitted.push((target, imports)),
                Err(errors) => {
                    assert_eq!(errors.len(), 1, "{errors:?}");
                    let error = &errors[0];
                    assert_eq!(error.id, "contract-module-target-unsupported");
                    assert!(error.message.contains(target), "{error}");
                    if target == "web" {
                        assert!(error.message.contains("Remote push"), "{error}");
                        assert!(error.message.contains("scheduleLocal"), "{error}");
                    }
                }
            }
        }
    }
    assert_eq!(
        admitted,
        [("web", "scheduleLocal"), ("macos", "scheduleLocal")]
    );
}

#[test]
fn the_scene_runner_needs_a_presenter_for_computed_outlines() {
    let plan = contract::compile(
        r#"component App:
  state quiet = true
  action toggle:
    quiet = !quiet
  view:
    column:
      input aria-label="Title" testId="title" outline-style=(quiet ? "none" : none)
      button "Toggle" press=toggle testId="toggle"
"#,
    )
    .unwrap();
    let viewport = exact_engine_api::Viewport {
        width: 200.,
        height: 100.,
        font: 16.,
    };
    let error = exact_runner::from_plan_viewport(plan, 1, viewport)
        .err()
        .unwrap();
    assert!(error.contains("value.style.outline_style"), "{error}");
}

#[test]
fn backdrop_requires_a_dialog_and_a_host_that_paints_it() {
    let path = std::path::Path::new("app.contract");
    let source = r#"style Editor:
  ::backdrop:
    background-color="light-dark(#00000066, #00000099)"
component App:
  view:
    dialog class=Editor:
      input aria-label="Draft"
"#;
    let (plan, map) = contract::compile_path_source_mapped(path, source).unwrap();
    let mut session = contract::CompileSession::new();
    session.set_contract_overlay(path, source);
    for &host in contract::MODULE_TARGETS {
        let built = contract::check_plan_target(&plan, host, Some(&map), path);
        let checked = session.check_target(path, Some(host), &mut Default::default());
        if host == "web" {
            built.unwrap();
            checked.unwrap();
            continue;
        }
        let errors = built.unwrap_err();
        assert_eq!(errors[0].span.line, 3, "{host}: {errors:?}");
        assert!(errors[0].message.contains("::backdrop"), "{errors:?}");
        let checked = checked
            .err()
            .expect("native check must refuse the same declaration");
        assert_eq!(checked[0].span, errors[0].span);
        assert_eq!(checked[0].message, errors[0].message);
    }
    for bad in [
        source.replace("dialog", "view"),
        source.replace("background-color", "opacity"),
        source.replace("light-dark(#00000066, #00000099)", "missing.token"),
    ] {
        let error = contract::compile(&bad).unwrap_err();
        assert_eq!(error.span.line, 3, "{error}");
    }
    let slider = r##"component App:
  view:
    input type="range" aria-label="Gain":
      ::slider-track:
        background-color="#00000066"
"##;
    contract::compile(slider).unwrap();
    let error = contract::compile(&slider.replace("#00000066", "light-dark(#00000066, #00000099)"))
        .unwrap_err();
    assert_eq!(error.span.line, 5, "{error}");
}

#[test]
fn native_preflight_sees_the_arm_that_the_plan_omits() {
    let path = std::path::Path::new("app.contract");
    let source = r#"component App
  view
    column
      Panel(shown=false)
component Panel(shown: bool)
  view
    if shown:
      input type="range" aria-label="Volume"
    else:
      text "Quiet"
"#;
    let mut session = contract::CompileSession::new();
    session.set_contract_overlay(path, source);
    let contract::PortCompiled::Ordinary(plan, map) = session
        .check_target(path, Some("android"), &mut Default::default())
        .unwrap()
    else {
        panic!("expected an ordinary plan");
    };
    let has_input = |plan: &exact_plan::Plan, map: &contract::SourceMap| {
        (0..plan.nodes.len()).any(|i| map.node(i).is_some_and(|(_, (span, _))| span.line == 8))
    };
    assert!(has_input(&plan, &map));
    let (published, sites) = session.compile_path_mapped(path).unwrap();
    assert!(!has_input(&published, &sites));

    let dialog = source.replace(
        r#"input type="range" aria-label="Volume""#,
        "dialog:\n        ::backdrop:\n          background-color=\"red\"\n        text \"Edit\"",
    );
    session.set_contract_overlay(path, dialog);
    let errors = session
        .check_target(path, Some("ios"), &mut Default::default())
        .err()
        .expect("UIKit cannot paint a dialog backdrop");
    assert_eq!(errors[0].span.line, 10);
    assert!(errors[0].message.contains("::backdrop"));
}
