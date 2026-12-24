use super::*;

#[test]
fn direct_reply_reopens_with_its_live_arrival() {
    use exact_engine_api::Deadlines;
    let (_app, mut state) = clock_fixture(
        "direct-reply-arrival",
        r#"source load() -> number:
  url "https://fixture.example/value"
component App:
  resource answer = load() as shape number else empty()
  view:
    text `${answer}`
"#,
    );
    let sample = std::rc::Rc::new(std::cell::Cell::new(0.));
    let read = sample.clone();
    assert_eq!(
        state.engine.live_clock(Box::new(move || read.get())),
        Verdict::Accepted
    );
    sample.set(10.);
    let Answer::Work(work) = state.handle(Op::TakeWork).unwrap() else {
        panic!("missing work")
    };
    let [work] = work.try_into().unwrap();
    assert_eq!(
        wired_verdict(
            &mut state,
            Op::Answer {
                capability: work.capability,
                reply: Reply::Response {
                    status: 200,
                    headers: vec![],
                    body: b"42".to_vec()
                }
            }
        ),
        Verdict::Accepted
    );
    let original = state.engine.turns(0);
    let arrival = original.last().unwrap().arrival;
    assert_eq!(
        arrival.map(|a| (a.ms(), a.observed_ms())),
        Some((10., Some(10.)))
    );
    assert_eq!(state.engine.screen().unwrap(), ["42"]);
    let checkpoint = state.checkpoint();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint)).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!(state.engine.turns(0), original);
    assert_eq!(state.engine.screen().unwrap(), ["42"]);
}

#[test]
fn authored_duo_hinge_matches_the_active_uikit_division() {
    let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
    state.test_work = Some(Vec::new());
    for (width, height, hinge, expected) in [
        (951., 669., Some([455.5, 40.]), [455.5, 40., 0., 0.]),
        (669., 951., Some([320., 40.]), [0., 0., 320., 40.]),
        (951., 669., None, [475.5, 0., 0., 0.]),
        (669., 951., None, [0., 0., 475.5, 0.]),
    ] {
        let size = exact_engine_api::Viewport {
            width,
            height,
            ..state.engine.viewport_sample().viewport()
        };
        let op = Op::TestViewport(size, None, true, hinge, Default::default());
        assert_eq!(wired_verdict(&mut state, op), Verdict::Accepted);
        let fold = state.engine.viewport_sample().fold;
        assert_eq!(
            [fold.hinge_x, fold.hinge_w, fold.hinge_y, fold.hinge_h],
            expected
        );
    }
}

#[test]
fn authored_duo_replays_older_square_viewports_as_columns() {
    let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
    state.test_work = Some(Vec::new());
    let size = exact_engine_api::Viewport {
        width: 600.,
        height: 600.,
        ..state.engine.viewport_sample().viewport()
    };
    let request = serde_json::json!({"test_viewport": [size, null, true, [210, 24]]});
    let op = serde_json::from_value(request).unwrap();
    assert_eq!(wired_verdict(&mut state, op), Verdict::Accepted);
    let fold = state.engine.viewport_sample().fold;
    assert_eq!((fold.cols, fold.rows, fold.hinge_x), (2, 1, 210.));
}

#[test]
fn a_test_viewport_cannot_change_a_live_session() {
    let mut state = State::new(make().unwrap(), Box::new(make), None, String::new());
    let before = state.checkpoint();
    let sample = state.engine.viewport_sample();
    let op = Op::TestViewport(
        sample.viewport(),
        Some([47., 0., 34., 0.]),
        false,
        None,
        Default::default(),
    );
    assert_eq!(wired_verdict(&mut state, op), Verdict::AppRefused);
    assert_eq!(state.checkpoint(), before);
    assert_eq!(state.engine.viewport_sample(), sample);
}

