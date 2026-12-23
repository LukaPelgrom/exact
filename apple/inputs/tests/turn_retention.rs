use super::*;

const COUNTER: &str = "component Counter
  state count = 0
  action increment
    count = count + 1
  view
    button press=increment testId=\"press\"
      text \"Press\"
";

fn press_target(session: &mut SelectedSession, revision: &exact_scene::Revision) -> Target {
    let Ok(Answered::Node(Some(node))) = session.engine().unwrap().sync(Question::Find {
        test_id: "press".into(),
    }) else {
        panic!("press target is mounted");
    };
    let press = revision
        .nodes
        .iter()
        .find(|item| item.node == node)
        .unwrap();
    Target::new(revision.header.revision, press.node, press.generation)
}

fn press(raw: *mut c_void, shown: &ShownIdentity, target: &Target) {
    let mut queued = false;
    assert!(
        unsafe {
            exact_clock_shown_press(
                raw,
                target,
                (shown as *const ShownIdentity).cast(),
                &mut queued,
            )
        } && queued
    );
}

fn run_press(raw: *mut c_void) {
    let mut ran = false;
    assert!(unsafe { captured::both::run_shown(raw, &mut ran) } && ran);
}

fn mounted_press(source: &str) -> (SelectedSession, Target) {
    let plan = contract::compile(source).unwrap().encode();
    mounted_plan(&plan)
}

fn mounted_plan(plan: &[u8]) -> (SelectedSession, Target) {
    let engine = exact_apple_session::core_engine(
        plan,
        3,
        Box::new(Measured),
        Viewport {
            width: 390.,
            height: 700.,
            font: 17.,
        },
    )
    .unwrap();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let revision = session.take().unwrap();
    let h = revision.header;
    let raw = (&mut session as *mut SelectedSession).cast();
    assert!(unsafe {
        exact_session_acknowledge(
            raw,
            &Acknowledgement::new(h.session, h.revision, h.generation),
        )
    });
    let target = press_target(&mut session, &revision);
    (session, target)
}

#[cfg(not(any(exact_apple_canvas, exact_host_appkit)))]
mod activation {
    use super::*;

    fn module_calls(
        session: &mut SelectedSession,
        activated: bool,
    ) -> Vec<(String, bool, u32, u32)> {
        unsafe extern "C" fn start(
            ctx: *mut c_void,
            _: u64,
            _: u64,
            _: u64,
            _: u64,
            gesture: bool,
            node: u32,
            generation: u32,
            _: *const u8,
            _: usize,
            args: *const u8,
            len: usize,
        ) {
            let calls = &mut *ctx.cast::<Vec<(String, bool, u32, u32)>>();
            let body = std::slice::from_raw_parts(args, len);
            calls.push((
                serde_json::from_slice(body).unwrap_or_default(),
                gesture,
                node,
                generation,
            ));
        }
        unsafe extern "C" fn cancel(_: *mut c_void, _: u64) {}
        let mut calls = Vec::new();
        unsafe {
            exact_apple_session::app_modules::exact_app_modules_take(
                std::ptr::from_mut(session).cast(),
                std::ptr::from_mut(&mut calls).cast(),
                activated,
                start,
                cancel,
            )
        };
        calls
    }

    fn module_plan() -> Vec<u8> {
        probe_plan(
            r#"component App:
  state taps = 0
  mutation automatic as shape bool
  mutation tapped as shape bool
  task clock mount:
    after(5, tick)
  task later mount:
    after(9, tick)
  action tick:
    send automatic = confirm("timer")
  action tap:
    let next = taps + 1
    taps = next
    send tapped = confirm(`press ${next}`)
  view:
    button "Confirm" press=tap testId="press"
"#,
        )
    }

    fn probe_plan(source: &str) -> Vec<u8> {
        use exact_plan::{builder::PlanBuilder, SourcesId};

        let mut plan = PlanBuilder::from_plan(contract::compile(source).unwrap());
        plan.module(
            SourcesId(0),
            ("probe", "local/probe"),
            "confirm",
            true,
            false,
            "",
            "",
            "",
        );
        plan.finish().unwrap().encode()
    }

