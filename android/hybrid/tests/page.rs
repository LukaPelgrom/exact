//! Android session publication of `exactPage()` visibility and focus.

mod wire;

use exact_android::{FixedMeasure, Session};
use exact_engine_api::Viewport;
use wire::Mirror;

const PAGE_APP: &str = r#"
type Page = { visibilityState: string, persisted: bool, hasFocus: bool }
component App:
  resource page = exactPage() as shape Page
  view:
    text(`${page.visibilityState} ${page.persisted ? "kept" : "live"} ${page.hasFocus ? "key" : "idle"}`, testId="state")
"#;

fn viewport() -> Viewport {
    Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    }
}

fn boot(source: &str) -> (Session, Mirror) {
    let plan = contract::compile(source).expect("compile").encode();
    let session = Session::boot(&plan, 1, viewport(), Default::default(), FixedMeasure).unwrap();
    (session, Mirror::default())
}

fn state(session: &mut Session, mirror: &mut Mirror) -> String {
    if let Some(delta) = session.take_and_acknowledge_delta() {
        mirror.apply(&delta);
    }
    let id = mirror.by_test_id("state").expect("state node");
    mirror.nodes[&id].text.clone()
}

#[test]
fn the_activity_lifecycle_reaches_visibility_state_and_focus() {
    let (mut session, mut mirror) = boot(PAGE_APP);
    // The first frame precedes the first window focus callback.
    assert_eq!(state(&mut session, &mut mirror), "visible live idle");
    for (focused, hidden, expected) in [
        (true, false, "visible live key"),
        (false, false, "visible live idle"),
        (false, true, "hidden live idle"),
        (false, false, "visible live idle"),
        (true, false, "visible live key"),
    ] {
        assert!(session.set_window_visibility(focused, hidden, 0));
        assert_eq!(state(&mut session, &mut mirror), expected);
        assert!(!session.set_window_visibility(focused, hidden, 0));
        assert!(session.take_and_acknowledge_delta().is_none());
    }
}

#[test]
fn an_app_that_reads_no_page_ignores_the_lifecycle() {
    let (mut session, mut mirror) = boot(
        r#"component App:
  view:
    text("Hello", testId="state")
"#,
    );
    assert_eq!(state(&mut session, &mut mirror), "Hello");
    assert!(!session.set_window_visibility(false, true, 0));
    assert!(session.take_and_acknowledge_delta().is_none());
}

#[test]
fn a_visibility_task_runs_once_on_return_to_its_own_window() {
    let source = include_str!("fixtures/multi-window/app.contract")
        .replace(
            "component App",
            r#"type Page = { visibilityState: string }
component App
  resource page = exactPage() as shape Page
  state count = 0
  action counted
    count = count + 1
  task seen key=page.visibilityState
    change(counted)"#,
        )
        .replace(
            "      outlet",
            "      text `${count}` testId=\"state\"\n      outlet",
        );
    let plan = contract::compile(&source).unwrap().encode();
    let app = exact_android::window::AndroidApp::from_bytes(&plan).unwrap();
    let open = |id| {
        let mut session = Session::new_in_app(
            &app,
            id,
            id == 1,
            false,
            "/",
            None,
            viewport(),
            Default::default(),
            FixedMeasure,
            || {},
        )
        .unwrap();
        let mut mirror = Mirror::default();
        assert_eq!(state(&mut session, &mut mirror), "0");
        run_task(&mut session);
        assert_eq!(state(&mut session, &mut mirror), "1");
        (session, mirror)
    };
    let (mut first, mut shown) = open(1);
    let (mut second, _) = open(2);
    assert!(!first.set_window_visibility(true, false, 0));
    assert!(first.next_deadline().is_none());
    first.set_clock_paused(true);
    assert!(first.set_window_visibility(false, true, 0));
    assert!(first.set_window_visibility(false, false, 0));
    first.set_clock_paused(false);
    run_task(&mut first);
    assert_eq!(state(&mut first, &mut shown), "2");
    assert!(first.next_deadline().is_none());
    assert!(second.next_deadline().is_none());
    assert!(second.take_and_acknowledge_delta().is_none());
}

fn run_task(session: &mut Session) {
    let arm = session.next_deadline().expect("visibility change task");
    assert_eq!(
        session.wake_deadline(arm.token, 0),
        exact_android::WakeOutcome::Ran
    );
}

#[test]
fn portable_page_uses_android_before_the_first_focus_callback() {
    let (mut session, mut mirror) = boot(
        r#"type Page = { platform: string }
component App:
  resource page = exactPage() as shape Page
  view:
    text page.platform testId="state"
"#,
    );
    assert_eq!(state(&mut session, &mut mirror), "android");
    session.set_window_visibility(true, false, 0);
    assert_eq!(state(&mut session, &mut mirror), "android");
}
