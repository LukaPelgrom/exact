//! Replay hybrid session deltas in the Android canvas and deliver the selected
//! press to the same session. Only the temporary copies of the hit tester change.

#[path = "occlusion/canvas.rs"]
mod canvas;
#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[path = "occlusion/dialog_order.rs"]
mod dialog_order;
mod wire;

use canvas::Canvas;
use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, Viewport};
use wire::Mirror;

const OCCLUSION_APP: &str = r##"
component App:
  state covered = false
  state hiddenTaps = 0
  state clippedTaps = 0
  action bumpHidden:
    hiddenTaps = hiddenTaps + 1
  action bumpClipped:
    clippedTaps = clippedTaps + 1
  action openCover:
    covered = true
  view:
    column width="100%" height="100%" background-color="#f8fafc":
      button press=bumpHidden width=200 height=60 testId="hidden-btn":
        text `Hidden: ${hiddenTaps}` testId="hidden-count"
      button press=openCover width=200 height=48 testId="open-cover":
        text "Cover"
      scroll width=200 height=40 overflow="scroll" testId="clip-box":
        column width=200 height=60 flex-shrink=0:
          text "Above"
        button press=bumpClipped width=200 height=40 flex-shrink=0 testId="clipped-btn":
          text `Clipped: ${clippedTaps}` testId="clipped-count"
      if covered:
        column position="absolute" inset=0 background-color="#111827" testId="cover-panel":
          text "Blocking Cover" testId="cover-label"
"##;

const ROUTED_OCCLUSION_APP: &str = r##"
routes nav:
  home "/" Home:
    detail "/detail" Detail
  notfound NotFound

component App:
  view:
    main width="100%" height="100%":
      outlet

component Home:
  state homeTaps = 0
  action bumpHome:
    homeTaps = homeTaps + 1
  view:
    column width="100%" height="100%" background-color="#ffffff":
      button press=bumpHome width=200 height=60 testId="home-btn":
        text `Home: ${homeTaps}` testId="home-count"

component Detail:
  view:
    column position="absolute" inset=0 testId="detail-surface":
      text "Detail"

component NotFound:
  props:
    url: string
  view:
    text url
"##;

struct App {
    session: Session,
    scene: Mirror,
    deltas: Vec<Vec<u8>>,
}

impl App {
    fn open(source: &str) -> Self {
        let plan = contract::compile(source).unwrap().encode();
        let session = Session::boot(
            &plan,
            1,
            Viewport {
                width: 393.,
                height: 851.,
                font: 16.,
            },
            SafeAreaInsets::default(),
            FixedMeasure,
        )
        .unwrap();
        let mut app = Self {
            session,
            scene: Mirror::default(),
            deltas: vec![],
        };
        app.publish();
        app
    }

    fn publish(&mut self) {
        while let Some(bytes) = self.session.take_and_acknowledge_delta() {
            self.scene.apply(&bytes);
            self.deltas.push(bytes);
        }
        assert_eq!(self.session.last_error(), "");
    }

    fn node(&self, name: &str) -> u32 {
        let ids = self.scene.any_by_test_id(name);
        assert_eq!(ids.len(), 1, "{name}: {ids:?}");
        ids[0]
    }

    fn text(&self, name: &str) -> &str {
        &self.scene.nodes[&self.node(name)].text
    }

    fn center(&self, id: u32) -> (f32, f32) {
        let target = &self.scene.nodes[&id];
        let [x, y, w, h] = target.frame;
        let mut point = (x + w / 2., y + h / 2.);
        let mut parent = target.parent;
        while parent != 0 {
            let node = &self.scene.nodes[&parent];
            point.0 += node.frame[0];
            point.1 += node.frame[1];
            parent = node.parent;
        }
        point
    }

    fn press(&mut self, hit: (u32, u32), at: u64) -> bool {
        let accepted = self.session.press(self.scene.revision, hit.0, hit.1, at);
        self.publish();
        accepted
    }

    fn target(&self, id: u32) -> (u32, u32) {
        (id, self.scene.nodes[&id].generation)
    }
}

fn no_hit(hit: Option<(u32, u32)>, reason: &str) -> Result<(), String> {
    match hit {
        Some((id, generation)) => Err(format!("{reason} (node {id}, generation {generation})")),
        None => Ok(()),
    }
}

#[test]
fn the_session_refuses_a_direct_press_on_a_covered_route() {
    let mut app = App::open(ROUTED_OCCLUSION_APP);
    let home = app.node("home-btn");
    assert!(app.session.open_url_at("/detail", 1));
    app.publish();
    assert!(app.scene.occluded(home));
    let revision = app.scene.revision;
    assert!(!app.press(app.target(home), 2));
    assert_eq!(app.scene.revision, revision);
    assert_eq!(app.text("home-count"), "Home: 0");
}

