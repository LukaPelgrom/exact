use super::*;
use crate::failure_tests::{Host, Op};
use exact_engine_api::{Engine, Event};
use exact_scene::NativeEvent::{HistorySwipe, Wheel};

#[test]
fn history_steps_once_after_reporting_and_rechecks_the_presented_visit() {
    let source = r#"routes nav:
  home "/"
  page "/page"
  other "/other"
component App:
  state count = 0
  state ways = "back forward"
  action navigate(url: string):
    nav = go(nav, url)
  action swipe(e: HistorySwipeEvent):
    if e.phase == "ended":
      count = count + 1
  action turn(e: WheelEvent):
    if e.momentum && e.phase == "changed":
      ways = "none"
  view:
    main navigationKey="root" navigationHistory=ways navigate=navigate historyswipe=swipe wheel=turn testId="root":
      text `${count} ${ways}`
"#;
    let plan = contract::compile(source).unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    let root = host.node("root");
    let offer = |h: &Host| h.scene.row::<exact_scene::PointerTarget>(root).unwrap().0;
    assert_eq!(offer(&host).history, 0);
    let mut writes = vec![];
    for page in ["/page", "/other"] {
        assert_eq!(host.engine.go(page, &mut writes), Verdict::Accepted);
        host.apply(&Op::Present);
    }
    let post = |h: &mut Host, kind, value: &str| {
        let target = Target::new(
            h.scene.header.revision,
            root,
            h.scene.item(root).unwrap().node.generation,
        );
        let request = offer(h).history_visit;
        assert_eq!(
            h.engine.post(Event::Native {
                target,
                kind,
                request,
                value: value.into()
            }),
            Verdict::Queued
        );
        h.engine.run()
    };
    assert_eq!(offer(&host).history, BACK);
    for phase in ["began", "cancelled", "began", "changed", "ended"] {
        assert_eq!(
            post(&mut host, HistorySwipe, &format!("8,9,0.3,{phase},back")),
            Verdict::Accepted
        );
    }
    assert_eq!(host.engine.url(), "/page");
    assert_eq!(
        post(&mut host, HistorySwipe, "8,9,0.3,ended,back"),
        Verdict::Dropped
    );
    host.apply(&Op::Present);
    assert_eq!(offer(&host).history, BACK | FORWARD);
    for phase in ["began", "ended"] {
        assert_eq!(
            post(&mut host, HistorySwipe, &format!("8,9,0.3,{phase},forward")),
            Verdict::Accepted
        );
    }
    assert_eq!(host.engine.url(), "/other");
    host.apply(&Op::Present);
    assert_eq!(offer(&host).history, BACK);
    assert_eq!(
        post(&mut host, Wheel, "1,2,3,4,0,0,changed,1"),
        Verdict::Accepted
    );
    host.apply(&Op::Present);
    assert_eq!(offer(&host).history, 0);
    assert_eq!(
        post(&mut host, HistorySwipe, "8,9,0,began,back"),
        Verdict::Dropped
    );
}

#[test]
fn nearest_forward_survives_replacement_but_not_a_new_branch_or_tab() {
    let stack = |ids: &[u64]| History {
        stack: ids.iter().map(|&id| (id, format!("/{id}"))).collect(),
        ahead: vec![],
        active: None,
    };
    let mut popped = stack(&[1]);
    popped.follow(stack(&[1, 2, 3]));
    assert_eq!(popped.ahead, ["/3", "/2"]);
    let mut replaced = stack(&[1]);
    replaced.stack[0].1 = "/new".into();
    replaced.follow(popped);
    let mut forward = stack(&[1, 2]);
    forward.follow(replaced);
    assert_eq!(forward.ahead, ["/3"]);
    for ids in [&[1, 2, 4][..], &[5][..]] {
        let mut next = stack(ids);
        let mut before = stack(&[1, 2]);
        before.ahead = forward.ahead.clone();
        next.follow(before);
        assert!(next.ahead.is_empty());
    }
}

