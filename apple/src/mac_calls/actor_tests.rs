use super::*;
use crate::CoreEngine;
use exact_engine_api::{Calls, Platform};
use exact_js_ibex_compile::compile_module;
use exact_plan::{builder::PlanBuilder, TypeKind, Value};
use exact_scene::Metrics;

struct Fixed;
impl Platform for Fixed {
    fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: size,
            height: size,
            baseline: size,
        }
    }
}

const SOURCE: &str = r#"
let n = 0, shared;
const pending = new Map();
export function count(input) {
  if (input === "join") return shared;
  if (input === "spin") while (true) {}
  if (input === "wait") {
    const id = __exact_turn_host("local/probe#wait", "{}");
    const before = ++n;
    return shared = new Promise(resolve => pending.set(id, value => resolve(before + value)));
  }
  return ++n;
}
export function __exactLocalPump() {
  const text = __exact_turn_host("poll", "");
  if (!text) return false;
  const [id, value] = text.split(":");
  pending.get(id)(Number(value));
  pending.delete(id);
  return true;
}
export function plain() { return ++n; }
"#;

struct Host {
    engine: CoreEngine,
    jobs: modules::Jobs,
    runtime: Runtime,
    batch: Batch,
    scope: actor::Scope,
    requests: mpsc::Receiver<modules::Dispatch>,
}

fn plan() -> Vec<u8> {
    let mut plan = PlanBuilder::from_plan(
        contract::compile(
            r#"
routes nav:
  home "/"
component App:
  resource a = count("next") as shape number else empty()
  resource b = plain() as shape number else empty()
  view:
    text `${a} ${b}`
"#,
        )
        .unwrap(),
    );
    let number = plan.primitive(TypeKind::Number);
    let wait = plan.source("wait", &[], number);
    plan.module(
        wait,
        ("probe", "local/probe"),
        "wait",
        true,
        false,
        "",
        "",
        "",
    );
    plan.finish().unwrap().encode()
}

fn host(session: u64, source: &str) -> Host {
    let plan = plan();
    let code = compile_module("app.ts", source).unwrap().bytes;
    let mut engine =
        crate::core_engine(&plan, session, Box::new(Fixed), crate::DEFAULT_VIEWPORT).unwrap();
    engine.open("/").unwrap();
    let batch = engine.take_calls();
    assert_eq!(batch.len(), 2);
    let scope = actor::Scope::default();
    let actor = actor::Actor::new("count", scope.clone(), &code).unwrap();
    assert_eq!(actor.vm.live_vm_count(), 0);
    let runtime = Runtime {
        http: Default::default(),
        ibex: exact_js_ibex::IbexAppCarrier::from_bytes(
            &plan,
            code,
            exact_js_api::EngineConfig {
                runaway_timeout_ms: 150,
                ..Default::default()
            },
        ),
    };
    let (tx, requests) = mpsc::channel();
    Host {
        engine,
        jobs: modules::Jobs::new(tx, actor),
        runtime,
        batch,
        scope,
        requests,
    }
}

fn value(n: f64) -> Reply {
    Reply::Called(Ok(Value::Number(n).to_bytes()))
}

impl Host {
    fn expect(&mut self, n: f64) {
        let replies = self
            .jobs
            .start(&mut self.runtime, self.batch.clone(), self.scope.capture());
        assert_eq!(replies.len(), 2);
        for ((_, reply), call) in replies.into_iter().zip(&self.batch) {
            assert_eq!(
                reply,
                value(if call.source == "count" { n } else { 1. }),
                "{}",
                call.source
            );
        }
    }

    fn invoke(&mut self, index: usize, input: &str) -> Answers {
        let mut call = self.batch[index].clone();
        call.source = "count".into();
        call.args = Value::list(vec![Value::str(input)]).to_bytes();
        self.jobs
            .start(&mut self.runtime, vec![call], self.scope.capture())
    }

    fn parked(&mut self, index: usize) -> modules::Completion {
        assert!(self.invoke(index, "wait").is_empty());
        let (tx, rx) = mpsc::channel();
        let nested = self.requests.try_recv().unwrap().bind(tx);
        (nested.complete.send)(Some(Ok(Value::Number(10.).to_bytes())));
        let Request::Complete(reply) = rx.try_recv().unwrap() else {
            panic!()
        };
        reply
    }
}

