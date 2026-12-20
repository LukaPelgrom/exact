use exact_engine_api::Reply;
use exact_js_api::{
    ActorIdentity, CompiledModule, EngineConfig, ExecutionMode, JsEngine, RuntimeFault,
    StatelessGrants,
};
use exact_js_ibex::{
    actor::{ActorOperation, ActorTicket},
    IbexActorRuntime as Actor, IbexAppCarrier as Carrier, IbexEngine,
};
use exact_js_ibex_compile::compile_module;
use exact_plan::{builder::PlanBuilder, TypeKind, Value};

const KEY: ActorIdentity = ActorIdentity {
    session: 7,
    account_partition_epoch: 1,
    bytecode_digest: [1; 32],
    runtime_generation: 1,
};

fn limits() -> EngineConfig {
    EngineConfig {
        memory_limit_bytes: 8 << 20,
        runaway_timeout_ms: 250,
        ..Default::default()
    }
}

fn actor() -> Actor {
    let mut actor = Actor::new(limits(), 1, ExecutionMode::StatefulActor, []).unwrap();
    assert_eq!(actor.live_vm_count(), 0);
    actor.bind(KEY);
    actor
}

fn module() -> CompiledModule {
    compile_module(
        "counter.ts",
        r#"
        let n = 0;
        export function count() {
            if ([typeof fetch, typeof WebSocket, typeof EventSource, typeof setTimeout,
                typeof setInterval, typeof __exact_turn_host].some(t => t !== "undefined"))
                throw Error("ambient global");
            return ++n;
        }
        export function ordinary() { return ++n; }
        export function random() { return Math.random(); }
        export function time() { return Date.now() + __ibex_now_ms(); }
        export function reply() {
            const a = [1];
            Object.defineProperty(a, "0", {
                get() {
                    queueMicrotask(() => { throw Error("late"); });
                    return 1;
                }
            });
            return a;
        }
        const pending = new Map();
        let promise;
        function wait() {
            const id = __exact_turn_host("local/probe#wait", "{}");
            return new Promise((resolve, reject) => pending.set(id, [resolve, reject]));
        }
        export async function shared() {
            if (++n === 1) {
                await wait();
                await promise;
                return await wait();
            }
            promise = wait();
            return await promise;
        }
        export function race() { return Promise.race([wait(), wait()]); }
        export function held() { return pending.size; }
        export async function first() {
            return ++n + await wait();
        }
        export function second() { return first(); }
        let skipPoll = false;
        export function skipped() { skipPoll = true; return wait(); }
        export function __exactLocalPump() {
            if (skipPoll) {
                skipPoll = false;
                throw Error("before poll");
            }
            const text = __exact_turn_host("poll", "");
            if (!text) return false;
            const [id, result] = text.split(":");
            const [resolve, reject] = pending.get(id);
            if (result[0] === "-") reject(Error(result.slice(1)));
            else resolve(Number(result));
            pending.delete(id);
            return true;
        }
        export function spin() { for (;;) {} }
        export function boom() { throw Error("stop"); }
        export function reject() { return Promise.reject(Error("lost")); }
        export async function boomLater() { await wait(); throw Error("later failure"); }
        export async function resumeSpin() { await wait(); for (;;) {} }
        export function proto() { Object.prototype.x = 1; return ({}).x; }
        export function late() { queueMicrotask(() => { throw Error("late"); }); return 1; }
        export function twice() { late(); throw Error("first"); }
        export function detached() {
            wait().then(() => {
                queueMicrotask(() => { throw Error("late"); });
                Promise.reject(Error("orphan"));
            });
            return ++n;
        }
        let openGate;
        export function gate() { return new Promise(r => { openGate = r; }); }
        export async function gateJob() { await gate(); return late(); }
        export function open() { openGate(5); return 0; }
        export function oom() { return new ArrayBuffer(16 << 20).byteLength; }
        export function unhandled() {
            for (let i = 0; i < 100; i++) Promise.reject(i);
            return 1;
        }
        export function burst() {
            for (let i = 0; i < 1000; i++) queueMicrotask(() => { throw Error("job " + i); });
            return 1;
        }
        export function flood() {
            const again = () => { queueMicrotask(again); throw Error("x".repeat(4000)); };
            queueMicrotask(again);
            return 1;
        }
    "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::BOTH)
}

fn count(actor: &mut Actor, module: &CompiledModule) -> Value {
    let (instance, out) = actor
        .call_turn(&actor.instance(), module, "count", &[], None)
        .unwrap();
    assert_eq!(instance, actor.instance());
    Value::from_bytes(&out.value_bytes).unwrap()
}

#[test]
fn seeded_actor_keeps_module_state() {
    let mut a = actor();
    let module = module();
    let values = [(); 3].map(|_| count(&mut a, &module));
    assert_eq!(values, [1., 2., 3.].map(Value::Number));
    let mut plain = IbexEngine::new(EngineConfig::default()).unwrap();
    for _ in 0..2 {
        let out = plain
            .call_stateless(&module, "ordinary", &[], None)
            .unwrap();
        assert_eq!(out.value_bytes, Value::Number(1.).to_bytes());
    }
    a.advance_clock_ms(42);
    let (_, time) = a
        .call_turn(&a.instance(), &module, "time", &[], None)
        .unwrap();
    assert_eq!(time.clock_reads, 2);
    assert_eq!(time.value_bytes, Value::Number(84.).to_bytes());
    assert_eq!(count(&mut a, &module), Value::Number(4.));
}

#[test]
fn seeded_actor_is_lazy_and_never_migrates() {
    let module = module();
    let mut a = actor();
    let mut key = KEY;
    assert_eq!(a.live_vm_count(), 0);
    assert_eq!(count(&mut a, &module), Value::Number(1.));
    for change in 0..5 {
        let queued = a.instance();
        for n in 2..=8 {
            a.bind(key);
            assert_eq!(count(&mut a, &module), Value::Number(n as f64));
            assert_eq!(a.live_vm_count(), 1);
        }
        match change {
            0 => a.retire(),
            1 => key.session += 1,
            2 => key.account_partition_epoch += 1,
            3 => key.bytecode_digest = [2; 32],
            _ => key.runtime_generation += 1,
        }
        a.bind(key);
        assert_eq!(a.live_vm_count(), 0);
        assert_eq!(count(&mut a, &module), Value::Number(1.));
        assert!(a.call_turn(&queued, &module, "count", &[], None).is_err());
    }
}

fn carrier() -> Carrier {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    for name in [
        "first",
        "second",
        "skipped",
        "spin",
        "boom",
        "boomLater",
        "resumeSpin",
        "late",
        "twice",
        "detached",
        "gate",
        "gateJob",
        "open",
        "proto",
        "oom",
        "ordinary",
        "shared",
        "time",
        "random",
        "race",
        "held",
        "unhandled",
        "burst",
        "flood",
    ] {
        b.source(name, &[], num);
    }
    let list = b.list(num);
    b.source("reply", &[], list);
    let wait = b.source("wait", &[], num);
    let package = ("probe", "local/probe");
    b.module(wait, package, "wait", true, false, "", "", "");
    let config = EngineConfig {
        grant_limit: Some(StatelessGrants::default()),
        ..limits()
    };
    Carrier::from_plan(b.finish().unwrap(), module().bytes, config).unwrap()
}

fn start(a: &mut Actor, app: &Carrier, name: &str) -> ActorTicket {
    let args = Value::list(vec![]).to_bytes();
    a.start_local_call(&a.instance(), app, name, &args).unwrap()
}

fn pending(a: &mut Actor, app: &Carrier, name: &str) -> (ActorTicket, ActorOperation) {
    let ticket = start(a, app, name);
    assert_eq!(a.take_replies(), []);
    let [(op, req)] = a.take_requests().try_into().unwrap();
    assert_eq!(req.operation, "wait");
    (ticket, op)
}

fn answer(a: &mut Actor, op: &ActorOperation, n: f64) {
    a.complete(op, Ok(Value::Number(n).to_bytes()));
}

fn assert_failure(a: &mut Actor, ticket: &ActorTicket, prefix: &str) {
    let replies = a.take_replies();
    let [(failed, Reply::Called(Err(e)))] = replies.as_slice() else {
        panic!("{replies:?}")
    };
    assert_eq!(failed, ticket);
    assert!(e.message.starts_with(prefix), "{e:?}");
}

fn success(n: f64) -> Reply {
    Reply::Called(Ok(Value::Number(n).to_bytes()))
}

#[test]
fn seeded_actor_delivers_each_await_once_in_either_order() {
    let app = carrier();
    for order in [[0, 1], [1, 0]] {
        let mut a = actor();
        let calls = ["first", "second"].map(|s| pending(&mut a, &app, s));
        for i in order {
            let (ticket, op) = &calls[i];
            answer(&mut a, op, 10.);
            answer(&mut a, op, 42.);
            let expected = success(11. + i as f64);
            assert_eq!(a.take_replies(), [(ticket.clone(), expected)]);
        }
        let count = start(&mut a, &app, "ordinary");
        assert_eq!(a.take_replies(), [(count, success(3.))]);
    }
}

#[test]
fn seeded_actor_retires_all_calls_and_drops_late_replies() {
    let app = carrier();
    for (cause, prefix) in [
        ("spin", "timeout"),
        ("resumeSpin", "timeout"),
        ("oom", "oom"),
        ("retire", "retired"),
    ] {
        let mut a =
            Actor::new(EngineConfig::default(), 1, ExecutionMode::StatefulActor, []).unwrap();
        a.bind(KEY);
        a.schedule_timer(1, None, "old").unwrap();
        let old = ["first", "second"].map(|s| pending(&mut a, &app, s));
        let mut names = vec!["first", "second"];
        if cause == "retire" {
            a.retire();
        } else {
            if cause == "resumeSpin" {
                let (_, op) = pending(&mut a, &app, cause);
                answer(&mut a, &op, 1.);
            } else {
                start(&mut a, &app, cause);
            }
            names.push(cause);
        }
        assert_eq!(a.live_vm_count(), 0);
        assert!(a.advance_clock_ms(1).is_empty());
        let stale = &old[0].0;
        let args = Value::list(vec![]).to_bytes();
        assert!(a
            .start_local_call(&stale.instance, &app, "ordinary", &args)
            .is_err());
        let next = start(&mut a, &app, "ordinary");
        assert_ne!(next.instance, stale.instance);
        assert!(next.id > names.len() as u64);
        let mut replies = a.take_replies();
        assert_eq!(replies.pop(), Some((next, success(1.))));
        assert_eq!(replies.len(), names.len());
        for (index, (ticket, reply)) in replies.into_iter().enumerate() {
            assert_eq!(ticket.id, index as u64 + 1);
            assert_eq!(ticket.instance, stale.instance);
            let Reply::Called(Err(err)) = reply else {
                panic!("{reply:?}")
            };
            let expected = format!("[js:{prefix}] {}:", names[index]);
            assert!(err.message.starts_with(&expected), "{err:?}");
        }
        let (new, op) = pending(&mut a, &app, "first");
        let (last, _) = pending(&mut a, &app, "second");
        for (_, late) in old {
            answer(&mut a, &late, 42.);
        }
        assert_eq!(a.take_replies(), []);
        answer(&mut a, &op, 0.);
        assert_eq!(a.take_replies(), [(new, success(2.))]);
        a.begin_shutdown();
        let [(failed, _)] = a.take_replies().try_into().unwrap();
        assert_eq!(failed, last);
    }
}

#[test]
fn shared_promise_keeps_the_next_await_alive() {
    let app = carrier();
    let mut a = actor();
    let (first, x) = pending(&mut a, &app, "shared");
    let (second, y) = pending(&mut a, &app, "shared");
    answer(&mut a, &x, 10.);
    answer(&mut a, &y, 20.);
    assert_eq!(a.take_replies(), [(second, success(20.))]);
    let [(next, _)] = a.take_requests().try_into().unwrap();
    answer(&mut a, &next, 30.);
    assert_eq!(a.take_replies(), [(first, success(30.))]);
}

#[test]
fn race_loser_releases_its_resolver() {
    let app = carrier();
    let mut a = actor();
    let race = start(&mut a, &app, "race");
    let [(x, _), (y, _)] = a.take_requests().try_into().unwrap();
    answer(&mut a, &x, 4.);
    assert_eq!(a.take_replies(), [(race, success(4.))]);
    answer(&mut a, &y, 5.);
    let held = start(&mut a, &app, "held");
    assert_eq!(a.take_replies(), [(held, success(0.))]);
}

#[test]
fn carrier_caps_actor_grants() {
    let app = carrier();
    let mut a = actor();
    for name in ["time", "random"] {
        let mut plain = app.start_local_call(name, &Value::list(vec![]).to_bytes());
        let expected = plain.take_reply().unwrap();
        assert!(matches!(expected, Reply::Called(Err(_))));
        let ticket = start(&mut a, &app, name);
        assert_eq!(a.take_replies(), [(ticket, expected)]);
    }
}

#[test]
fn guest_throw_keeps_the_instance() {
    let m = module();
    let mut a = actor();
    let token = a.instance();
    assert_eq!(count(&mut a, &m), Value::Number(1.));
    let mut plain = IbexEngine::new(limits()).unwrap();
    for (name, n) in [("boom", 2.), ("missing", 3.), ("reject", 4.)] {
        let expected = plain.call_stateless(&m, name, &[], None).unwrap_err();
        assert_eq!(
            a.call_turn(&token, &m, name, &[], None).unwrap_err(),
            expected
        );
        assert_eq!(count(&mut a, &m), Value::Number(n));
        assert_eq!(a.take_diagnostics(), []);
    }
}

#[test]
fn rejected_call_leaves_its_neighbor_pending() {
    let app = carrier();
    for (name, response) in [
        ("boomLater", Ok(Value::Number(1.).to_bytes())),
        ("second", Err("offline".into())),
    ] {
        let mut a = actor();
        let (first, x) = pending(&mut a, &app, "first");
        let (failed, y) = pending(&mut a, &app, name);
        let mut plain = app.start_local_call(name, &Value::list(vec![]).to_bytes());
        let [op] = plain.take_requests().try_into().unwrap();
        plain.complete(op.id, response.clone()).unwrap();
        let expected = plain.take_reply().unwrap();
        assert!(matches!(expected, Reply::Called(Err(_))));
        a.complete(&y, response);
        assert_eq!(a.take_replies(), [(failed, expected)]);
        assert_eq!(a.take_diagnostics(), []);
        answer(&mut a, &x, 8.);
        answer(&mut a, &y, 42.);
        assert_eq!(a.take_replies(), [(first, success(9.))]);
        assert_eq!(a.live_vm_count(), 1);
    }
}

#[test]
fn queued_throw_keeps_its_reason() {
    let app = carrier();
    let mut a = actor();
    let (first, op) = pending(&mut a, &app, "first");
    for name in ["late", "boom", "twice"] {
        let mut plain = app.start_local_call(name, &Value::list(vec![]).to_bytes());
        let expected = plain.take_reply().unwrap();
        assert!(matches!(expected, Reply::Called(Err(_))));
        let ticket = start(&mut a, &app, name);
        assert_eq!(a.take_replies(), [(ticket, expected)]);
    }
    assert_eq!(
        a.take_diagnostics(),
        [(a.instance(), RuntimeFault::runtime_error("Error: late"))]
    );
    answer(&mut a, &op, 3.);
    assert_eq!(a.take_replies(), [(first, success(4.))]);
}

#[test]
fn job_from_another_continuation_fails_the_call_that_drains_it() {
    let app = carrier();
    let mut a = actor();
    let (first, op) = pending(&mut a, &app, "first");
    let waiter = start(&mut a, &app, "gateJob");
    assert_eq!(a.take_replies(), []);
    let opener = start(&mut a, &app, "open");
    let failure = RuntimeFault::runtime_error("Error: late").to_call_failure("open");
    let mut replies = a.take_replies();
    replies.sort_by_key(|(ticket, _)| ticket.id);
    assert_eq!(
        replies,
        [(waiter, success(1.)), (opener, Reply::Called(Err(failure)))]
    );
    assert_eq!(a.take_diagnostics(), []);
    answer(&mut a, &op, 3.);
    assert_eq!(a.take_replies(), [(first, success(4.))]);
}

#[test]
fn a_pump_that_throws_before_polling_reports_the_unused_reply() {
    let app = carrier();
    let mut a = actor();
    let (ticket, op) = pending(&mut a, &app, "skipped");
    answer(&mut a, &op, 3.);
    assert_failure(&mut a, &ticket, "[js:unsettled-microtask] skipped:");
    let [(pump, fault), (unused, reason)] = a.take_diagnostics().try_into().unwrap();
    assert_eq!(pump, ticket.instance);
    assert_eq!(fault.to_string().lines().next(), Some("Error: before poll"));
    assert_eq!(unused, ticket.instance);
    assert_eq!(reason.to_string(), "local pump did not consume its reply");
}

#[test]
fn getter_job_fails_only_the_encoding_turn() {
    let m = module();
    let mut a = actor();
    let token = a.instance();
    let fault = a.call_turn(&token, &m, "reply", &[], None).unwrap_err();
    assert_eq!(fault.to_string(), "Error: late");
    assert_eq!(a.instance(), token);
    let mut local = actor();
    let ticket = start(&mut local, &carrier(), "reply");
    assert_eq!(
        local.take_replies(),
        [(ticket, Reply::Called(Err(fault.to_call_failure("reply"))))]
    );
    assert_eq!(local.live_vm_count(), 1);
    assert_eq!(count(&mut a, &m), Value::Number(1.));
}

#[test]
fn detached_job_cannot_fail_a_pending_call() {
    let app = carrier();
    let mut a = actor();
    let (first, op) = pending(&mut a, &app, "first");
    let done = start(&mut a, &app, "detached");
    assert_eq!(a.take_replies(), [(done, success(2.))]);
    let [(late, _)] = a.take_requests().try_into().unwrap();
    answer(&mut a, &late, 0.);
    assert_eq!(a.take_replies(), []);
    let errors: Vec<_> = a
        .take_diagnostics()
        .into_iter()
        .map(|(instance, fault)| {
            assert_eq!(instance, first.instance);
            fault.to_string()
        })
        .collect();
    assert_eq!(errors, ["Error: late", "Error: orphan"]);
    answer(&mut a, &late, 1.);
    assert_eq!(a.take_diagnostics(), []);
    answer(&mut a, &op, 3.);
    assert_eq!(a.take_replies(), [(first, success(4.))]);
}

#[test]
fn three_pending_calls_keep_their_own_replies() {
    let app = carrier();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut a = actor();
        let calls = [(); 3].map(|_| pending(&mut a, &app, "first"));
        for i in order {
            let (ticket, op) = &calls[i];
            answer(&mut a, op, 100. * (i as f64 + 1.));
            let expected = success(101. * (i as f64 + 1.));
            assert_eq!(a.take_replies(), [(ticket.clone(), expected)]);
        }
    }
}