#[test]
fn wheel_preserves_phases_units_modifiers_and_momentum() {
    use super::super::{gesture_commit::parse_core_gesture_commit, native_kind};

    assert_eq!(native_kind(Wheel), Some(EventKind::Wheel));
    for phase in ["began", "changed", "ended", "cancelled"] {
        for momentum in [0, 1] {
            assert_eq!(
                parse_core_gesture_commit(Wheel, &format!("1,2,-3.5,4,0,9,{phase},{momentum}")),
                Some(vec![Value::record(vec![
                    Value::Number(1.),
                    Value::Number(2.),
                    Value::Number(-3.5),
                    Value::Number(4.),
                    Value::Number(0.),
                    Value::Bool(true),
                    Value::Bool(false),
                    Value::Bool(false),
                    Value::Bool(true),
                    Value::str(phase),
                    Value::Bool(momentum == 1),
                ])])
            );
        }
    }
    assert!(wheel_record("1,2,0,-1,1,0,changed,0").is_some());
    assert_eq!(
        swipe_record(&HistorySwipePayload::parse("8,9,0.25,ended,forward").unwrap()),
        Value::record(vec![
            Value::str("ended"),
            Value::str("forward"),
            Value::Number(0.25),
            Value::Number(8.),
            Value::Number(9.)
        ])
    );
}

#[test]
fn rejects_invalid_samples_before_action_dispatch() {
    for value in [
        "1,2,NaN,4,0,0,changed,0",
        "1,2,3,4,0,16,changed,0",
        "1,2,3,4,0,0,unknown,0",
        "1,2,3,4,0,0,ended,2",
        "1,2,3,4,2,0,changed,0",
    ] {
        assert!(wheel_record(value).is_none(), "{value}");
    }
    for value in [
        "0,0,1.1,ended,back",
        "0,0,1e90,cancelled,back",
        "0,0,0,began,left",
        "0,0,0,ended,back,back",
    ] {
        assert!(HistorySwipePayload::parse(value).is_none(), "{value}");
    }
}

fn mounted(source: &str) -> (Host, Target, u64) {
    let plan = contract::compile(source).unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    assert_eq!(host.engine.go("/page", &mut vec![]), Verdict::Accepted);
    host.apply(&Op::Present);
    let (target, visit) = swipe_target(&mut host);
    (host, target, visit)
}

fn swipe_target(host: &mut Host) -> (Target, u64) {
    let node = host.node("root");
    let target = Target::new(
        host.scene.header.revision,
        node,
        host.scene.item(node).unwrap().node.generation,
    );
    let visit = host
        .scene
        .row::<exact_scene::PointerTarget>(node)
        .unwrap()
        .0
        .history_visit;
    (target, visit)
}

const SWIPE: &str = r#"routes nav:
  home "/"
  page "/page"
component App:
  state count = 0
  state bad = "/page?a=1&a=2"
  action navigate(url: string):
    nav = go(nav, url)
  action swipe(e: HistorySwipeEvent):
    if e.phase == "ended":
      count = count + 1
  view:
    main navigationKey="root" navigate=navigate historyswipe=swipe testId="root":
      text `${count}`
"#;

fn refused(source: &str) {
    let (mut host, target, visit) = mounted(source);
    let mut writes = Vec::new();
    let mut post = |phase| {
        host.engine
            .history_swipe(target, visit, &format!("1,2,0.4,{phase},back"), &mut writes)
    };
    assert_eq!(post("began"), Verdict::Accepted);
    assert_eq!(post("ended"), Verdict::CommitRefused);
    assert_eq!(post("cancelled"), Verdict::Accepted);
    assert_eq!(post("began"), Verdict::Accepted);
    assert!(writes.is_empty(), "{writes:?}");
    assert_eq!(host.engine.url(), "/page");
}