#[test]
fn seeded_data_actor_isolates_sibling_and_scope() {
    let mut a = host(1, SOURCE);
    a.expect(1.);
    a.expect(2.);
    host(2, SOURCE).expect(1.);
    a.expect(3.);
    let late = a.parked(0);
    let early = a.parked(1);
    let stale = a.scope.capture();
    assert!(stale.live(a.engine.navigation_epoch()));
    assert_eq!(a.engine.reset("/"), exact_engine_api::Verdict::Accepted);
    assert!(!stale.live(a.engine.navigation_epoch()));
    a.scope.advance(a.engine.navigation_epoch());
    assert!(!stale.current());
    assert!(a.jobs.complete(early).is_empty());
    let retired = a.jobs.actor.reset(a.scope.clone());
    assert_eq!(retired.len(), 2);
    assert!(retired
        .iter()
        .all(|(_, reply)| matches!(reply, Reply::Called(Err(_)))));
    assert_eq!(a.jobs.actor.vm.live_vm_count(), 0);
    a.expect(1.);
    assert!(a.jobs.complete(late).is_empty());
    a.expect(2.);
    assert_eq!(a.jobs.actor.vm.account_partition_epoch(), 1);
}

#[test]
fn seeded_data_actor_replacement_retires_calls_on_reload_update_and_rollback() {
    use std::time::Duration;
    unsafe extern "C" fn notify(_: *mut c_void, _: bool) {}
    unsafe extern "C" fn release(_: *mut c_void) {}

    let batch = host(1, SOURCE).batch;
    let plan = plan();
    let changed = SOURCE.replace("return ++n;", "return n++ * 2 + 1;");
    let mut late = None;
    for (source, second) in [
        (SOURCE, 2.),
        (SOURCE, 2.),
        (changed.as_str(), 3.),
        (SOURCE, 2.),
    ] {
        let bytes = compile_module("app.ts", source).unwrap().bytes;
        let wake = Wake {
            context: std::ptr::null_mut(),
            notify,
            release,
        };
        let worker = Worker::start(
            BootBytes::from(plan.as_slice()),
            bytes,
            String::new(),
            wake,
            "count",
        )
        .unwrap();
        if let Some(nested) = late.take() {
            let nested: crate::app_modules::Nested<Ticket> = nested;
            assert!(!nested.complete.actor.as_ref().unwrap().current());
            (nested.complete.send)(Some(Ok(Value::Number(10.).to_bytes())));
        }
        let send = |calls| {
            worker
                .requests
                .send(Request::Calls(calls, worker.scope.capture()))
                .unwrap()
        };
        let limit = Duration::from_secs(10);
        for n in [1., second] {
            send(batch.clone());
            let output = worker.replies.recv_timeout(limit).unwrap();
            assert_eq!(output.len(), 2);
            for ((_, reply), call) in output.into_iter().zip(&batch) {
                assert_eq!(reply, value(if call.source == "count" { n } else { 1. }));
            }
        }
        let mut call = batch.iter().find(|c| c.source == "count").unwrap().clone();
        call.args = Value::list(vec![Value::str("wait")]).to_bytes();
        send(vec![call]);
        let work = worker.nested.recv_timeout(limit).unwrap();
        late = Some(work.bind(worker.requests.clone()));
    }
}

#[test]
fn seeded_data_actor_matches_tickets_across_awaits() {
    for reverse in [false, true] {
        let mut h = host(1, SOURCE);
        let mut pending = [(0, h.parked(0)), (1, h.parked(1))];
        if reverse {
            pending.reverse();
        }
        for (i, reply) in pending {
            let replies = h.jobs.complete(reply);
            assert_eq!(replies.len(), 1);
            assert_eq!(
                CoreEngine::info(&replies[0].0),
                CoreEngine::info(&h.batch[i].capability)
            );
            assert_eq!(replies[0].1, value(11. + i as f64));
        }
        h.expect(3.);
    }
}

#[test]
fn seeded_data_actor_timeout_fails_neighbors_and_rejects_queued_work() {
    let mut h = host(1, SOURCE);
    let late = h.parked(0);
    let queued = h.scope.capture();
    let errors = h.invoke(1, "spin");
    assert_eq!(errors.len(), 2);
    for (_, reply) in errors {
        assert!(
            matches!(reply, Reply::Called(Err(e)) if e.message.contains("count") && e.message.contains("timeout"))
        );
    }
    assert_eq!(h.jobs.actor.vm.live_vm_count(), 0);
    assert!(!queued.live(h.engine.navigation_epoch()));
    let answers = h.jobs.start(&mut h.runtime, h.batch.clone(), queued);
    assert!(answers
        .iter()
        .any(|(_, r)| matches!(r, Reply::Called(Err(e)) if e.message.contains("retired"))));
    assert!(h.jobs.complete(late).is_empty());
    h.expect(1.);
}