    #[cfg(exact_native)]
    #[test]
    fn only_a_submit_from_the_shown_native_view_activates_its_call() {
        let plan = probe_plan(
            r#"component App:
  mutation answer as shape bool
  action confirmView:
    send answer = confirm("submit")
  view:
    probe-view submit=confirmView testId="press" width=80 height=40
"#,
        );
        let (mut session, target) = mounted_plan(&plan);
        let engine = &mut session.engine().unwrap().engine;
        let shown = engine.shown_identity();
        let submit = Event::Native {
            target,
            kind: exact_scene::NativeEvent::Submit,
            request: 0,
            value: String::new(),
        };
        let other = Target::new(target.revision, target.node + 1, target.generation);
        assert_eq!(
            engine.dispatch_published_shown(shown, other, submit.clone(), |_, _| true),
            Verdict::Dropped
        );
        assert_eq!(
            engine.post_shown(shown, target.revision, target.generation, submit),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(
            module_calls(&mut session, false),
            [("submit".into(), true, target.node, target.generation)]
        );
    }

    #[test]
    fn only_the_press_activates_its_module_call_whichever_callback_runs_first() {
        let plan = module_plan();
        for wake_first in [true, false] {
            let (mut session, target) = mounted_plan(&plan);
            let clock = fixture_clock(&mut session, 0.);
            let shown = session.engine().unwrap().engine.shown_identity();
            let raw = (&mut session as *mut SelectedSession).cast();
            let arm = deadline(raw, clock.get()).unwrap().0;
            clock.set(8.);
            press(raw, &shown, &target);
            if wake_first {
                // This mutation replaces its outstanding request before either is taken.
                press(raw, &shown, &target);
            }
            clock.set(10.);
            if wake_first {
                let mut ran = false;
                assert!(unsafe { fire(raw, &arm, clock.get(), &mut ran) } && ran);
            } else {
                run_press(raw);
            }
            let last = if wake_first { "press 2" } else { "press 1" };
            assert_eq!(
                module_calls(&mut session, !wake_first),
                [
                    ("timer".into(), false, 0, 0),
                    (last.into(), true, target.node, target.generation)
                ]
            );
            let raw = std::ptr::from_mut(&mut session).cast();
            let next = deadline(raw, clock.get()).unwrap().0;
            let mut ran = false;
            assert!(unsafe { fire(raw, &next, clock.get(), &mut ran) } && ran);
            assert_eq!(
                module_calls(&mut session, false),
                [("timer".into(), false, 0, 0)]
            );
            assert!(module_calls(&mut session, true).is_empty());
        }
    }

    #[test]
    fn a_companion_press_needs_the_published_target() {
        let (mut session, target) = mounted_plan(&module_plan());
        let engine = &mut session.engine().unwrap().engine;
        let shown = engine.shown_identity();
        let event = Event::Press { node: target.node };
        let other = Target::new(target.revision, target.node + 1, target.generation);
        assert_eq!(
            engine.dispatch_published_shown(shown, other, event.clone(), |_, _| true),
            Verdict::Dropped
        );
        assert_eq!(
            engine.dispatch_published_shown(shown, target, event.clone(), |_, _| false),
            Verdict::Dropped
        );
        assert_eq!(
            engine.dispatch_published_shown(shown, target, event.clone(), |_, _| true),
            Verdict::Accepted
        );
        assert_eq!(
            module_calls(&mut session, false),
            [("press 1".into(), true, target.node, target.generation)]
        );

        // A raw post to that same button has no publisher's authority.
        assert!(session.post(event) && session.run());
        assert_eq!(
            module_calls(&mut session, true),
            [("press 2".into(), false, 0, 0)]
        );
    }

    #[test]
    fn layout_can_drain_a_press_before_its_callback() {
        let (mut session, target) = mounted_plan(&module_plan());
        let shown = session.engine().unwrap().engine.shown_identity();
        let raw = (&mut session as *mut SelectedSession).cast();
        press(raw, &shown, &target);
        session.resize(415., 720., 17.).unwrap();
        assert_eq!(
            module_calls(&mut session, false),
            [("press 1".into(), true, target.node, target.generation)]
        );
        assert!(module_calls(&mut session, true).is_empty());
    }

    #[test]
    fn replaying_a_shown_press_cannot_activate_a_module() {
        let (mut session, target) = mounted_plan(&module_plan());
        let engine = &mut session.engine().unwrap().engine;
        engine.shown_identity();
        let recorded = Event::Shown {
            revision: target.revision,
            generation: target.generation,
            input: Box::new(Event::Press { node: target.node }),
        };
        assert_eq!(engine.replay_event(recorded, None), Verdict::Accepted);
        assert_eq!(
            module_calls(&mut session, true),
            [("press 1".into(), false, 0, 0)]
        );
    }
}

fn refused_press(session: &mut SelectedSession, target: Target, captured: bool) -> &str {
    let shown = session.engine().unwrap().engine.shown_identity();
    let raw = (session as *mut SelectedSession).cast();
    press(raw, &shown, &target);
    if captured {
        let mut ran = false;
        assert!(!unsafe { captured::both::run_shown(raw, &mut ran) } && ran);
    } else {
        assert!(!unsafe { exact_session_run(raw) });
    }
    assert!(session.take().is_none());
    std::str::from_utf8(session.error_output()).unwrap()
}

#[test]
fn refused_style_names_the_binding_without_its_value() {
    let (mut session, target) = mounted_press(
        r#"component App:
  state shown = false
  state size = -12345
  action show:
    shown = true
  view:
    column:
      button "Open" press=show testId="press"
      text "Before" line-height="20px" testId="before"
      if shown:
        text "Today" line-height=`${size}px` testId="today"
"#,
    );
    for captured in [true, false] {
        let error = refused_press(&mut session, target, captured);
        assert!(
            error.contains("line-height") && error.contains("today"),
            "{error}"
        );
        assert!(
            !error.contains("12345") && !error.contains("before"),
            "{error}"
        );
    }
}

// Exercise the same exports as the captured host, including catalogue builds.
fn commands(session: &mut SelectedSession, ack: Option<Acknowledgement>) -> Vec<(u32, u32)> {
    use captured::both::{
        exact_session_acknowledge_host_commands, exact_session_take_host_commands,
    };
    unsafe extern "C" fn receive(ctx: *mut c_void, kind: u32, arg: u32) {
        (*ctx.cast::<Vec<(u32, u32)>>()).push((kind, arg));
    }
    let raw = (session as *mut SelectedSession).cast();
    let mut received = Vec::new();
    let ctx = (&mut received as *mut Vec<(u32, u32)>).cast();
    let count = unsafe {
        match ack {
            Some(shown) => exact_session_acknowledge_host_commands(raw, &shown, ctx, Some(receive)),
            None => exact_session_take_host_commands(raw, ctx, Some(receive)),
        }
    };
    assert_eq!(count as usize, received.len());
    received
}

#[test]
fn command_only_editor_press_requests_a_take_without_a_scene_change() {
    let (mut session, target) = mounted_press(
        r#"component App
  action edit
    focus("search")
    blur()
  view
    column
      input id="search" testId="editor" aria-label="Search"
      button press=edit testId="press"
        text "Edit"
"#,
    );
    let raw = (&mut session as *mut SelectedSession).cast();
    let loaded = session.engine().unwrap();
    let Answered::Node(Some(editor)) = loaded
        .sync(Question::Find {
            test_id: "editor".into(),
        })
        .unwrap()
    else {
        panic!("editor is mounted")
    };
    let shown = loaded.engine.shown_identity();
    press(raw, &shown, &target);
    run_press(raw);
    assert!(session.take().is_none());
    assert_eq!(commands(&mut session, None), [(2, editor), (3, 0)]);
    assert!(commands(&mut session, None).is_empty());
}

fn mount_editor() -> (SelectedSession, Acknowledgement) {
    let (mut session, target) = mounted_press(
        r#"component App
  state editing = false
  action edit
    editing = true
    focus("search")
  view
    column
      button press=edit testId="press"
        text "Edit"
      if editing
        input id="search" testId="editor" aria-label="Search"
"#,
    );
    let shown = session.engine().unwrap().engine.shown_identity();
    let raw = (&mut session as *mut SelectedSession).cast();
    press(raw, &shown, &target);
    run_press(raw);
    let h = session.take().unwrap().header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    (session, ack)
}

#[test]
fn refused_editor_revision_discards_focus() {
    let (mut session, ack) = mount_editor();
    let raw = (&mut session as *mut SelectedSession).cast();
    assert!(unsafe { captured::both::exact_session_refuse(raw, &ack) });
    let engine = &mut session.engine().unwrap().engine;
    assert!(engine.take_host_commands().is_empty());
    assert!(engine.take_acknowledged_host_commands(ack).is_empty());
}

#[test]
fn mounted_editor_focus_waits_for_the_matching_acknowledgement() {
    let (mut session, ack) = mount_editor();
    let stale = Acknowledgement::new(ack.session, ack.revision - 1, ack.generation);
    let raw = (&mut session as *mut SelectedSession).cast();
    assert!(unsafe { exact_session_acknowledge(raw, &ack) });
    let loaded = session.engine().unwrap();
    let Answered::Node(Some(editor)) = loaded
        .sync(Question::Find {
            test_id: "editor".into(),
        })
        .unwrap()
    else {
        panic!("new editor is mounted")
    };
    assert!(commands(&mut session, None).is_empty());
    assert!(commands(&mut session, Some(stale)).is_empty());
    assert_eq!(commands(&mut session, Some(ack)), [(2, editor)]);
    assert!(commands(&mut session, Some(ack)).is_empty());
}

fn check_captured_retention(steps: u64, expected: u64, prepare: impl FnOnce(&mut SelectedSession)) {
    let (mut session, target) = mounted_press(COUNTER);
    let raw = (&mut session as *mut SelectedSession).cast();
    let engine = &mut session.engine().unwrap().engine;
    let shown = engine.shown_identity();
    let first = engine.call_turns(0).next().unwrap().index;
    let start = engine.next_turn_index();
    assert_eq!(start, first + 1);
    prepare(&mut session);
    let clock = std::time::Instant::now();
    for _ in 0..steps {
        press(raw, &shown, &target);
        run_press(raw);
    }
    let engine = &session.engine().unwrap().engine;
    let retained: Vec<_> = engine.call_turns(0).map(|turn| turn.index).collect();
    eprintln!(
        "captured {steps} presses: {} records in {:?}",
        retained.len(),
        clock.elapsed()
    );
    assert_eq!(engine.next_turn_index(), start + steps);
    assert_eq!(retained.len() as u64, expected, "turn record retention");
    assert_eq!(retained[0], start + steps - expected);
    assert_eq!(engine.turns(0)[0].index, retained[0]);
}

fn keep_turn_records(session: &mut SelectedSession) {
    unsafe { captured::both::exact_session_keep_turns((session as *mut SelectedSession).cast()) };
}

#[test]
fn captured_session_forgets_finished_turns() {
    for steps in [1_000, 100] {
        check_captured_retention(steps, 1, |_| {});
    }
}

#[test]
fn captured_session_keeps_turns_when_requested() {
    for steps in [100, 1_000] {
        check_captured_retention(steps, steps + 1, keep_turn_records);
    }
}

#[test]
#[should_panic(expected = "turn record retention")]
fn keeping_without_a_reader_exceeds_the_captured_session_bound() {
    check_captured_retention(100, 1, keep_turn_records);
}

#[test]
#[should_panic(expected = "turn record retention")]
fn forgetting_with_a_reader_loses_captured_session_history() {
    check_captured_retention(100, 101, |_| {});
}

#[test]
fn captured_session_forgets_through_inspection_and_fixtures() {
    for steps in [12, 100] {
        check_captured_retention(steps, 1, |session| {
            assert_eq!(
                session
                    .drive(&serde_json::json!({ "inspect": true }))
                    .unwrap()["turns"][0]["index"],
                0
            );
        });
        check_captured_retention(steps, 1, |session| {
            let fixtures = b"[]";
            assert!(unsafe { session.install_fixtures(fixtures.as_ptr(), fixtures.len()) });
        });
    }
}

#[cfg(exact_native)]
fn field_and_press(
    refuse_commit: bool,
) -> (
    SelectedSession,
    ShownIdentity,
    Target,
    Target,
    Acknowledgement,
) {
    let view = "  view\n";
    assert_eq!(BOTH_READERS.matches(view).count(), 1);
    let mut source =
        BOTH_READERS.replacen(view, "  action press\n    edits = edits + 1\n  view\n", 1)
            + "      button press=press testId=\"press\"\n        text \"Press\"\n";
    if refuse_commit {
        let increment = "changes = changes + 1";
        assert_eq!(source.matches(increment).count(), 1);
        source = source.replacen(increment, "changes = 1 / (changes - changes)", 1);
    }
    let (mut session, shown, field, ack) = field_reader_plan(&source, None);
    let engine = session.engine().unwrap();
    let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
        test_id: "press".into(),
    }) else {
        panic!("press target is mounted");
    };
    let target = Target::new(ack.revision, node, field.generation);
    (session, shown, field, target, ack)
}