#[test]
fn a_release_that_navigates_owns_the_step() {
    let source = SWIPE
        .replace("component App:", "  other \"/other\"\ncomponent App:")
        .replace("count = count + 1", r#"nav = go(nav, "/other")"#);
    let (mut host, target, visit) = mounted(&source);
    for phase in ["began", "ended"] {
        let sample = format!("1,2,0.4,{phase},back");
        assert_eq!(
            host.engine
                .history_swipe(target, visit, &sample, &mut vec![]),
            Verdict::Accepted
        );
    }
    assert_eq!(host.engine.url(), "/other");
}

#[test]
fn refused_swipe_does_not_navigate() {
    refused(&SWIPE.replace("count = count + 1", "nav = go(nav, bad)"));
}

#[test]
fn refused_navigation_does_not_commit_the_swipe() {
    refused(&SWIPE.replace("go(nav, url)", "go(nav, bad)"));
}

#[test]
fn explicit_none_with_a_navigate_handler_offers_no_history() {
    let (host, target, _) = mounted(&SWIPE.replace("main ", "main navigationHistory=\"none\" "));
    assert_eq!(
        host.scene
            .row::<exact_scene::PointerTarget>(target.node)
            .unwrap()
            .0
            .history,
        0
    );
}

#[test]
fn consumed_wheel_leaves_no_commands_on_plain_text() {
    let (mut host, target, visit) = mounted(
        r#"routes nav:
  home "/"
  page "/page"
component App:
  action turn(e: WheelEvent):
    preventDefault()
  view:
    text "turn" wheel=turn testId="root"
"#,
    );
    assert_eq!(
        host.scene
            .row::<exact_scene::PointerTarget>(target.node)
            .unwrap()
            .0
            .wheel,
        2
    );
    let earlier = vec![("preventDefault".into(), vec![]), ("other".into(), vec![])];
    host.engine
        .session
        .as_mut()
        .unwrap()
        .restore_commands(earlier.clone());
    for _ in 0..32 {
        assert_eq!(
            host.engine.post(Event::Native {
                target,
                kind: Wheel,
                request: visit,
                value: "1,2,3,4,0,0,changed,0".into()
            }),
            Verdict::Queued
        );
        assert_eq!(host.engine.run(), Verdict::Accepted);
    }
    assert_eq!(host.engine.session.as_ref().unwrap().commands(), earlier);
}

#[test]
fn refused_begin_cannot_authorize_a_release() {
    let source = SWIPE
        .replace("ended", "began")
        .replace("count = count + 1", "nav = go(nav, bad)");
    let (mut host, target, visit) = mounted(&source);
    let mut writes = vec![];
    for (phase, expected) in [
        ("began", Verdict::CommitRefused),
        ("ended", Verdict::Dropped),
    ] {
        assert_eq!(
            host.engine
                .history_swipe(target, visit, &format!("1,2,0.4,{phase},back"), &mut writes),
            expected
        );
    }
    assert_eq!(host.engine.url(), "/page");
    assert!(writes.is_empty());
}

#[test]
fn refused_replacement_cannot_release_back() {
    refused_replacement("back", "/page", "/");
}

#[test]
fn refused_replacement_cannot_release_forward() {
    refused_replacement("forward", "/", "/page");
}

fn refused_replacement(direction: &str, start: &str, destination: &str) {
    let source = SWIPE.replace(
        "count = count + 1",
        "count = count + 1\n    if e.amount == 0.5:\n      nav = go(nav, bad)",
    );
    let (mut host, _, _) = mounted(&source);
    if direction == "forward" {
        assert_eq!(host.engine.back(&mut vec![]), Verdict::Accepted);
        host.apply(&Op::Present);
    }
    let (target, visit) = swipe_target(&mut host);
    let mut writes = vec![];
    for (phase, amount, expected) in [
        ("began", 0.0, Verdict::Accepted),
        ("ended", 0.5, Verdict::CommitRefused),
        ("began", 0.5, Verdict::CommitRefused),
        ("ended", 0.8, Verdict::Dropped),
        ("changed", 0.2, Verdict::Dropped),
        ("cancelled", 0.0, Verdict::Dropped),
        ("began", 0.0, Verdict::Accepted),
    ] {
        let value = format!("1,2,{amount},{phase},{direction}");
        let result = host
            .engine
            .history_swipe(target, visit, &value, &mut writes);
        assert_eq!(
            (result, host.engine.url().as_str(), writes.len()),
            (expected, start, 0),
            "{value}"
        );
    }
    let end = format!("1,2,0.8,ended,{direction}");
    assert_eq!(
        host.engine.history_swipe(target, visit, &end, &mut writes),
        Verdict::Accepted
    );
    assert_eq!(host.engine.url(), destination);
    assert_eq!(writes.len(), 2);
    assert!(writes.iter().any(|w| w.slot == "count" && w.value == "1"));
}

#[test]
fn a_retired_target_cannot_end_a_fresh_tracker() {
    let (mut host, target, visit) = mounted(SWIPE);
    let mut stale = target;
    stale.generation += 1;
    let mut writes = vec![];
    for (node, phase, expected) in [
        (target, "began", Verdict::Accepted),
        (stale, "cancelled", Verdict::Dropped),
        (target, "began", Verdict::Accepted),
        (stale, "began", Verdict::Dropped),
        (stale, "ended", Verdict::Dropped),
        (target, "cancelled", Verdict::Accepted),
    ] {
        assert_eq!(
            host.engine
                .history_swipe(node, visit, &format!("1,2,0.4,{phase},back"), &mut writes),
            expected
        );
    }
    assert_eq!(host.engine.url(), "/page");
    assert!(writes.is_empty());
}

#[test]
fn navigation_reads_the_report_before_the_shared_commit() {
    let source = SWIPE.replace(
        "nav = go(nav, url)",
        "if count == 1:\n      nav = go(nav, url)",
    );
    let (mut host, target, visit) = mounted(&source);
    let mut writes = vec![];
    for phase in ["began", "ended"] {
        assert_eq!(
            host.engine
                .history_swipe(target, visit, &format!("1,2,0.4,{phase},back"), &mut writes),
            Verdict::Accepted
        );
    }
    assert_eq!(host.engine.url(), "/");
    assert_eq!(writes.len(), 2);
}

#[test]
fn publishing_an_inert_root_retires_the_tracker_without_a_terminal() {
    let source = SWIPE
        .replace("ended", "began")
        .replace("main ", "main inert=(count == 1) ");
    let (mut host, target, visit) = mounted(&source);
    assert_eq!(
        host.engine
            .history_swipe(target, visit, "1,2,0.2,began,back", &mut vec![]),
        Verdict::Accepted
    );
    host.apply(&Op::Present);
    assert!(host.scene.inert(target.node));
    assert!(host
        .engine
        .view
        .entries
        .history
        .as_ref()
        .unwrap()
        .active
        .is_none());
}

const STACK: &str = r#"routes nav:
  home "/"
  page "/page"
  other "/other"
component App:
  state editing = true
  state count = 0
  state ways = "back forward"
  action toggle:
    editing = !editing
  action append:
    nav = push(nav, "/page")
  action confirm:
    count = count + 10
  action navigate(url: string):
    nav = go(nav, url)
  action swipe(e: HistorySwipeEvent):
    if e.phase == "ended":
      count = count + 1
  view:
    main navigationKey="root" navigationBack="back" navigate=navigate historyswipe=swipe testId="root":
      button "Toggle" press=toggle testId="toggle"
      button "Append" press=append testId="append"
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          button "Confirm" id="back" disabled=editing press=confirm
          text `${count} ${ways}`
"#;

fn send_swipe(host: &mut Host, direction: &str) -> Vec<Write> {
    let (target, visit) = swipe_target(host);
    let mut writes = vec![];
    for phase in ["began", "ended"] {
        let sample = format!("1,2,0.4,{phase},{direction}");
        assert_eq!(
            host.engine
                .history_swipe(target, visit, &sample, &mut writes),
            Verdict::Accepted
        );
    }
    writes
}

fn swipe(host: &mut Host, direction: &str) -> Vec<Write> {
    let writes = send_swipe(host, direction);
    host.apply(&Op::Present);
    writes
}

#[test]
fn swipe_back_checks_the_named_guard_before_navigate() {
    let (mut host, target, visit) = mounted(STACK);
    assert_eq!(
        host.scene
            .row::<exact_scene::PointerTarget>(target.node)
            .unwrap()
            .0
            .history,
        0
    );
    assert_eq!(
        host.engine
            .history_swipe(target, visit, "1,2,0.4,began,back", &mut vec![]),
        Verdict::Dropped
    );
    host.apply(&Op::Press("toggle"));
    host.apply(&Op::Present);
    let writes = swipe(&mut host, "back");
    assert_eq!(host.engine.url(), "/page");
    assert!(
        writes.iter().any(|w| w.slot == "count" && w.value == "11"),
        "{writes:?}"
    );
    let (mut unguarded, _, _) = mounted(&STACK.replace("navigationBack=\"back\"", ""));
    swipe(&mut unguarded, "back");
    assert_eq!(unguarded.engine.url(), "/");
}

#[test]
fn swipe_back_opens_the_named_dialog_instead_of_navigating() {
    use exact_engine_api::{DialogAction, DialogCommands};
    let source = STACK.replace(
        "disabled=editing press=confirm",
        r#"commandfor="discard" command="show-modal" disabled=(count == 2)
          dialog id="discard" testId=e.name:
            text "Discard?""#,
    );
    for (report, url) in [
        ("count = 1", "/page"),
        (r#"nav = push(nav, "/other")"#, "/other"),
        (r#"nav = replace(nav, "/page#details")"#, "/page#details"),
        ("count = 2", "/page"),
    ] {
        let plan =
            contract::compile(&source.replace("count = count + 1\n", &format!("{report}\n")))
                .unwrap();
        let mut host = Host::new(&plan);
        assert!(host.engine.select_dialog_commands().unwrap());
        host.engine.open("/").unwrap();
        host.apply(&Op::Present);
        assert_eq!(host.engine.go("/page", &mut vec![]), Verdict::Accepted);
        host.apply(&Op::Present);
        let (target, _) = swipe_target(&mut host);
        assert_eq!(
            host.scene
                .row::<exact_scene::PointerTarget>(target.node)
                .unwrap()
                .0
                .history,
            BACK
        );
        let writes = send_swipe(&mut host, "back");
        assert_eq!(host.engine.url(), url);
        assert_eq!(writes.len(), 1);
        if url == "/page#details" {
            // The fragment changes no rows. Only a stray prompt would publish.
            assert!(host.engine.take_revision().unwrap().is_none());
            continue;
        }
        assert!(host.apply(&Op::Take).starts_with("taken"));
        let commands = host.engine.acknowledge_dialogs(host.last.unwrap()).unwrap();
        if report == "count = 1" {
            assert_eq!(commands.len(), 1);
            assert_eq!(commands[0].target, host.node("page"));
            assert_eq!(commands[0].action, DialogAction::ShowModal);
        } else {
            assert!(commands.is_empty(), "{report}: {commands:?}");
        }
        assert!(host.engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn disabling_back_during_tracking_blocks_release_and_replay() {
    let source = STACK.replace("state editing = true", "state editing = false");
    let (mut host, target, visit) = mounted(&source);
    let mut writes = vec![];
    assert_eq!(
        host.engine
            .history_swipe(target, visit, "1,2,0.4,began,back", &mut writes),
        Verdict::Accepted
    );
    for _ in 0..2 {
        host.apply(&Op::Press("toggle"));
        host.apply(&Op::Present);
        let (target, visit) = swipe_target(&mut host);
        assert_eq!(
            host.engine
                .history_swipe(target, visit, "1,2,0.4,ended,back", &mut writes),
            Verdict::Dropped
        );
        assert_eq!(host.engine.url(), "/page");
        assert!(writes.is_empty());
    }
}

#[test]
fn command_back_obeys_live_policy_without_a_swipe_listener() {
    for word in ["none", "forward"] {
        let source = STACK
            .replace(
                "navigationBack=\"back\" navigate=navigate historyswipe=swipe",
                "navigationHistory=ways",
            )
            .replace(
                "editing = !editing",
                &format!("ways = ways == \"back forward\" ? \"{word}\" : \"back\""),
            );
        let mut host = Host::new(&contract::compile(&source).unwrap());
        host.engine.open("/").unwrap();
        host.apply(&Op::Present);
        assert_eq!(host.engine.go("/page", &mut vec![]), Verdict::Accepted);
        host.apply(&Op::Present);
        let withheld = |host: &Host| {
            let entries = host.scene.entries();
            assert_eq!(entries.len(), 2);
            entries[0].0.back_withheld
        };
        assert_eq!(withheld(&host), 0);
        host.apply(&Op::Press("toggle"));
        host.apply(&Op::Present);
        assert_eq!(withheld(&host), 1);
        host.apply(&Op::Back);
        assert_eq!(host.engine.url(), "/page", "{word}");
        host.apply(&Op::Press("toggle"));
        host.apply(&Op::Present);
        assert_eq!(withheld(&host), 0);
        host.apply(&Op::Back);
        assert_eq!(host.engine.url(), "/");
    }
}

#[test]
fn implicit_forward_replays_a_repeated_url_on_the_same_stack() {
    let source = STACK.replace("navigationBack=\"back\" navigate=navigate ", "");
    let (mut host, _, _) = mounted(&source);
    assert_eq!(host.engine.go("/other", &mut vec![]), Verdict::Accepted);
    host.apply(&Op::Present);
    host.apply(&Op::Press("append"));
    host.apply(&Op::Present);
    let visits = |host: &Host| {
        host.scene
            .entries()
            .iter()
            .map(|e| e.1.clone())
            .collect::<Vec<_>>()
    };
    let expected = ["/", "/page", "/other", "/page"];
    assert_eq!(visits(&host), expected);
    swipe(&mut host, "back");
    assert_eq!(visits(&host), &expected[..3]);
    swipe(&mut host, "forward");
    assert_eq!(visits(&host), expected);
    let (target, _) = swipe_target(&mut host);
    assert_eq!(
        host.scene
            .row::<exact_scene::PointerTarget>(target.node)
            .unwrap()
            .0
            .history,
        BACK
    );
    swipe(&mut host, "back");
    assert_eq!(host.engine.url(), "/other");
}

#[test]
fn component_wheel_policies_follow_each_action_binding() {
    let source = r#"component App:
  state count = 0
  action veto:
    preventDefault()
  action observe:
    count = count + 1
  view:
    column:
      Pad(name="first", turn=veto)
      Pad(name="second", turn=observe)
      text "Direct" testId="direct" wheel=veto
      Wrapper(name="forwarded", turn=veto)
      Wrapper(name="passive", turn=observe)

component Wrapper(name: string, turn: action()):
  view:
    column:
      Pad(name=name, turn=turn)

component Pad(name: string, turn: action()):
  view:
    text "Scroll" testId=name wheel=turn
"#;
    let mut host =
        Host::new(&contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap());
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    for (name, expected) in [
        ("first", 2),
        ("second", 1),
        ("direct", 2),
        ("forwarded", 2),
        ("passive", 1),
    ] {
        let node = host.node(name);
        assert_eq!(
            host.scene
                .row::<exact_scene::PointerTarget>(node)
                .unwrap()
                .0
                .wheel,
            expected,
            "{name}"
        );
    }
}

#[test]
fn replaying_forward_releases_the_burst_and_keeps_the_next_visit() {
    let mut history = History {
        stack: vec![(1, "/".into())],
        ahead: (1..=128).rev().map(|i| format!("/{i}")).collect(),
        active: None,
    };
    for i in 1..128 {
        let mut stack = history.stack.clone();
        stack.push((i + 1, format!("/{i}")));
        let mut next = History {
            stack,
            ahead: Vec::new(),
            active: None,
        };
        next.follow(history);
        history = next;
    }
    assert_eq!(history.ahead, ["/128"]);
    assert!(history.ahead.capacity() <= 64);
}