#[test]
fn seeded_data_actor_unknown_ticket_fails_every_parked_caller() {
    let mut h = host(1, SOURCE);
    let late = [h.parked(0), h.parked(1)];
    let lease = h.scope.capture();
    // Issue directly to the VM so the worker has no caller for this reply.
    let vm = &mut h.jobs.actor.vm;
    let app = h.runtime.ibex.as_ref().unwrap();
    let args = Value::list(vec![Value::str("next")]).to_bytes();
    vm.start_local_call(&vm.instance(), app, "count", &args)
        .unwrap();
    let replies = h.jobs.actor.answers();
    assert_eq!(replies.len(), 2);
    for (call, (cap, reply)) in h.batch.iter().zip(replies) {
        assert_eq!(call.capability.info(), cap.info());
        assert!(
            matches!(reply, Reply::Called(Err(e)) if e.message.contains("count: invalid actor ticket"))
        );
    }
    assert!(!lease.current());
    assert_eq!(h.jobs.actor.vm.live_vm_count(), 0);
    for reply in late {
        assert!(h.jobs.complete(reply).is_empty());
    }
    h.expect(1.);
}

#[test]
fn seeded_data_actor_pump_settles_both_writes_across_reset() {
    use exact_engine_api::{Acknowledgement, Answered, Event, Question, Verdict};
    type Signal = mpsc::Sender<bool>;
    unsafe extern "C" fn notify(ctx: *mut c_void, refused: bool) {
        let _ = (&*ctx.cast::<Signal>()).send(refused);
    }
    unsafe extern "C" fn release(ctx: *mut c_void) {
        drop(Box::from_raw(ctx.cast::<Signal>()));
    }
    let source = r#"
routes nav:
  home "/"
  detail "/detail"
component App:
  state step = 0
  mutation saved as shape number
  mutation plain as shape number
  action save:
    let now = step + 1
    step = now
    send saved = countCalls(now)
    send plain = ordinary(now)
  action resetOnly:
    nav = reset(nav, path("home"))
  action open:
    nav = push(nav, "/detail")
  view:
    column:
      text `${pending(saved) ? "saving" : failed(saved) ? "failed" : "idle"} ${match saved { case some(n) => n, case none => 0 }}` testId="actor"
      text `${pending(plain) ? "saving" : "idle"} ${match plain { case some(n) => n, case none => 0 }}` testId="ordinary"
      button "Save" press=save testId="save"
      button "Reset" press=resetOnly testId="reset"
      button "Open" press=open testId="open"
"#;
    let module = compile_module(
        "app.ts",
        r#"
let count = 0;
export function countCalls(step) { return ++count; }
export function ordinary(step) { return step * 10 + (++count); }
"#,
    )
    .unwrap();
    let start = |id, bytes: &[u8], app: &std::sync::Arc<exact_core_engine::ExactApp>| {
        let mut engine =
            crate::core_engine(bytes, id, Box::new(Fixed), crate::DEFAULT_VIEWPORT).unwrap();
        engine.attach_app(app.clone(), id == 1, || {});
        let (tx, rx) = mpsc::channel::<bool>();
        let wake = Wake {
            context: Box::into_raw(Box::new(tx)).cast(),
            notify,
            release,
        };
        let worker = Worker::start(
            BootBytes::from(bytes),
            module.bytes.clone(),
            String::new(),
            wake,
            "countCalls",
        )
        .unwrap();
        (Session::prepared::<true>(engine).unwrap(), worker, rx)
    };
    let windows = |source: &str| {
        let plan = contract::compile(source).unwrap();
        let bytes = plan.encode();
        let app = exact_core_engine::ExactApp::new(plan);
        (start(1, &bytes, &app), start(2, &bytes, &app), app)
    };
    let node = |s: &mut Session, id: &str| {
        let Ok(Answered::Node(Some(n))) = s
            .engine()
            .unwrap()
            .sync(Question::Find { test_id: id.into() })
        else {
            panic!("missing {id}")
        };
        n
    };
    let press = |s: &mut Session, id| {
        let n = node(s, id);
        let engine = s.engine().unwrap();
        assert_eq!(engine.post(Event::Press { node: n }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    };
    let read = |s: &mut Session, id| {
        let n = node(s, id);
        let Ok(Answered::Texts(text)) = s.engine().unwrap().sync(Question::Text { node: n }) else {
            panic!("missing text")
        };
        text.join("")
    };
    let pump = |s: &mut Session, w: &mut Worker| {
        w.pump(s).unwrap();
        while let Some(r) = s.take() {
            s.acknowledge_revision(Acknowledgement {
                session: r.header.session,
                revision: r.header.revision,
                generation: r.header.generation,
            });
        }
    };
    let save = |s: &mut Session, w: &mut Worker, rx: &mpsc::Receiver<bool>, reset: bool| {
        press(s, "save");
        pump(s, w);
        assert_eq!(w.waiting, 2);
        // Force a successful batch into the channel before retirement, without delivering it.
        assert!(!rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap());
        if reset {
            press(s, "reset");
        }
        pump(s, w);
        // A reset can wake the host before the batch completes.
        while w.waiting != 0 {
            assert!(!rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap());
            pump(s, w);
        }
        (read(s, "actor"), read(s, "ordinary"))
    };
    let ((mut s, mut w, rx), (mut other, mut sibling, other_rx), app) = windows(source);
    pump(&mut s, &mut w);
    pump(&mut other, &mut sibling);
    assert_eq!(
        save(&mut s, &mut w, &rx, false),
        ("idle 1".into(), "idle 11".into())
    );
    press(&mut other, "open");
    assert_eq!(save(&mut other, &mut sibling, &other_rx, false).0, "idle 1");
    assert_eq!(save(&mut s, &mut w, &rx, false).0, "idle 2");
    assert_eq!(save(&mut s, &mut w, &rx, false).0, "idle 3");
    let (actor, ordinary) = save(&mut s, &mut w, &rx, true);
    assert!(actor.starts_with("failed "), "{actor} / {ordinary}");
    assert_eq!(ordinary, "idle 41");
    assert_eq!(app.auth_epoch(), 0);
    assert_eq!(w.scope.epoch, 1);
    assert_eq!(save(&mut other, &mut sibling, &other_rx, false).0, "idle 2");
    assert_eq!(
        save(&mut s, &mut w, &rx, false),
        ("idle 1".into(), "idle 51".into())
    );

    // With a guard, both windows depend on the shared authentication fence.
    let guarded = source
        .replace(
            r#"detail "/detail""#,
            "detail \"/detail\":\n    when signedIn else redirect home",
        )
        .replace("state step", "state signedIn = true\n  state step");
    let (mut primary, mut other, app) = windows(&guarded);
    for (s, w, rx) in [&mut primary, &mut other] {
        pump(s, w);
        press(s, "open");
        assert_eq!(save(s, w, rx, false).0, "idle 1");
        assert_eq!(save(s, w, rx, false).0, "idle 2");
    }
    press(&mut primary.0, "reset");
    assert_eq!(app.auth_epoch(), 1);
    for (s, w, rx) in [&mut primary, &mut other] {
        pump(s, w);
        assert_eq!(save(s, w, rx, false).0, "idle 1");
    }
}

#[test]
fn seeded_data_actor_shared_promise_outlives_its_first_caller() {
    use crate::app_modules::{Notice, Pending};
    let mut h = host(1, SOURCE);
    assert!(h.invoke(0, "wait").is_empty());
    assert!(h.invoke(1, "join").is_empty());
    let (tx, rx) = mpsc::channel();
    let mut pending = Pending::default();
    pending.inbox.push(h.requests.try_recv().unwrap().bind(tx));
    let first = &h.batch[0].capability;
    h.engine.deliver(first, value(42.));
    assert!(!h.engine.accepts_reply(first));
    let notices = pending.collect(&mut h.engine, false);
    let [Notice::Start { id, .. }] = notices.as_slice() else {
        panic!("provider request cancelled with its first caller")
    };
    pending.complete(&mut h.engine, *id, Ok(b"10"));
    let Request::Complete(done) = rx.try_recv().unwrap() else {
        panic!()
    };
    let replies = h.jobs.complete(done);
    assert_eq!(replies.len(), 2);
    assert!(replies
        .iter()
        .any(|(cap, reply)| cap.info() == h.batch[1].capability.info() && *reply == value(11.)));
}