#[test]
fn resize_reopens_at_its_recorded_key() {
    use exact_engine_api::Deadlines;
    let (_app, mut state) = clock_fixture(
        "resize-arrival",
        r#"type Extent = {
  width: number,
}
component App:
  state changed = false
  state saw = false
  resource viewport = exactViewport() as shape Extent
  action flag:
    changed = true
  action press:
    saw = changed
  task wide when viewport.width >= 600 key=1:
    change(flag)
  view:
    button testId="press" press=press:
      text `${saw}`
"#,
    );
    let time = std::rc::Rc::new(std::cell::Cell::new(0.));
    let read = time.clone();
    assert_eq!(
        state.engine.live_clock(Box::new(move || read.get())),
        Verdict::Accepted
    );
    let Answer::Answered(Answered::Node(Some(node))) = state
        .handle(Op::Sync(Question::Find {
            test_id: "press".into(),
        }))
        .unwrap()
    else {
        panic!("missing press")
    };
    let before = state.turns();
    time.set(5.);
    let mut viewport = exact_engine_api::DEFAULT_VIEWPORT;
    viewport.width = 600.;
    let mut invalid = viewport;
    invalid.height = 0.;
    let checkpoint = state.checkpoint();
    let cursor = state.between.len();
    assert_eq!(
        wired_verdict(&mut state, Op::Resize(invalid)),
        Verdict::AppRefused
    );
    assert_eq!(
        (state.checkpoint(), state.between.len()),
        (checkpoint, cursor)
    );
    assert!(state.engine.deadline().is_none());
    assert_eq!(
        wired_verdict(&mut state, Op::Resize(viewport)),
        Verdict::Accepted
    );
    assert!(
        matches!(state.between.last(), Some((_, Between::Resize(_, Some(at)))) if at.ms() == 5.)
    );
    time.set(6.);
    assert_eq!(
        wired_verdict(&mut state, Op::Post(Event::Press { node })),
        Verdict::Queued
    );
    time.set(10.);
    assert_eq!(wired_verdict(&mut state, Op::Run), Verdict::Accepted);
    let recorded = state.engine.turns(before);
    let [clock, press] = recorded.as_slice() else {
        panic!("expected resize change and press: {recorded:?}")
    };
    assert!(
        matches!(&clock.cause, Cause::ClockFired(firing) if firing.step.unwrap().scheduled_ms == Some(5.))
    );
    assert!(matches!(press.cause, Cause::Event(Event::Press { .. })));
    let checkpoint = state.checkpoint();
    assert!(matches!(
        state.handle(Op::Reopen(checkpoint)).unwrap(),
        Answer::Url(_)
    ));
    assert_eq!(state.engine.turns(before), recorded);
    assert_eq!(state.engine.state(&["saw".into()]).unwrap(), ["true"]);
}

#[test]
fn seeded_test_operations_require_an_authored_session_and_preferences_replay() {
    let (_app, mut state) = clock_fixture(
        "preferences",
        r#"type Media = { prefersReducedMotion: bool }
component App:
  resource media = exactViewport() as shape Media
  view:
    text (media.prefersReducedMotion ? "Still" : "Moving")
"#,
    );
    let prefer = Op::TestPreference {
        name: "prefers-reduced-motion".into(),
        value: "reduce".into(),
    };
    let initial = state.checkpoint();
    let size = exact_engine_api::Viewport {
        width: 640.,
        height: 800.,
        ..state.engine.viewport_sample().viewport()
    };
    for op in [
        prefer.clone(),
        Op::TestPointerMount(1),
        Op::TestBurst,
        Op::TestDismissBrowser,
        Op::TestSend {
            slot: "saved".into(),
            defer: true,
        },
        Op::TestViewport(size, None, false, None, Default::default()),
    ] {
        assert_eq!(wired_verdict(&mut state, op), Verdict::AppRefused);
    }
    assert_eq!(state.checkpoint(), initial);
    state.test_work = Some(Vec::new());
    assert_eq!(wired_verdict(&mut state, prefer.clone()), Verdict::Accepted);
    let reduced = state.checkpoint();
    assert_ne!(reduced, initial);
    assert_eq!(wired_verdict(&mut state, prefer), Verdict::Idle);
    assert_eq!(state.checkpoint(), reduced);
    for (id, text) in [(reduced, "Still"), (initial, "Moving")] {
        assert!(matches!(
            state.handle(Op::Reopen(id)).unwrap(),
            Answer::Url(_)
        ));
        assert_eq!(state.engine.screen().unwrap(), [text]);
    }
}