#[test]
fn a_call_with_nothing_left_to_await_ends_once() {
    let app = carrier();
    let mut a = actor();
    let (first, op) = pending(&mut a, &app, "first");
    let gate = start(&mut a, &app, "gate");
    assert_eq!(a.take_replies(), []);
    answer(&mut a, &op, 1.);
    let [(done, result), (failed, reply)] = a.take_replies().try_into().unwrap();
    assert_eq!((done, result), (first, success(2.)));
    assert_eq!(failed, gate);
    let Reply::Called(Err(e)) = reply else {
        panic!()
    };
    assert!(e.message.starts_with("[js:unsettled-microtask] gate:"));
    let open = start(&mut a, &app, "open");
    assert_eq!(a.take_replies(), [(open, success(0.))]);
    let next = start(&mut a, &app, "ordinary");
    assert_eq!(a.take_replies(), [(next, success(2.))]);
}

#[test]
fn the_carrier_decides_frozen_intrinsics() {
    let app = carrier();
    let mut plain = app.start_local_call("proto", &Value::list(vec![]).to_bytes());
    let expected = plain.take_reply().unwrap();
    assert!(matches!(expected, Reply::Called(Err(_))));
    let config = EngineConfig {
        freeze_intrinsics: false,
        ..Default::default()
    };
    let mut a = Actor::new(config, 1, ExecutionMode::StatefulActor, []).unwrap();
    a.bind(KEY);
    let ticket = start(&mut a, &app, "proto");
    assert_eq!(a.take_replies(), [(ticket, expected)]);
}

