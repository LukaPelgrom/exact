//! A movement or lift must preserve the command order that acknowledgement sees.
use super::{nested_pan, pan_after_invoker, sheet_after_press, App, ROUTED_OCCLUSION_APP};

#[test]
fn rejected_pan_samples_cannot_run_a_deferred_close() {
    for sample in [
        None,
        Some((16, "bad", 0, "inside")),
        Some((29, "bad", 0, "inside")),
        Some((16, "50,0", 1, "inside")),
        Some((29, "50,0", 1, "inside")),
        Some((29, "50,0", 0, "behind")),
    ] {
        let mut app = nested_pan("", "pancancel=abort");
        assert!(app.session.set_dark(true));
        let delta = app.session.take_delta().unwrap().to_vec();
        let (button, mount) = app.target(app.node("request"));
        assert!(app.session.press(app.scene.revision, button, mount, 5));
        if let Some((kind, value, stale, name)) = sample {
            let (id, mount) = app.target(app.node(name));
            assert!(!app.session.native_event(
                app.scene.revision,
                id,
                mount + stale,
                kind,
                value.into(),
                6,
            ));
        }
        assert!(
            app.session.close_dialog_and_notify(app.node("top"), 7),
            "{sample:?}"
        );
        app.scene.apply(&delta);
        assert!(app.session.acknowledge_in_flight());
        app.publish();
        assert_eq!(
            app.scene.dialogs.as_ref().unwrap().open_stack,
            [app.node("lower")]
        );
        assert_eq!(app.text("notices"), "Notices 1");
    }
}

#[test]
fn sheet_pan_keeps_an_imperative_show_before_its_close_request() {
    for projected in [false, true] {
        for lift in [false, true] {
            let mut app = sheet_after_press(
                "",
                "pancancel=abort",
                r#"closedby="any""#,
                "",
                "\n    showModal(\"top\")",
            );
            let (button, mount) = app.target(app.node("request"));
            assert!(app.session.press(app.scene.revision, button, mount, 5));
            let pending = projected.then(|| app.session.take_delta().unwrap().to_vec());
            if lift {
                let (id, mount) = app.target(app.node("inside"));
                assert!(app.session.native_event(
                    app.scene.revision,
                    id,
                    mount,
                    16,
                    "50,0".into(),
                    6
                ));
            }
            if let Some(delta) = pending {
                app.scene.apply(&delta);
                assert!(app.session.acknowledge_in_flight());
            }
            app.publish();
            assert_eq!(
                app.scene.dialogs.as_ref().unwrap().open_stack,
                [app.node("lower")],
                "projected={projected}, lift={lift}"
            );
            if lift {
                assert_eq!(app.text("offset"), "Offset -1");
            }
        }
    }
}

#[test]
fn a_close_handler_can_reopen_after_an_earlier_redundant_show() {
    for phase in ["pending", "projected", "theme"] {
        let app = sheet_after_press(
            "",
            "pancancel=abort",
            r#"closedby="any" close=notify"#,
            "",
            "\n    showModal(\"top\")",
        );
        pan_after_invoker(app, "request", phase, -1, 2);
    }
}

#[test]
fn sheet_pan_keeps_a_show_before_a_later_close_request() {
    for first in ["open-dynamic", "repeat"] {
        for sample in [None, Some(29), Some(16)] {
            let mut app = nested_pan("", "pancancel=abort");
            assert!(app.session.set_dark(true));
            let delta = app.session.take_delta().unwrap().to_vec();
            for name in [first, "request"] {
                let (button, gen) = app.target(app.node(name));
                assert!(app.session.press(app.scene.revision, button, gen, 5));
            }
            if let Some(kind) = sample {
                let (id, gen) = app.target(app.node("inside"));
                let accepted =
                    app.session
                        .native_event(app.scene.revision, id, gen, kind, "50,0".into(), 6);
                assert_eq!(accepted, kind == 16);
            }
            app.scene.apply(&delta);
            assert!(app.session.acknowledge_in_flight());
            app.publish();
            assert_eq!(
                app.scene.dialogs.as_ref().unwrap().open_stack,
                [app.node("lower")],
                "{first} {sample:?}"
            );
            assert_eq!(app.text("notices"), "Notices 1");
            assert_eq!(
                app.text("offset"),
                if sample == Some(16) {
                    "Offset -1"
                } else {
                    "Offset 40"
                }
            );
        }
    }
}

