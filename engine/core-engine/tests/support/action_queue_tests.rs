//! Drain every admitted burst. The argument identifies its place in the queue even when
//! a reader refuses its predecessor or publication waits for an acknowledgement.
use super::*;
use crate::failure_tests::Op;
use crate::kept_tests::booted;
use exact_engine_api::Verdict::{
    Accepted, Cancelled, CommitRefused, Consumed, Delayed, Dropped, QueueFull, Queued, ReplyRefused,
};
use std::{cell::Cell, rc::Rc};

fn post_press(h: &mut Host, name: &str) {
    let node = h.node(name);
    assert_eq!(h.engine.post(Event::Press { node }), Queued);
}

fn press(h: &mut Host, name: &str) -> Verdict {
    post_press(h, name);
    h.engine.run()
}

#[test]
fn seeded_response_stream_spends_its_http_ticket_only_at_the_end() {
    use crate::stream::{Profile, Record, ResponseStream};
    let plan = contract::compile(
        r#"type Chunk = { content: string }
source ask(question: string, live: bool) -> Chunk:
  url "http://127.0.0.1:11434/api/chat"
  method "POST"
  body json
component App:
  mutation response as shape Chunk
  state reading = false
  state textSoFar = ""
  action submit:
    reading = true
    send response = ask("Why?",true)
  action opened:
    textSoFar = "Start "
  action append(part: Chunk):
    textSoFar = textSoFar + part.content
  action stop:
    reading = false
  view:
    column:
      button "Ask" press=submit testId="ask"
      button "Stop" press=stop testId="stop"
      text textSoFar
"#,
    )
    .unwrap();
    let mut h = booted(&plan);
    assert_eq!(press(&mut h, "ask"), Accepted);
    let profile =
        Profile::bind(&h.engine.plan, "ask", "reading", "live", "opened", "append").unwrap();
    let (work, lease) = h.engine.take_stream_work(&profile);
    let [work] = work.try_into().ok().expect("one POST");
    let mut lease = lease.unwrap();
    assert!(h.engine.take_stream_work(&profile).1.is_none());
    let part = br#"{"content":"one"}"#;
    let open =
        |h: &mut Host, lease: &mut ResponseStream| h.engine.deliver_record(lease, 0, Record::Open);
    let mut other = booted(&plan);
    assert_ne!(open(&mut other, &mut lease), Accepted);
    assert_eq!(open(&mut h, &mut lease), Accepted);
    assert_eq!(open(&mut h, &mut lease), Dropped);
    let emit = |h: &mut Host, s: &mut ResponseStream, i, bytes: &[u8]| {
        h.engine.deliver_record(s, i, Record::Json(bytes))
    };
    assert_eq!(emit(&mut h, &mut lease, 2, part), Dropped);
    assert_eq!(emit(&mut h, &mut lease, 1, part), Accepted);
    assert!(
        h.engine.accepts_reply(&work.capability),
        "first record spent the ticket"
    );
    assert_eq!(emit(&mut h, &mut lease, 1, part), Dropped);
    assert_eq!(
        emit(&mut h, &mut lease, 2, br#"{"content":" two"}"#),
        Accepted
    );
    assert_eq!(
        checks::slot_value(&h.engine, |name| name == "textSoFar"),
        Some(&Value::str("Start one two"))
    );
    assert_eq!(
        h.engine.deliver(&work.capability, response(part.to_vec())),
        Accepted
    );
    assert_eq!(emit(&mut h, &mut lease, 3, part), Consumed);
    let open_stream = |h: &mut Host| {
        settle(h).unwrap();
        assert_eq!(press(h, "ask"), Accepted);
        let (work, lease) = h.engine.take_stream_work(&profile);
        let mut lease = lease.unwrap();
        assert_eq!(open(h, &mut lease), Accepted);
        (work, lease)
    };
    let (work, mut failed) = open_stream(&mut h);
    assert_eq!(emit(&mut h, &mut failed, 1, b"{}"), ReplyRefused);
    assert!(!h.engine.stream_active(&failed));
    assert_eq!(emit(&mut h, &mut failed, 1, part), Cancelled);
    let invalid = Reply::Failed {
        kind: exact_engine_api::FailureKind::Decode,
        message: "invalid record".into(),
    };
    assert_eq!(h.engine.deliver(&work[0].capability, invalid), Accepted);
    let (_, mut next) = open_stream(&mut h);
    settle(&mut h).unwrap();
    assert_eq!(press(&mut h, "stop"), Accepted);
    assert_eq!(emit(&mut h, &mut next, 1, part), Cancelled);
}

fn refusal(h: &Host, turn: u64) -> String {
    h.engine
        .action_refusal(turn)
        .unwrap()
        .message(&h.engine.plan)
}

fn start_clock(h: &mut Host) -> Rc<Cell<f64>> {
    let clock = Rc::new(Cell::new(3.));
    let sample = clock.clone();
    assert_eq!(
        h.engine.live_clock(Box::new(move || sample.get())),
        Accepted
    );
    clock
}

fn burst(seed: u64, queue: bool, follow: &str, full: bool) -> Result<(), String> {
    let mut rng = Rng(seed);
    let source = fixture::source(if queue { "queue" } else { "parallel" }, follow);
    let plan = fixture::compile(&source);
    let mut h = booted(&plan);
    let clock = start_clock(&mut h);
    let feed = |h: &mut Host| {
        let [feed] = h.engine.take_calls().try_into().ok().expect("one feed");
        feed
    };
    let initial = feed(&mut h);
    assert_eq!(h.engine.deliver(&initial.capability, value(3.)), Accepted);
    assert_eq!(press(&mut h, "refresh"), Accepted);
    assert_eq!(feed(&mut h).target, "feed");
    assert_eq!(press(&mut h, "invalid"), Accepted);
    assert!(h.engine.take_work().is_empty(), "invalid header escaped");
    let capacity = if queue { 65 } else { 64 };
    let count = if full { capacity } else { 2 + rng.below(6) };
    for i in 0..count {
        assert_eq!(
            press(&mut h, if i == 0 { "sender" } else { "ask" }),
            Accepted
        );
    }
    let mut live = h.engine.take_calls();
    assert_eq!(live.len(), if queue { 1 } else { count });
    if full {
        let before = action_image(&h);
        assert_eq!(press(&mut h, "ask"), CommitRefused);
        assert_eq!(differ(&before, &action_image(&h)), None);
        let s = h.engine.session.as_ref().unwrap();
        assert_eq!(s.queued(0), count - live.len());
        assert!(s.due().is_none());
        assert!(h.engine.take_calls().is_empty());
    }
    assert_eq!(press(&mut h, "assign"), Accepted);
    assert!(h.apply(&Op::Take).starts_with("taken"));
    let mut done = BTreeSet::new();
    let mut latest = None;
    for i in 0..count {
        let call = live.remove(rng.below(live.len()));
        let Value::List(args) = Value::from_bytes(&call.args).unwrap() else {
            panic!("arguments")
        };
        let Value::Number(id) = args[0] else {
            panic!("number")
        };
        let id = id as usize;
        assert!(id < count && done.insert(id));
        if queue {
            assert_eq!(id, i);
        }
        let current = latest.is_none_or(|n| id > n);
        if current {
            latest = Some(id);
        }
        // Both refusal paths occur even in a short run. Later outcomes and clock
        // distances vary with the seed, as does delivery order in parallel mode.
        let outcome = if i == 0 {
            usize::from(seed % 3 == 0)
        } else if i == 1 {
            usize::from(seed % 3 != 0)
        } else {
            rng.below(3)
        };
        let reply = match outcome {
            0 => value(0.5),
            1 => value((1 + rng.below(12)) as f64),
            _ => Reply::Called(Err(CallFailure::new(
                CallFailureKind::Unavailable,
                String::new(),
            ))),
        };
        let reader_refuses = current && outcome == 0;
        let succeeds = outcome != 2 && !reader_refuses;
        let continuation_refuses = succeeds && follow.contains("1 /");
        let expected = if reader_refuses || continuation_refuses {
            CommitRefused
        } else {
            Accepted
        };
        clock.set(clock.get() + 1. + rng.below(50) as f64);
        if i == seed as usize % count {
            let s = h.engine.session.as_mut().unwrap();
            s.limits().outcome_records = s.core().outcomes().len();
            let before = action_image(&h);
            assert_eq!(h.engine.deliver(&call.capability, reply.clone()), QueueFull);
            assert_eq!(differ(&before, &action_image(&h)), None);
            h.engine.session.as_mut().unwrap().limits().outcome_records = usize::MAX;
        }
        let verdict = h.engine.deliver(&call.capability, reply);
        let s = h.engine.session.as_ref().unwrap();
        let now = s.now();
        let deadline = h.engine.deadline();
        let mut calls = h.engine.take_calls();
        let refreshes = calls.iter().filter(|w| w.target == "feed").count();
        let mut http = h.engine.take_work();
        let sends = usize::from(succeeds && follow.contains("send"));
        if http.len() != sends {
            return Err(format!(
                "reply {i}: {} continuation sends, expected {sends}",
                http.len()
            ));
        }
        if let Some(work) = http.pop() {
            assert_eq!(work.target, "other");
        }
        // One successful answer refreshes; a failed writer refreshes only when it is last.
        assert_eq!(
            refreshes,
            usize::from(outcome == 1 || (!current && outcome == 0) || i + 1 == count)
        );
        calls.retain(|w| w.target == "answer");
        let next = usize::from(queue && i + 1 < count);
        if verdict != expected
            || now != clock.get()
            || deadline.is_some_and(|d| d.at_ms > d.now_ms)
            || (!continuation_refuses && calls.len() != next)
        {
            return Err(format!("reply {i}: {verdict:?}/{expected:?}, clock {now}/{}, deadline {deadline:?}, released {}/{}", clock.get(), calls.len(), next));
        }
        if i == 0 {
            assert_eq!(h.engine.acknowledge(h.last.take().unwrap()), Accepted);
        }
        if continuation_refuses && calls.len() < next {
            if rng.chance(50) {
                assert_eq!(press(&mut h, "assign"), Accepted);
            } else {
                assert_eq!(h.engine.post(Event::Clock { by_ms: Some(0.) }), Queued);
                assert_eq!(h.engine.run(), Accepted);
            }
            calls.extend(h.engine.take_calls());
        }
        if calls.len() != next {
            return Err(format!("reply {i}: waiting head still due after next turn"));
        }
        live.extend(calls);
        let s = h.engine.session.as_ref().unwrap();
        assert_eq!(s.queued(0), if queue { count - i - 1 - next } else { 0 });
        assert_eq!(h.engine.deliver(&call.capability, value(0.)), Consumed);
    }
    assert_eq!(done.len(), count);
    assert!(h.engine.deadline().is_none());
    settle(&mut h)
}

pub(super) fn campaign(base: u64, sequences: u64) -> Vec<String> {
    let mut gaps = Vec::new();
    for seed in base..base + sequences {
        for queue in [true, false] {
            for follow in [
                "",
                "previous = shown",
                "previous = 1 / divisor",
                "send other = fetch(\"ok\")",
            ] {
                if let Err(e) = burst(seed, queue, follow, seed == base && follow.is_empty()) {
                    gaps.push(format!("seed {seed}, queue {queue}, {follow:?}: {e}"));
                }
            }
        }
    }
    gaps
}

#[test]
fn generated_queue_heads_are_reachable_across_refused_replies() {
    let gaps = campaign(11, 2);
    assert!(gaps.is_empty(), "{}", gaps.join("\n"));
}

/// Settle two tickets through the door before driving the scheduler. Either a delivery or a
/// clock post must pass the refusing continuation and run the independent one.
#[test]
fn a_refusing_due_item_allows_an_unrelated_due_write() {
    let plan = contract::compile(
        r#"component App
  state n = 0
  state zero = 0
  mutation a as shape number then bad
  mutation b as shape number then good
  mutation c as shape number
  action ask
    send a = first()
    send b = second()
    send c = third()
  action bad
    n = 1 / zero
  action good
    n = 7
  view
    button "Ask" press=ask testId="ask"
"#,
    )
    .unwrap();
    for clock in [false, true] {
        let mut h = booted(&plan);
        assert_eq!(press(&mut h, "ask"), Accepted);
        let s = h.engine.session.as_mut().unwrap();
        let [a, b, c] = s.take_calls().try_into().ok().expect("three calls");
        for work in [a, b] {
            s.settle_answer(work.capability, Some(Value::Number(1.)))
                .unwrap();
        }
        let ticket = h.engine.capability(c.capability);
        let verdict = if clock {
            h.engine.post(Event::Clock { by_ms: Some(42.) });
            h.engine.run()
        } else {
            h.engine.deliver(&ticket, value(4.))
        };
        assert_eq!(verdict, CommitRefused);
        let s = h.engine.session.as_ref().unwrap();
        assert_eq!(
            s.slot(exact_plan::SlotsId(0)),
            Some(&Value::Number(7.)),
            "independent continuation, clock={clock}"
        );
        assert_eq!(s.now(), if clock { 42. } else { 0. });
        assert!(s.due().is_none());
        assert!(h
            .engine
            .turns(0)
            .iter()
            .rev()
            .take(if clock { 3 } else { 1 })
            .flat_map(|t| &t.writes)
            .any(|w| w.slot == "n" && w.value == "7"));
    }
}

#[test]
fn a_live_head_cannot_drive_a_later_deadline() {
    let plan = fixture::compile(&fixture::source("queue", "previous = shown"));
    let mut h = booted(&plan);
    let clock = start_clock(&mut h);
    assert_eq!(press(&mut h, "ask"), Accepted);
    post_press(&mut h, "assign");
    let s = h.engine.session.as_mut().unwrap();
    let call = s
        .take_calls()
        .into_iter()
        .find(|c| c.call.target == "answer")
        .unwrap();
    s.advance(7.).unwrap();
    s.settle_answer(call.capability, Some(Value::Number(2.)))
        .unwrap();
    clock.set(20.);
    assert_eq!(h.engine.run(), Accepted);
    assert!(
        h.engine.deadline().is_some(),
        "the earlier head ran a later continuation"
    );
    assert_eq!(press(&mut h, "assign"), Accepted);
    assert!(h.engine.deadline().is_none());
}

#[test]
fn a_rearmed_continuation_reports_its_retry_without_replaying_the_answer() {
    let plan = fixture::compile(&fixture::source("queue", "previous = shown"));
    let mut h = booted(&plan);
    assert_eq!(press(&mut h, "ask"), Accepted);
    let cap = h
        .engine
        .take_calls()
        .into_iter()
        .find(|w| w.target == "answer")
        .unwrap()
        .capability;
    let s = h.engine.session.as_mut().unwrap();
    s.limits().outcome_records = s.core().outcomes().len() + 1;
    let turn = h.engine.log.turns.len() as u64;
    assert_eq!(h.engine.deliver(&cap, value(7.)), Delayed);
    assert_eq!(h.engine.refusal(turn), Some("action.retry"));
    assert!(refusal(&h, turn).contains("finish"));
    assert!(h.engine.turns(turn)[0]
        .writes
        .iter()
        .any(|w| w.slot == "answer"));
    assert_eq!(h.engine.deliver(&cap, value(7.)), Consumed);
    let deadline = h.engine.deadline().unwrap();
    let retry = h.engine.log.turns.len() as u64;
    h.engine.post(Event::Clock { by_ms: Some(0.) });
    assert_eq!(h.engine.run(), Delayed);
    assert_eq!(h.engine.refusal(retry), Some("action.retry"));
    assert_eq!(h.engine.deadline(), Some(deadline));
    h.engine.session.as_mut().unwrap().limits().outcome_records = usize::MAX;
    h.engine.post(Event::Clock { by_ms: Some(0.) });
    assert_eq!(h.engine.run(), Accepted);
    assert!(h.engine.deadline().is_none());
    assert!(h.engine.turns(retry + 1)[0]
        .writes
        .iter()
        .any(|w| w.slot == "previous" && w.value == "7"));
}

#[test]
fn a_refused_answer_reports_the_reader_and_the_other_committed_write() {
    let source = fixture::source("queue", "")
        .replace("  derive senders", "  mutation signal as shape number then stamp\n  action tick\n    send signal = sample()\n  action stamp\n    previous = performanceNow()\n  derive senders")
        .replace("      button \"Invalid\"", "      button \"Tick\" press=tick testId=\"tick\" width=96\n      button \"Invalid\"");
    let plan = fixture::compile(&source);
    let mut h = booted(&plan);
    for name in ["ask", "ask", "tick"] {
        assert_eq!(press(&mut h, name), Accepted);
    }
    let s = h.engine.session.as_mut().unwrap();
    let calls = s.take_calls();
    let cap = |name| {
        calls
            .iter()
            .find(|w| w.call.target == name)
            .unwrap()
            .capability
    };
    s.settle_answer(cap("signal"), Some(Value::Number(1.)))
        .unwrap();
    let ticket = h.engine.capability(cap("answer"));
    h.engine.live_clock(Box::new(|| 19.));
    let turn = h.engine.log.turns.len() as u64;
    assert_eq!(h.engine.deliver(&ticket, value(0.5)), CommitRefused);
    assert_eq!(h.engine.refusal(turn), Some("derive.trap"));
    assert!(refusal(&h, turn).contains("derive `reader`"));
    let [record] = h.engine.turns(turn).try_into().ok().unwrap();
    assert_eq!(record.writes.len(), 1);
    assert_eq!(
        (&*record.writes[0].slot, &*record.writes[0].value),
        ("previous", "19")
    );
    assert_eq!(record.released.len(), 1);
    assert_eq!(h.engine.take_calls()[0].target, "answer");
}