#[test]
fn changing_limits_on_a_live_carrier_retires_pending_calls() {
    let mut app = carrier();
    let mut a = actor();
    let (ticket, _) = pending(&mut a, &app, "first");
    let mut config = app.engine().config().clone();
    config.runaway_timeout_ms += 1;
    *app.engine_mut() = IbexEngine::new(config).unwrap();
    let args = Value::list(vec![]).to_bytes();
    assert!(a
        .start_local_call(&a.instance(), &app, "ordinary", &args)
        .is_err());
    assert_eq!(a.live_vm_count(), 0);
    assert_failure(&mut a, &ticket, "[js:retired] first:");
}

#[test]
fn unhandled_rejections_include_the_overflow_count() {
    let app = carrier();
    let mut a = actor();
    for (calls, summary) in [
        (1, "36 more unhandled rejections"),
        (2, "136 actor diagnostics dropped (72 omitted by the VM)"),
    ] {
        for _ in 0..calls {
            let ticket = start(&mut a, &app, "unhandled");
            assert_eq!(a.take_replies(), [(ticket, success(1.))]);
        }
        let kept = a.take_diagnostics();
        assert_eq!(kept.len(), 65);
        assert_eq!(kept[64].1.to_string(), summary);
    }
}

#[test]
fn diagnostics_stay_bounded() {
    const KEPT: usize = 64;
    let app = carrier();
    let mut plain = app.start_local_call("burst", &Value::list(vec![]).to_bytes());
    let expected = plain.take_reply().unwrap();
    let mut a = actor();
    let (first, op) = pending(&mut a, &app, "first");
    for _ in 0..100 {
        let ticket = start(&mut a, &app, "burst");
        assert_eq!(a.take_replies(), [(ticket, expected.clone())]);
    }
    let kept = a.take_diagnostics();
    assert_eq!(kept.len(), KEPT + 1);
    for (i, (instance, fault)) in kept[..KEPT].iter().enumerate() {
        assert_eq!(*instance, first.instance);
        assert_eq!(fault.to_string(), format!("Error: job {}", i + 1));
    }
    assert_eq!(kept[KEPT].1.to_string(), "99836 actor diagnostics dropped");
    answer(&mut a, &op, 3.);
    assert_eq!(a.take_replies(), [(first, success(4.))]);
    // A job that requeues itself and throws ends by timeout with the same bound.
    let ticket = start(&mut a, &app, "flood");
    assert_failure(&mut a, &ticket, "[js:timeout] flood:");
    assert_eq!(a.live_vm_count(), 0);
    let kept = a.take_diagnostics();
    assert!(kept
        .iter()
        .all(|(instance, _)| *instance == ticket.instance));
    let bytes: usize = kept.iter().map(|(_, f)| f.to_string().len()).sum();
    assert!(bytes <= 64 * 1024, "{bytes} diagnostic bytes held");
    assert_eq!(kept.len(), 17);
    assert!(kept
        .last()
        .unwrap()
        .1
        .to_string()
        .ends_with(" actor diagnostics dropped"));
    assert_eq!(a.take_diagnostics(), []);
}