#[test]
fn a_rejected_movement_cannot_block_the_next_dialog_contact() {
    for sample in [false, true] {
        let mut app = nested_pan("", "pancancel=abort");
        let (id, mount) = app.target(app.node("inside"));
        assert!(app
            .session
            .native_event(app.scene.revision, id, mount, 16, "1,0".into(), 4));
        app.publish();
        assert!(app.session.set_dark(true));
        let delta = app.session.take_delta().unwrap().to_vec();
        for name in ["open-dynamic", "request"] {
            let (button, gen) = app.target(app.node(name));
            assert!(app.session.press(app.scene.revision, button, gen, 5));
        }
        if sample {
            assert!(!app
                .session
                .native_event(app.scene.revision, id, mount, 29, "50,0".into(), 6));
        }
        app.scene.apply(&delta);
        assert!(app.session.acknowledge_in_flight());
        app.publish();
        assert_eq!(
            app.scene.dialogs.as_ref().unwrap().open_stack,
            [app.node("lower")]
        );
        assert!(app.press(app.target(app.node("next")), 8));
        assert_eq!(
            app.scene.dialogs.as_ref().unwrap().open_stack,
            [app.node("lower"), app.node("top")]
        );
        let (id, mount) = app.target(app.node("inside"));
        assert!(
            app.session
                .native_event(app.scene.revision, id, mount, 29, "8,0".into(), 9),
            "earlier movement={sample}"
        );
        app.publish();
        assert_eq!(app.text("counts"), "Moves 2, ends 1");
    }
}

#[test]
fn sheet_pan_checks_an_imperative_show_before_an_invoker_after_due_work() {
    for phase in ["pending", "theme"] {
        for blocked in [true, false] {
            let app = sheet_after_press(
                &format!("blocked = {blocked}"),
                "pancancel=abort",
                r#"closedby="none""#,
                &format!("\n    blocked = {}", !blocked),
                "\n    showModal(\"dynamic\")",
            );
            let (velocity, count) = if blocked { (50, 2) } else { (-1, 3) };
            pan_after_invoker(app, "request", phase, velocity, count);
        }
    }
}

#[test]
fn sheet_pan_ignores_a_show_on_a_route_covered_at_lift() {
    let (_, end) = ROUTED_OCCLUSION_APP
        .split_once("component Detail:")
        .unwrap();
    let (start, _) = ROUTED_OCCLUSION_APP.split_once("component App:").unwrap();
    let mut app = App::open(&format!(
        r#"{start}component App:
  state velocity = 0
  action cover:
    nav = push(nav, "/detail")
  task expiry mount:
    after(100, cover)
  action drag(dx: number, dy: number):
    velocity = dx
  action lift(vx: number, vy: number):
    velocity = vx
  view:
    main width="100%" height="100%":
      view height=40 testId="drag" pan=drag panrelease=lift
      text `Velocity ${{velocity}}` testId="velocity"
      outlet

component Home:
  view:
    column:
      button commandfor="home" command="show-modal" testId="open":
        text "Show"
      dialog id="home" closedby="any" testId="modal":
        text "Home"
component Detail:{end}"#
    ));
    app.session.set_test_clock_ms(0.);
    let (id, gen) = app.target(app.node("drag"));
    assert!(app
        .session
        .native_event(app.scene.revision, id, gen, 29, "5,0".into(), 1));
    app.publish();
    let (button, mount) = app.target(app.node("open"));
    assert!(app.session.press(app.scene.revision, button, mount, 2));
    let due = app.session.next_deadline().unwrap();
    app.session.set_test_clock_ms(due.at_ms);
    assert!(app
        .session
        .native_event(app.scene.revision, id, gen, 16, "50,0".into(), 100));
    app.publish();
    assert!(app.scene.occluded(button));
    assert!(app.scene.dialogs.as_ref().unwrap().open_stack.is_empty());
    assert_eq!(app.text("velocity"), "Velocity 50");
}