#[cfg(exact_native)]
fn queue_completion(
    raw: *mut c_void,
    shown: &ShownIdentity,
    field: &Target,
    ack: Acknowledgement,
) -> usize {
    let mut queued = false;
    let mut cursor = 0;
    let text = b"settled";
    assert!(
        unsafe {
            captured::exact_clock_shown_field_completed_with_cursor(
                raw,
                field,
                shown,
                ack.generation,
                1,
                0,
                text.as_ptr(),
                text.len(),
                false,
                &mut queued,
                &mut cursor,
            )
        } && queued
    );
    cursor
}

#[test]
#[cfg(exact_native)]
fn a_field_completion_keeps_its_turn_until_the_verdict_is_read() {
    for presses in [6, 50] {
        check_completion_read(presses, false);
    }
}

#[test]
#[cfg(exact_native)]
#[should_panic(expected = "the completion record must still be readable")]
fn forgetting_while_reading_loses_the_field_verdict() {
    check_completion_read(50, true);
}

#[cfg(exact_native)]
fn check_completion_read(presses: u64, forget_while_reading: bool) {
    let (mut session, shown, field, target, ack) = field_and_press(false);
    let raw = (&mut session as *mut SelectedSession).cast();
    let mut cursor = queue_completion(raw, &shown, &field, ack);
    let start = cursor as u64;
    if forget_while_reading {
        session.finish_reading_turns();
    }
    // Park the queued completion with its captured identity while other input runs.
    let completion = session.engine().unwrap().engine.take_posted().unwrap();
    assert_eq!(completion.len(), 1);
    let clock = std::time::Instant::now();
    for _ in 0..presses {
        press(raw, &shown, &target);
        run_press(raw);
    }
    assert!(session
        .engine()
        .unwrap()
        .engine
        .restore_posted(completion)
        .is_ok());
    run_press(raw);
    press(raw, &shown, &target);
    run_press(raw);
    let mut accepted = false;
    assert!(
        unsafe { captured::exact_clock_shown_field_verdict(raw, 1, &mut cursor, &mut accepted) },
        "the completion record must still be readable"
    );
    assert!(accepted);
    assert_eq!(cursor as u64, start + presses + 1);
    assert_eq!(field_slots(&mut session)[1], r#""settled""#);
    press(raw, &shown, &target);
    run_press(raw);
    assert_eq!(session.engine().unwrap().engine.call_turns(0).count(), 1);
    eprintln!(
        "{} turns before the completion verdict and one after in {:?}",
        presses + 2,
        clock.elapsed()
    );
}

#[test]
#[cfg(exact_native)]
fn a_refused_acknowledgement_ends_the_completion_read() {
    for presses in [12, 100] {
        check_refused_acknowledgement(presses, false);
    }
}

#[test]
#[cfg(exact_native)]
#[should_panic(expected = "a refused acknowledgement must end the read")]
fn reading_after_a_refused_acknowledgement_retains_finished_turns() {
    check_refused_acknowledgement(100, true);
}

#[cfg(exact_native)]
fn check_refused_acknowledgement(presses: usize, keep_reading: bool) {
    let (mut session, shown, field, target, ack) = field_and_press(false);
    let raw = (&mut session as *mut SelectedSession).cast();
    queue_completion(raw, &shown, &field, ack);
    let wrong = Acknowledgement::new(ack.session.wrapping_add(1), ack.revision, ack.generation);
    assert!(!unsafe { exact_session_acknowledge(raw, &wrong) });
    if keep_reading {
        session.read_turns();
    }
    let clock = std::time::Instant::now();
    run_press(raw);
    for _ in 0..presses {
        press(raw, &shown, &target);
        run_press(raw);
    }
    let count = session.engine().unwrap().engine.call_turns(0).count();
    eprintln!(
        "refused acknowledgement and {} turns: {count} records in {:?}",
        presses + 1,
        clock.elapsed()
    );
    assert_eq!(count, 1, "a refused acknowledgement must end the read");
}

#[test]
#[cfg(exact_native)]
fn a_field_completion_reports_an_aborted_commit_and_ends_the_read() {
    let (mut session, shown, field, target, ack) = field_and_press(true);
    let raw = (&mut session as *mut SelectedSession).cast();
    let mut cursor = queue_completion(raw, &shown, &field, ack);
    let mut ran = false;
    assert!(!unsafe { captured::both::run_shown(raw, &mut ran) } && ran);
    assert_eq!(
        session.error_output(),
        b"turn CommitRefused; inspect the engine record"
    );
    let mut accepted = true;
    assert!(unsafe {
        captured::exact_clock_shown_field_verdict(raw, 1, &mut cursor, &mut accepted)
    });
    assert!(!accepted);
    assert_eq!(field_slots(&mut session)[1], r#""""#);
    press(raw, &shown, &target);
    run_press(raw);
    assert_eq!(session.engine().unwrap().engine.call_turns(0).count(), 1);
}

#[test]
#[cfg(exact_native)]
fn keeping_survives_a_field_verdict_and_a_refused_acknowledgement() {
    let (mut session, shown, field, target, ack) = field_and_press(false);
    let raw = (&mut session as *mut SelectedSession).cast();
    unsafe { captured::both::exact_session_keep_turns(raw) };
    let first = session.engine().unwrap().engine.next_turn_index();
    let mut cursor = queue_completion(raw, &shown, &field, ack);
    run_press(raw);
    let mut accepted = false;
    assert!(unsafe {
        captured::exact_clock_shown_field_verdict(raw, 1, &mut cursor, &mut accepted)
    });
    assert!(accepted);
    queue_completion(raw, &shown, &field, ack);
    let wrong = Acknowledgement::new(ack.session, ack.revision.wrapping_add(1), ack.generation);
    assert!(!unsafe { exact_session_acknowledge(raw, &wrong) });
    run_press(raw);
    press(raw, &shown, &target);
    run_press(raw);
    let turns = session.engine().unwrap().turns(0);
    assert_eq!(turns.len() as u64, first + 3);
    assert_eq!(turns[0].index, 0);
}

#[test]
fn a_refused_arm_reports_the_interval_and_keeps_the_live_deadline() {
    let source = r#"component App:
  state delay = 250
  action invalid:
    delay = 1.5
  action stop:
    delay = 0
  task retry when delay > 0 key=delay:
    after(delay, stop)
  view:
    button "Fraction" press=invalid testId="press"
"#;
    for captured in [true, false] {
        let (mut session, target) = mounted_press(source);
        let clock = fixture_clock(&mut session, 100.);
        let raw = (&mut session as *mut SelectedSession).cast();
        let before = deadline(raw, clock.get()).unwrap().0;
        let error = refused_press(&mut session, target, captured);
        assert!(
            error.contains("TaskInterval") && error.contains("whole"),
            "{error}"
        );

        // Recording a refused turn retires the wake token. The deadline stays put.
        let raw = (&mut session as *mut SelectedSession).cast();
        let after = deadline(raw, clock.get()).unwrap().0;
        assert_eq!(after.time.at_ms, before.time.at_ms);
        assert_eq!(after.time.at_ms, 250.);
        clock.set(after.time.at_ms);
        let mut ran = false;
        assert!(unsafe { fire(raw, &before, clock.get(), &mut ran) } && !ran);
        assert!(unsafe { fire(raw, &after, clock.get(), &mut ran) } && ran);
        assert!(deadline(raw, clock.get()).is_none());
    }
}