#[test]
fn input_replies_leave_state_writes_in_the_session() {
    use crate::api::selection::{Query, Selection, Target};
    use crate::cli::{clock, press, scroll};
    let source = r#"component App:
  state count = 0
  state payload = ""
  action change:
    payload = `PAYLOAD${count}`
    count = count + 1
  view:
    column:
      button "Change" press=change testId="x"
      text `Count ${count} size ${payload.length}`
      scroll height=60 width=200 testId="port":
        column height=200 flex-shrink=0
"#
    .replace("PAYLOAD", &"x".repeat(4096));
    let (app, mut state) = clock_fixture("input-replies", &source);
    // A selection advances the checkpoint count without adding an engine turn.
    assert!(matches!(
        state.select(Query::Select(Target::TestId("x".into()))),
        Ok(Selection::Mounted(_))
    ));
    for count in 1..=2 {
        let result = cli_command(&app, &mut state, "press", "x", press);
        assert!(result.findings.is_empty(), "{:?}", result.findings);
        assert_eq!(result.result["url"], "/");
        assert_eq!(
            state.engine.screen().unwrap(),
            ["Change".to_string(), format!("Count {count} size 4097")]
        );
    }
    let result = cli_command(&app, &mut state, "clock", "+7", clock);
    assert_eq!(result.result["now_ms"], 7.);
    let result = cli_command(&app, &mut state, "scroll", "port", scroll);
    assert_eq!(result.result["position"]["offset"], 140.);
    let refused = cli_command(&app, &mut state, "scroll", "x", scroll);
    assert_eq!(refused.findings[0].id, "session.refused");
    assert_eq!(refused.result["checkpoint"], state.checkpoint());
    let turn = state.record(&api::Range::Last).unwrap().pop().unwrap();
    let cause = format!("turn {} ({})", turn.turn, turn.commit);
    assert!(refused.findings[0].message.contains(&cause));
    let result = cli_command(&app, &mut state, "clock", "+3", clock);
    assert_eq!(result.result["now_ms"], 10.);
}

#[test]
fn seeded_reopening_before_a_browser_call_releases_its_ticket() {
    let (_app, mut state) = clock_fixture(
        "browser-rewind",
        r#"type BrowserResult = { action: string }
component App:
  mutation result as shape BrowserResult
  action launch:
    send result = openBrowser("https://example.org")
  action save:
    send result = saveItem("Tea")
  view:
    column:
      button "Open" press=launch testId="open"
      button "Save" press=save testId="save"
"#,
    );
    state.enable_test_work(&Default::default());
    let before = state.checkpoint();
    let press = |state: &mut State<CapturedEngine>, target| {
        let node = state.test_node(target).unwrap();
        assert_eq!(
            wired_verdict(state, Op::Input(Event::Press { node })),
            Verdict::Accepted
        );
        state.take_asked().pop().unwrap()
    };
    let browser = press(&mut state, "open");
    assert_eq!(browser.source, "openBrowser");
    assert!(state.hold_browser(browser.ticket));
    assert!(!state.waiting_for_calls());
    state.handle(Op::Reopen(before)).unwrap();
    let save = press(&mut state, "save");
    assert_eq!(save.source, "saveItem");
    assert_eq!(save.ticket, browser.ticket);
    let waiting = state.waiting_for_calls();
    let dismissal = wired_verdict(&mut state, Op::TestDismissBrowser);
    assert_eq!((waiting, dismissal), (true, Verdict::Dropped));
}

#[test]
fn seeded_reopening_a_superseded_send_reuses_its_deferred_result() {
    let (_app, mut state) = clock_fixture(
        "send-rewind",
        r#"component App:
  mutation saved as shape string
  action save:
    send saved = writeItem("A")
  view:
    button("Save", press=save, testId="save")
"#,
    );
    state.enable_test_work(&Default::default());
    state.test_send("saved".into(), true).unwrap();
    let press = |state: &mut State<CapturedEngine>| {
        let node = state.test_node("save").unwrap();
        assert_eq!(
            wired_verdict(state, Op::Input(Event::Press { node })),
            Verdict::Accepted
        );
        state.take_asked().pop().unwrap()
    };
    let first = press(&mut state);
    let reply = Reply::Called(Ok(exact_plan::Value::str("A").to_bytes()));
    assert!(!state.called(first.epoch, first.ticket, reply.clone()));
    let before = state.checkpoint();
    press(&mut state);
    state.handle(Op::Reopen(before)).unwrap();
    let restored = state.take_asked().pop().expect("restore the first call");
    assert_eq!(restored.ticket, first.ticket);
    assert_eq!(restored.saved, Some(reply));
}