#[test]
#[ignore = "compiles the Android canvas with Kotlin, JDK 17 and the Android 36 SDK"]
fn android_pointer_occlusion_blocks_covered_targets_and_refuses_seeds() {
    let canvas = Canvas::compile();
    let mut app = App::open(OCCLUSION_APP);
    let hidden = app.node("hidden-btn");
    let point = app.center(hidden);
    let first = canvas.hit(&app.deltas, point, "clean").unwrap();
    assert_eq!(first, app.target(hidden));
    assert!(app.press(first, 1));
    assert_eq!(app.text("hidden-count"), "Hidden: 1");

    let scroll = app.node("clip-box");
    let clipped = app.node("clipped-btn");
    let frame = app.scene.nodes[&scroll].frame;
    assert!(app.scene.nodes[&scroll].clip.is_some());
    let below = app.center(clipped);
    assert!(below.1 > app.center(scroll).1 + frame[3] / 2.);
    let clipping = "pointer hit bypassed container clip";
    no_hit(canvas.hit(&app.deltas, below, "clean"), clipping).unwrap();
    assert_eq!(app.text("clipped-count"), "Clipped: 0");
    let overflow = canvas.hit(&app.deltas, below, "overflow");
    assert_eq!(overflow, Some(app.target(clipped)));
    assert!(no_hit(overflow, clipping).unwrap_err().contains(clipping));
    assert!(app.press(overflow.unwrap(), 2));
    assert_eq!(app.text("clipped-count"), "Clipped: 1");

    let cover = app.node("open-cover");
    let open = canvas.hit(&app.deltas, app.center(cover), "clean").unwrap();
    assert_eq!(open, app.target(cover));
    assert!(app.press(open, 3));
    assert!(app.scene.by_test_id("cover-panel").is_some());
    let covered = "pointer hit bypassed opaque cover and activated hidden target";
    no_hit(canvas.hit(&app.deltas, point, "clean"), covered).unwrap();
    assert_eq!(app.text("hidden-count"), "Hidden: 1");
    let through = canvas.hit(&app.deltas, point, "transparent");
    assert_eq!(through, Some(app.target(hidden)));
    let diagnostic = no_hit(through, covered).unwrap_err();
    assert!(app.press(through.unwrap(), 4));
    assert_eq!(app.text("hidden-count"), "Hidden: 2");

    let mut routed = App::open(ROUTED_OCCLUSION_APP);
    let home = routed.node("home-btn");
    let point = routed.center(home);
    assert_eq!(
        canvas.hit(&routed.deltas, point, "clean"),
        Some(routed.target(home))
    );
    assert!(routed.session.open_url_at("/detail", 1));
    routed.publish();
    assert!(routed.scene.occluded(home));
    let route = "pointer hit bypassed covered route surface";
    no_hit(canvas.hit(&routed.deltas, point, "clean"), route).unwrap();
    let exposed = canvas.hit(&routed.deltas, point, "exposed");
    assert_eq!(exposed, Some(routed.target(home)));
    assert!(no_hit(exposed, route).unwrap_err().contains(route));
    assert!(!routed.press(exposed.unwrap(), 2));
    assert_eq!(routed.text("home-count"), "Home: 0");
    eprintln!();
    eprintln!("seed refused: android-pointer-occlusion-bypass :: {diagnostic}");
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn a_covered_route_accepts_only_its_active_pan_cleanup() {
    for (kind, value, listener) in [
        (37, "", "pancancel=restore"),
        (16, "0,0", ""),
        (16, "20,0", ""),
        (16, "20,0", "pancancel=restore"),
    ] {
        for nested in [false, true] {
            let target = if nested {
                "    column:\n      column"
            } else {
                "    column"
            };
            let indent = if nested { "        " } else { "      " };
            let home = format!(
                r#"component Home:
  state x = 0
  action drag(dx: number, dy: number):
    x = x + dx
  action settle(vx: number, vy: number):
    x = vx
  action restore:
    x = 0
  view:
{target} pan=drag panrelease=settle {listener} width=300 height=200 testId="drawer":
{indent}text `Offset ${{x}}` testId="offset"

"#
            );
            let (start, rest) = ROUTED_OCCLUSION_APP.split_once("component Home:").unwrap();
            let (_, end) = rest.split_once("component Detail:").unwrap();
            let mut app = App::open(&format!("{start}{home}component Detail:{end}"));
            let (node, generation) = app.target(app.node("drawer"));
            let send = |app: &mut App, kind, value: &str, at| {
                let ok = app.session.native_event(
                    app.scene.revision,
                    node,
                    generation,
                    kind,
                    value.into(),
                    at,
                );
                app.publish();
                ok
            };
            assert!(send(&mut app, 29, "45,0", 1));
            assert_eq!(app.text("offset"), "Offset 45");
            assert!(app.session.open_url_at("/detail", 2));
            app.publish();
            assert!(app.scene.occluded(node));
            assert!(!send(&mut app, 29, "10,0", 3));
            assert!(!send(&mut app, 16, "invalid", 4));
            assert!(
                send(&mut app, kind, value, 5),
                "kind {kind}, nested {nested}"
            );
            assert!(!send(&mut app, kind, value, 6));
            assert!(app.session.back(7));
            app.publish();
            assert_eq!(app.text("offset"), "Offset 0");
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn pan_lift_resolves_an_interruption_from_the_last_move_before_ui_ack() {
    for guard in [
        "disabled=(x > 40)",
        r#"pointer-events=(x > 40 ? "none" : "auto")"#,
    ] {
        for (listener, expected) in [("pancancel=restore", "Offset -1"), ("", "Offset 0")] {
            let mut app = App::open(&format!(
                r#"component App:
  state x = 0
  action drag(dx: number, dy: number):
    x = x + dx
  action settle(vx: number, vy: number):
    x = vx
  action restore:
    x = -1
  view:
    button appearance="none" pan=drag panrelease=settle {listener} {guard} width=300 height=200 testId="drawer":
      text `Offset ${{x}}` testId="offset"
"#
            ));
            let (node, generation) = app.target(app.node("drawer"));
            let rev = app.scene.revision;
            assert!(app
                .session
                .native_event(rev, node, generation, 29, "45,0".into(), 1));
            let delta = app.session.take_delta().unwrap().to_vec();
            assert!(!app
                .session
                .native_event(rev, node, generation + 1, 16, "50,0".into(), 2));
            assert!(app
                .session
                .native_event(rev, node, generation, 16, "50,0".into(), 3));
            app.scene.apply(&delta);
            assert!(app.session.acknowledge_in_flight());
            app.publish();
            assert_eq!(app.text("offset"), expected);
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn pan_lift_without_release_handler_retires_covered_cleanup() {
    let actions = r#"  action drag(x: number, y: number):
    homeTaps = 1
  action restore:
    homeTaps = 0
  action bumpHome:"#;
    let app_source = ROUTED_OCCLUSION_APP
        .replace("  action bumpHome:", actions)
        .replace(
            "button press=bumpHome",
            "button pan=drag pancancel=restore press=bumpHome",
        );
    let mut app = App::open(&app_source);
    let (node, generation) = app.target(app.node("home-btn"));
    let rev = app.scene.revision;
    assert!(app
        .session
        .native_event(rev, node, generation, 29, "45,0".into(), 1));
    assert!(app
        .session
        .native_event(rev, node, generation, 16, "0.0,0.0".into(), 2));
    app.publish();
    assert!(app.session.open_url_at("/detail", 3));
    app.publish();
    assert!(app.scene.occluded(node));
    assert!(!app
        .session
        .native_event(app.scene.revision, node, generation, 37, String::new(), 4));
    assert!(app.session.back(5));
    app.publish();
    assert_eq!(app.text("home-count"), "Home: 1");
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn pan_move_rechecks_a_cover_opened_at_its_deadline() {
    let home = r#"component Home:
  state moves = 0
  state cancelled = 0
  action drag(dx: number, dy: number):
    moves = moves + 1
  action restore:
    cancelled = cancelled + 1
  view:
    column pan=drag pancancel=restore width=300 height=200 testId="drawer":
      text `Moves ${moves}, cancelled ${cancelled}` testId="counts"

"#;
    let (start, rest) = ROUTED_OCCLUSION_APP.split_once("component Home:").unwrap();
    let (_, end) = rest.split_once("component Detail:").unwrap();
    let start = start.replace(
        "component App:",
        r#"component App:
  action cover:
    nav = push(nav, "/detail")
  task expire mount:
    after(100, cover)"#,
    );
    let mut app = App::open(&format!("{start}{home}component Detail:{end}"));
    let (node, generation) = app.target(app.node("drawer"));
    app.session.set_test_clock_ms(0.);
    let due = app.session.next_deadline().expect("cover armed");
    assert!(app
        .session
        .native_event(app.scene.revision, node, generation, 29, "45,0".into(), 1));
    app.publish();
    assert_eq!(app.text("counts"), "Moves 1, cancelled 0");
    app.session.set_test_clock_ms(due.at_ms);
    let accepted =
        app.session
            .native_event(app.scene.revision, node, generation, 29, "8,0".into(), 100);
    app.publish();
    assert!(app.scene.occluded(node));
    assert!(!accepted, "A due route covered the moving pane");
    for expected in [true, false] {
        assert_eq!(
            app.session
                .native_event(app.scene.revision, node, generation, 37, String::new(), 101),
            expected
        );
        app.publish();
    }
    assert!(app.session.back(102));
    app.publish();
    assert_eq!(app.text("counts"), "Moves 1, cancelled 1");
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn opening_a_dialog_interrupts_the_background_pan_before_and_after_publication() {
    for publish in ["pending", "in flight", "shown"] {
        for (listener, expected) in [("pancancel=abort", "Offset -1"), ("", "Offset 0")] {
            let mut app = App::open(&format!(
                r#"component App:
  state x = 0
  action drag(dx: number, dy: number):
    x = x + dx
    showModal("due-sheet")
  action dragInside(dx: number, dy: number):
    x = x + dx
  action fling(vx: number, vy: number):
    x = vx
  action abort:
    x = -1
  view:
    column:
      button appearance="none" pan=drag panrelease=fling {listener} width=300 height=200 testId="drawer":
        text `Offset ${{x}}` testId="offset"
      dialog id="due-sheet" closedby="any" testId="modal":
        button appearance="none" pan=dragInside panrelease=fling testId="inside":
          text "Sheet"
"#
            ));
            let (node, generation) = app.target(app.node("drawer"));
            let rev = app.scene.revision;
            assert!(app
                .session
                .native_event(rev, node, generation, 29, "45,0".into(), 1));
            if publish == "shown" {
                app.publish();
            } else if publish == "in flight" {
                app.scene.apply(app.session.take_delta().unwrap());
            }
            let rev = if publish == "shown" {
                app.scene.revision
            } else {
                rev
            };
            assert!(
                app.session
                    .native_event(rev, node, generation, 16, "50,0".into(), 2),
                "{publish}"
            );
            if publish == "in flight" {
                assert!(app.session.acknowledge_in_flight());
            }
            app.publish();
            assert_eq!(
                app.scene.dialogs.as_ref().unwrap().open_stack,
                [app.node("modal")]
            );
            assert_eq!(app.text("offset"), expected, "{publish}");
            let rev = app.scene.revision;
            assert!(!app
                .session
                .native_event(rev, node, generation, 29, "1,0".into(), 3));
            let (inside, mount) = app.target(app.node("inside"));
            assert!(app
                .session
                .native_event(rev, inside, mount, 29, "3,0".into(), 4));
            assert!(app
                .session
                .native_event(rev, inside, mount, 16, "8,0".into(), 5));
            app.publish();
            assert_eq!(app.text("offset"), "Offset 8");
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
fn check_sheet_pan(closing: bool) {
    for publication in ["pending", "in flight", "shown"] {
        for (listener, expected) in [("pancancel=abort", "Offset -1"), ("", "Offset 0")] {
            let close = if closing {
                "\n    close(\"sheet\")"
            } else {
                ""
            };
            let mut app = App::open(&format!(
                r#"component App:
  state x = 0
  state cancels = 0
  action move(dx: number, dy: number):
    x = x + dx{close}
  action fling(vx: number, vy: number):
    x = vx
  action abort:
    x = -1
    cancels = cancels + 1
  view:
    column:
      button commandfor="sheet" command="show-modal" testId="open":
        text "Open"
      text `Cancels ${{cancels}}` testId="count"
      text `Offset ${{x}}` testId="offset"
      button appearance="none" pan=move panrelease=fling {listener} testId="page":
        text "Page"
      dialog id="sheet" closedby="any" testId="modal":
        button appearance="none" pan=move panrelease=fling {listener} testId="inside":
          text "Sheet"
"#
            ));
            let open = app.target(app.node("open"));
            if closing {
                assert!(app.press(open, 1));
                assert_eq!(
                    app.scene.dialogs.as_ref().unwrap().open_stack,
                    [app.node("modal")]
                );
            }
            let (node, mount) = app.target(app.node(if closing { "inside" } else { "page" }));
            let mut rev = app.scene.revision;
            assert!(app
                .session
                .native_event(rev, node, mount, 29, "45,0".into(), 2));
            if !closing {
                assert!(app.session.press(rev, open.0, open.1, 3));
            }
            if publication == "shown" {
                app.publish();
                rev = app.scene.revision;
            } else if publication == "in flight" {
                app.scene.apply(app.session.take_delta().unwrap());
            }
            let moved = app
                .session
                .native_event(rev, node, mount, 29, "1,0".into(), 4);
            assert!(!app
                .session
                .native_event(rev, node, mount, 16, "invalid".into(), 4));
            assert!(
                app.session
                    .native_event(rev, node, mount, 16, "50,0".into(), 5),
                "{publication}"
            );
            if publication == "in flight" {
                assert!(app.session.acknowledge_in_flight());
            }
            app.publish();
            assert_eq!(
                app.text("offset"),
                expected,
                "{publication}, movement accepted = {moved}"
            );
            assert!(!moved, "{publication}");
            assert_eq!(
                app.scene.dialogs.as_ref().unwrap().open_stack.is_empty(),
                closing
            );
            let rev = app.scene.revision;
            let again = app
                .session
                .native_event(rev, node, mount, 37, String::new(), 6);
            app.publish();
            let count = if listener.is_empty() {
                "Cancels 0"
            } else {
                "Cancels 1"
            };
            assert_eq!(app.text("count"), count, "{publication}");
            assert!(!again);
            let (other, generation) = app.target(app.node(if closing { "page" } else { "inside" }));
            let rev = app.scene.revision;
            assert!(app
                .session
                .native_event(rev, other, generation, 29, "2,0".into(), 6));
            assert!(app
                .session
                .native_event(rev, other, generation, 16, "8,0".into(), 7));
            app.publish();
            assert_eq!(app.text("offset"), "Offset 8");
            if closing {
                assert!(app.press(open, 8));
                assert_eq!(
                    app.scene.dialogs.as_ref().unwrap().open_stack,
                    [app.node("modal")],
                    "reopen after {publication}"
                );
            }
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_close_interrupts_the_drag_inside_the_sheet() {
    check_sheet_pan(true);
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_declarative_open_interrupts_the_background_drag() {
    check_sheet_pan(false);
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_checks_which_surface_the_timer_closes_before_the_lift() {
    for (target, expected) in [("sheet", "Offset -1"), ("other", "Offset 50")] {
        let mut app = App::open(&format!(
            r#"component App:
  state x = 0
  action dismiss:
    close("{target}")
  action drag(dx: number, dy: number):
    x = x + dx
  action fling(vx: number, vy: number):
    x = vx
  action abort:
    x = -1
  task expiry mount:
    after(100, dismiss)
  view:
    column:
      button commandfor="sheet" command="show-modal" testId="open":
        text "Open"
      text `Offset ${{x}}` testId="offset"
      dialog id="sheet" closedby="any" testId="modal":
        button appearance="none" pan=drag panrelease=fling pancancel=abort testId="inside":
          text "Sheet"
      dialog id="other" closedby="any":
        text "Other"
"#
        ));
        app.session.set_test_clock_ms(0.);
        assert!(app.press(app.target(app.node("open")), 1));
        let (node, generation) = app.target(app.node("inside"));
        assert!(app.session.native_event(
            app.scene.revision,
            node,
            generation,
            29,
            "45,0".into(),
            2
        ));
        app.publish();
        let deadline = app.session.next_deadline().expect("expiry armed");
        app.session.set_test_clock_ms(deadline.at_ms);
        assert!(app.session.native_event(
            app.scene.revision,
            node,
            generation,
            16,
            "50,0".into(),
            100
        ));
        app.publish();
        assert_eq!(app.text("offset"), expected, "{target}");
        assert_eq!(
            app.scene.dialogs.as_ref().unwrap().open_stack.is_empty(),
            target == "sheet"
        );
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_only_finishes_an_accepted_layout_contact() {
    for (kind, value) in [(37, ""), (16, "50,0")] {
        let mut app = App::open(
            r#"component App:
  state x = 0
  action move(dx: number, dy: number):
    x = x + dx
  action settle(vx: number, vy: number):
    x = vx
  action abort:
    x = -1
  view:
    column:
      button commandfor="sheet" command="show-modal" testId="open":
        text "Open"
      text `Offset ${x}` testId="offset"
      button appearance="none" pan=move panrelease=settle pancancel=abort testId="page":
        text "Page"
      view gesture="pan" panrelease=settle testId="recognizer" height=36
      dialog id="sheet" closedby="any" testId="modal":
        text "Sheet"
"#,
        );
        assert!(app.press(app.target(app.node("open")), 1));
        let (page, mount) = app.target(app.node("page"));
        let rev = app.scene.revision;
        assert!(!app
            .session
            .native_event(rev, page, mount, 29, "5,0".into(), 2));
        if kind == 16 {
            assert!(app.session.close_dialog_and_notify(app.node("modal"), 3));
            app.publish();
        }
        let ended =
            app.session
                .native_event(app.scene.revision, page, mount, kind, value.into(), 4);
        app.publish();
        assert_eq!(app.text("offset"), "Offset 0", "{kind}");
        assert!(!ended);
        if kind == 16 {
            // A gesture program commits a velocity without layout movement events.
            let (id, generation) = app.target(app.node("recognizer"));
            assert!(app.session.native_event(
                app.scene.revision,
                id,
                generation,
                kind,
                value.into(),
                5
            ));
            app.publish();
            assert_eq!(app.text("offset"), "Offset 50");
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
fn nested_pan(command: &str, listener: &str) -> App {
    sheet_contact(command, listener, "closedby=\"any\"", "")
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
fn sheet_contact(command: &str, listener: &str, top: &str, on_move: &str) -> App {
    sheet_after_press(command, listener, top, on_move, "")
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
fn sheet_after_press(
    command: &str,
    listener: &str,
    top: &str,
    on_move: &str,
    on_request: &str,
) -> App {
    let timer = if command.is_empty() {
        String::new()
    } else {
        format!("  action expire:\n    {command}\n  task expiry mount:\n    after(100, expire)\n")
    };
    let mut app = App::open(&format!(
        r#"component App:
  state x = 0
  state moves = 0
  state ends = 0
  state notices = 0
  state blocked = false
  action notify:
    notices = notices + 1{on_request}
  action refuse:
    notices = notices + 1
    preventDefault()
  action disable:
    blocked = true
{timer}  action move(dx: number, dy: number):
    x = x + dx
    moves = moves + 1{on_move}
  action settle(vx: number, vy: number):
    x = vx
    ends = ends + 1
  action abort:
    x = -1
    ends = ends + 1
  view:
    column:
      button commandfor="lower" command="show-modal" testId="open":
        text "Open"
      text `Offset ${{x}}` testId="offset"
      text `Moves ${{moves}}, ends ${{ends}}` testId="counts"
      column inert=true:
        dialog id="other" closedby="any" testId="other":
          text "Unavailable"
      column inert=blocked:
        dialog id="dynamic" closedby="any" testId="dynamic":
          text "Dynamic"
      button appearance="none" pan=move testId="behind":
        text "Behind"
      dialog id="lower" closedby="any" testId="lower":
        button commandfor="top" command="show-modal" testId="next":
          text "Open next"
      text `Notices ${{notices}}` testId="notices"
      dialog id="top" {top} testId="top":
        button commandfor="top" command="request-close" press=notify testId="request":
          text "Request"
        button press=disable testId="disable-only":
          text "Change"
        button commandfor="dynamic" command="show-modal" testId="open-dynamic":
          text "Open dynamic"
        button commandfor="dynamic" command="show-modal" press=disable testId="disable":
          text "Disable"
        button commandfor="other" command="show-modal" testId="blocked":
          text "Try"
        button commandfor="top" command="close" testId="dismiss":
          text "Dismiss"
        button commandfor="top" command="show-modal" testId="repeat":
          text "Repeat"
        button appearance="none" pan=move panrelease=settle {listener} testId="inside":
          text "Sheet"
"#
    ));
    app.session.set_test_clock_ms(0.);
    assert!(app.press(app.target(app.node("open")), 1));
    assert!(app.press(app.target(app.node("next")), 2));
    let stack = [app.node("lower"), app.node("top")];
    assert_eq!(app.scene.dialogs.as_ref().unwrap().open_stack, stack);
    let (id, mount) = app.target(app.node("inside"));
    assert!(app
        .session
        .native_event(app.scene.revision, id, mount, 29, "40,0".into(), 3));
    app.publish();
    assert_eq!(app.text("counts"), "Moves 1, ends 0");
    app
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_ignores_repeated_shows_but_an_ancestor_close_interrupts_it() {
    for (command, expected) in [
        ("showModal(\"top\")", "Offset 50"),
        ("showModal(\"lower\")", "Offset 50"),
        ("close(\"lower\")", "Offset -1"),
        ("close(\"top\")\n    showModal(\"top\")", "Offset -1"),
    ] {
        let mut app = nested_pan(command, "pancancel=abort");
        let (id, mount) = app.target(app.node("inside"));
        let stack = [app.node("lower"), app.node("top")];
        let deadline = app.session.next_deadline().unwrap();
        app.session.set_test_clock_ms(deadline.at_ms);
        assert!(app
            .session
            .native_event(app.scene.revision, id, mount, 16, "50,0".into(), 100));
        app.publish();
        assert_eq!(app.text("offset"), expected, "{command}");
        let remaining = if command == "close(\"lower\")" {
            &[][..]
        } else {
            &stack[..]
        };
        assert_eq!(app.scene.dialogs.as_ref().unwrap().open_stack, remaining);
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
fn check_pan_after_commands(mut app: App, phase: &str, expected: i32) {
    let stack = [app.node("lower"), app.node("top")];
    let (id, mount) = app.target(app.node("inside"));
    if phase == "shown" {
        app.publish();
        assert_eq!(app.scene.dialogs.as_ref().unwrap().open_stack, stack);
    }
    let pending = (phase == "in flight").then(|| app.session.take_delta().unwrap().to_vec());
    let send = |app: &mut App, kind, value: &str, at| {
        app.session
            .native_event(app.scene.revision, id, mount, kind, value.into(), at)
    };
    let moved = send(&mut app, 29, "1,0", 101);
    assert!(!app
        .session
        .native_event(app.scene.revision, id, mount + 1, 16, "50,0".into(), 102));
    assert!(send(&mut app, 16, "50,0", 102));
    if let Some(delta) = pending {
        app.scene.apply(&delta);
        assert!(app.session.acknowledge_in_flight());
    }
    app.publish();
    assert_eq!(
        app.text("offset"),
        format!("Offset {expected}"),
        "{phase}, moved={moved}"
    );
    assert_eq!(moved, expected == 50);
    assert!(!send(&mut app, 37, "", 103));
    app.publish();
    assert_eq!(
        app.text("counts"),
        if moved {
            "Moves 2, ends 1"
        } else {
            "Moves 1, ends 1"
        }
    );
    assert_eq!(app.scene.dialogs.as_ref().unwrap().open_stack, stack);
    assert!(send(&mut app, 29, "3,0", 104));
    assert!(send(&mut app, 16, "8,0", 105));
    app.publish();
    assert_eq!(app.text("offset"), "Offset 8");
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_remembers_a_timer_reopening_the_same_surface_after_ack() {
    for phase in ["shown", "pending", "in flight"] {
        for (command, listener, expected) in [
            ("showModal(\"other\")", "pancancel=abort", 50),
            ("showModal(\"top\")", "pancancel=abort", 50),
            (
                "close(\"top\")\n    showModal(\"top\")",
                "pancancel=abort",
                -1,
            ),
            ("close(\"top\")\n    showModal(\"top\")", "", 0),
        ] {
            let mut app = nested_pan(command, listener);
            let due = app.session.next_deadline().unwrap();
            app.session.set_test_clock_ms(due.at_ms);
            assert_eq!(
                app.session.wake_deadline(due.token, due.at_ms as u64),
                exact_android::WakeOutcome::Ran
            );
            check_pan_after_commands(app, phase, expected);
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_remembers_declarative_close_and_reopen() {
    for phase in ["shown", "pending"] {
        let mut app = nested_pan("", "pancancel=abort");
        for name in ["dismiss", "repeat"] {
            let (id, mount) = app.target(app.node(name));
            assert!(app.session.press(app.scene.revision, id, mount, 4));
        }
        check_pan_after_commands(app, phase, -1);
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_keeps_velocity_when_a_due_show_targets_an_inert_dialog() {
    let mut app = nested_pan("showModal(\"other\")", "pancancel=abort");
    assert!(app.session.snapshot().inert(app.node("other")));
    let due = app.session.next_deadline().unwrap();
    app.session.set_test_clock_ms(due.at_ms);
    check_pan_after_commands(app, "pending", 50);
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_keeps_velocity_when_an_invoker_disables_its_target() {
    let mut app = nested_pan("", "pancancel=abort");
    assert!(!app.session.snapshot().inert(app.node("dynamic")));
    let (id, mount) = app.target(app.node("disable"));
    assert!(app.session.press(app.scene.revision, id, mount, 4));
    check_pan_after_commands(app, "pending", 50);
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_keeps_velocity_when_a_deferred_invoker_targets_an_inert_dialog() {
    let mut app = nested_pan("", "pancancel=abort");
    assert!(app.session.snapshot().inert(app.node("other")));
    let (id, mount) = app.target(app.node("blocked"));
    assert!(app.session.press(app.scene.revision, id, mount, 4));
    check_pan_after_commands(app, "pending", 50);
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_ignores_a_repeated_show_before_the_next_ack() {
    for declarative in [true, false] {
        for in_flight in [false, true] {
            let command = if declarative {
                r#"commandfor="sheet" command="show-modal""#
            } else {
                "press=again"
            };
            let mut app = App::open(&format!(
                r#"component App:
  state x = 0
  action again:
    showModal("sheet")
  action move(dx: number, dy: number):
    x = x + dx
  action settle(vx: number, vy: number):
    x = vx
  view:
    column:
      button commandfor="sheet" command="show-modal" testId="open":
        text "Open"
      text `Offset ${{x}}` testId="offset"
      dialog id="sheet" closedby="any" testId="modal":
        button {command} testId="again":
          text "Repeat"
        view pan=move panrelease=settle testId="inside" height=30
"#
            ));
            assert!(app.press(app.target(app.node("open")), 1));
            let (id, mount) = app.target(app.node("inside"));
            let rev = app.scene.revision;
            assert!(app
                .session
                .native_event(rev, id, mount, 29, "40,0".into(), 2));
            let again = app.target(app.node("again"));
            assert!(app.session.press(rev, again.0, again.1, 3));
            if in_flight {
                app.scene.apply(app.session.take_delta().unwrap());
            }
            assert!(app
                .session
                .native_event(rev, id, mount, 16, "50,0".into(), 4));
            if in_flight {
                assert!(app.session.acknowledge_in_flight());
            }
            app.publish();
            assert_eq!(
                app.text("offset"),
                "Offset 50",
                "{command}, flight={in_flight}"
            );
            assert_eq!(
                app.scene.dialogs.as_ref().unwrap().open_stack,
                [app.node("modal")]
            );
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_respects_the_close_request_decision_before_and_during_flight() {
    for (attrs, closes, notices) in [
        (r#"closedby="none""#, false, 1),
        (r#"closedby="any" cancel=refuse"#, false, 2),
        (r#"closedby="any" cancel=notify"#, true, 2),
    ] {
        for phase in ["pending", "projected", "in flight", "shown"] {
            let mut app = sheet_contact("", "pancancel=abort", attrs, "");
            let (id, mount) = app.target(app.node("inside"));
            let mut pending = None;
            if phase == "in flight" {
                let (button, gen) = app.target(app.node("disable-only"));
                assert!(app.session.press(app.scene.revision, button, gen, 4));
                pending = Some(app.session.take_delta().unwrap().to_vec());
            }
            let (button, gen) = app.target(app.node("request"));
            assert!(app.session.press(app.scene.revision, button, gen, 5));
            if phase == "projected" {
                pending = Some(app.session.take_delta().unwrap().to_vec());
            } else if phase == "shown" {
                app.publish();
            }
            let moved =
                app.session
                    .native_event(app.scene.revision, id, mount, 29, "1,0".into(), 6);
            assert!(app
                .session
                .native_event(app.scene.revision, id, mount, 16, "50,0".into(), 7));
            if let Some(delta) = pending {
                app.scene.apply(&delta);
                assert!(app.session.acknowledge_in_flight());
            }
            app.publish();
            let case = format!("{attrs}, {phase}");
            assert_eq!(app.text("notices"), format!("Notices {notices}"), "{case}");
            assert_eq!(
                app.scene.dialogs.as_ref().unwrap().open_stack.len(),
                if closes { 1 } else { 2 },
                "{case}"
            );
            assert_eq!(
                app.text("offset"),
                if closes { "Offset -1" } else { "Offset 50" },
                "{case}"
            );
            assert_ne!(moved, closes, "{case}");
            assert_eq!(
                app.text("counts"),
                if closes {
                    "Moves 1, ends 1"
                } else {
                    "Moves 2, ends 1"
                },
                "{case}"
            );
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_uses_the_published_eligibility_of_an_in_flight_show() {
    for blocked in [true, false] {
        let command = format!("blocked = {blocked}\n    showModal(\"dynamic\")");
        let mut app = sheet_contact(
            &command,
            "pancancel=abort",
            r#"closedby="any""#,
            "\n    blocked = false",
        );
        let (id, mount) = app.target(app.node("inside"));
        let due = app.session.next_deadline().unwrap();
        app.session.set_test_clock_ms(due.at_ms);
        assert_eq!(
            app.session.wake_deadline(due.token, due.at_ms as u64),
            exact_android::WakeOutcome::Ran
        );
        let delta = app.session.take_delta().unwrap().to_vec();
        assert_eq!(app.session.snapshot().inert(app.node("dynamic")), blocked);
        if !blocked {
            let (button, gen) = app.target(app.node("disable-only"));
            assert!(app.session.press(app.scene.revision, button, gen, 101));
        }
        let moved = app
            .session
            .native_event(app.scene.revision, id, mount, 29, "1,0".into(), 102);
        assert!(app
            .session
            .native_event(app.scene.revision, id, mount, 16, "50,0".into(), 103));
        app.scene.apply(&delta);
        assert!(app.session.acknowledge_in_flight());
        app.publish();
        assert_eq!(
            app.text("offset"),
            if blocked { "Offset 50" } else { "Offset -1" },
            "blocked={blocked}"
        );
        assert_eq!(moved, blocked);
        assert_eq!(
            app.text("counts"),
            if blocked {
                "Moves 2, ends 1"
            } else {
                "Moves 1, ends 1"
            }
        );
    }
}

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn pan_reports_its_own_acceptance_after_a_refused_timer() {
    for kind in [29, 16, 37] {
        let mut app = App::open(
            r#"component App:
  state keyNum = 1
  state x = 0
  action fail:
    keyNum = 1 / 0
  task expire mount:
    after(100, fail)
  task keyed when keyNum != 1 key=keyNum:
    every(100, fail)
  action move(dx: number, dy: number):
    x = x + dx
  action settle(vx: number, vy: number):
    x = vx
  action abort:
    x = -1
  view:
    column z-index=keyNum:
      text `Offset ${x}` testId="offset"
      view height=36 pan=move panrelease=settle pancancel=abort testId="drag"
"#,
        );
        let (id, mount) = app.target(app.node("drag"));
        app.session.set_test_clock_ms(0.);
        if kind != 29 {
            assert!(app
                .session
                .native_event(app.scene.revision, id, mount, 29, "1,0".into(), 1));
            app.publish();
        }
        let due = app.session.next_deadline().unwrap();
        app.session.set_test_clock_ms(due.at_ms);
        let payload = if kind == 37 { "" } else { "50,0" };
        let accepted =
            app.session
                .native_event(app.scene.revision, id, mount, kind, payload.into(), 100);
        while let Some(delta) = app.session.take_and_acknowledge_delta() {
            app.scene.apply(&delta);
        }
        assert_eq!(
            app.text("offset"),
            if kind == 37 { "Offset -1" } else { "Offset 50" }
        );
        assert!(accepted, "kind={kind}");
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
fn pan_after_invoker(mut app: App, button: &str, phase: &str, ends: i32, count: usize) {
    let mut pending = match phase {
        "theme" => {
            assert!(app.session.set_dark(true));
            Some(app.session.take_delta().unwrap().to_vec())
        }
        "frozen" => {
            let (node, gen) = app.target(app.node("disable-only"));
            assert!(app.session.press(app.scene.revision, node, gen, 4));
            Some(app.session.take_delta().unwrap().to_vec())
        }
        _ => None,
    };
    let (id, mount) = app.target(app.node("inside"));
    let (button, gen) = app.target(app.node(button));
    assert!(app.session.press(app.scene.revision, button, gen, 5));
    if phase == "projected" {
        pending = Some(app.session.take_delta().unwrap().to_vec());
    }
    if let Some(due) = app.session.next_deadline() {
        app.session.set_test_clock_ms(due.at_ms);
    }
    assert!(app
        .session
        .native_event(app.scene.revision, id, mount, 16, "50,0".into(), 100));
    if let Some(delta) = pending {
        app.scene.apply(&delta);
        assert!(app.session.acknowledge_in_flight());
    }
    app.publish();
    assert_eq!(
        app.text("offset"),
        format!("Offset {ends}"),
        "phase={phase}"
    );
    assert_eq!(app.text("counts"), "Moves 1, ends 1");
    assert_eq!(app.scene.dialogs.as_ref().unwrap().open_stack.len(), count);
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_reads_close_policy_after_the_invoking_press() {
    for phase in ["pending", "theme", "frozen", "projected"] {
        for (attrs, permits_now) in [
            (r#"closedby=(notices == 0 ? "any" : "none")"#, false),
            (r#"closedby=(notices == 0 ? "none" : "any")"#, true),
        ] {
            let closes = permits_now != (phase == "frozen");
            let app = sheet_contact("", "pancancel=abort", attrs, "");
            pan_after_invoker(
                app,
                "request",
                phase,
                if closes { -1 } else { 50 },
                if closes { 1 } else { 2 },
            );
        }
    }
}

#[cfg(all(exact_native, exact_android_canvas, exact_dialogs))]
#[test]
fn sheet_pan_checks_deferred_invokers_after_due_work_at_lift() {
    for phase in ["pending", "theme"] {
        for blocked in [false, true] {
            let command = format!("blocked = {blocked}");
            let movement = format!("\n    blocked = {}", !blocked);
            let app = |attrs| sheet_contact(&command, "pancancel=abort", attrs, &movement);
            let velocity = if blocked { 50 } else { -1 };
            pan_after_invoker(
                app(r#"closedby="any""#),
                "open-dynamic",
                phase,
                velocity,
                if blocked { 2 } else { 3 },
            );
            pan_after_invoker(
                app(r#"closedby=(blocked ? "none" : "any")"#),
                "request",
                phase,
                velocity,
                if blocked { 2 } else { 1 },
            );
        }
    }
}
