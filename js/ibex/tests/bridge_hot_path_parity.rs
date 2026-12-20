use exact_engine_api::Reply;
use exact_js_api::{CallSignature, EngineConfig, JsEngine, RuntimeFault, StatelessGrants};
use exact_js_ibex::{IbexAppCarrier, IbexEngine, TurnCall, TurnHost};
use exact_js_ibex_compile::compile_module;
use exact_js_value::Shape;
use exact_plan::{builder::PlanBuilder, TypeKind, Value};
use std::cell::RefCell;
use std::rc::Rc;

struct EchoHost;

impl TurnHost for EchoHost {
    fn request(&mut self, op: &str, text: &str) -> Result<String, String> {
        Ok(format!("{op}:{text}"))
    }
}

#[test]
fn cold_start_reuses_capture_vm_and_release_idle_vm_keeps_template_warm() {
    let module = compile_module(
        "cold_and_idle.ts",
        r#"
        let n = 10;
        export function bump(x: number): number {
            n += x;
            return n;
        }
        "#,
    )
    .unwrap();
    let sig = CallSignature {
        args: vec![Shape::Number],
        result: Some(Shape::Number),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    assert_eq!(engine.live_vm_count(), 0);
    assert!(!engine.release_idle_vm());

    let out1 = engine
        .call_stateless(&module, "bump", &[Value::Number(5.0)], Some(&sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&out1.value_bytes).unwrap(),
        Value::Number(15.0)
    );
    assert_eq!(engine.template_captures(), 1);
    assert_eq!(engine.template_resets(), 1);
    assert_eq!(engine.fresh_fallbacks(), 0);
    assert_eq!(engine.live_vm_count(), 1);

    // Releasing the idle VM frees the shell while retaining the compiled RealmTemplate.
    assert!(engine.release_idle_vm());
    assert_eq!(engine.live_vm_count(), 0);
    assert!(!engine.release_idle_vm());

    let out2 = engine
        .call_stateless(&module, "bump", &[Value::Number(7.0)], Some(&sig))
        .unwrap();
    assert_eq!(
        Value::from_bytes(&out2.value_bytes).unwrap(),
        Value::Number(17.0)
    );
    assert_eq!(engine.template_captures(), 1);
    assert_eq!(engine.template_resets(), 2);
    assert_eq!(engine.fresh_fallbacks(), 0);
    assert_eq!(engine.live_vm_count(), 1);
}

#[test]
fn counters_and_custom_entropy_seed_isolate_across_warm_template_resets() {
    let module = compile_module(
        "counters_and_seed.ts",
        r#"
        export function draw(useHost: boolean): { r: number; t: number; echo: string } {
            const r = Math.random();
            const t = Date.now();
            const echo = useHost ? __exact_turn_host("echo", "caf\u00e9-ascii") : "";
            return { r, t, echo };
        }
        export function pump(): boolean { return false; }
        "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::BOTH);
    let sig = CallSignature {
        args: vec![Shape::Bool],
        result: Some(Shape::record(vec![
            ("r".into(), Shape::Number),
            ("t".into(), Shape::Number),
            ("echo".into(), Shape::String),
        ])),
    };
    let mut engine = IbexEngine::new(EngineConfig {
        agent_seed: Some(42),
        ..EngineConfig::default()
    })
    .unwrap()
    .with_fixed_now_ms(1_700_000_000_000)
    .with_turn_host();

    let a = engine
        .call_stateless(&module, "draw", &[Value::Bool(false)], Some(&sig))
        .unwrap();
    assert_eq!(a.entropy_draws, 1);
    assert_eq!(a.clock_reads, 1);

    // Deterministic seeded turn_host call produces identical draw twice without disturbing session RNG.
    let turn = TurnCall {
        host: Rc::new(RefCell::new(EchoHost)),
        pump: "pump".into(),
        entropy_seed: Some(999),
    };
    let s1 = engine
        .call_with_turn_host(&module, "draw", &[Value::Bool(true)], Some(&sig), &turn)
        .unwrap();
    let s2 = engine
        .call_with_turn_host(&module, "draw", &[Value::Bool(true)], Some(&sig), &turn)
        .unwrap();
    assert_eq!(s1.value_bytes, s2.value_bytes);
    assert_eq!(s1.entropy_draws, 1);
    assert_eq!(s1.clock_reads, 1);
    let Value::Record(fields) = Value::from_bytes(&s1.value_bytes).unwrap() else {
        panic!("expected record");
    };
    assert_eq!(fields[2], Value::str("echo:caf\u{00e9}-ascii"));

    // Subsequent ordinary call resumes session RNG cleanly and counts only its own reads.
    let b = engine
        .call_stateless(&module, "draw", &[Value::Bool(false)], Some(&sig))
        .unwrap();
    assert_eq!(b.entropy_draws, 1);
    assert_eq!(b.clock_reads, 1);
    assert_ne!(a.value_bytes, b.value_bytes);
    let mut control = IbexEngine::new(engine.config().clone())
        .unwrap()
        .with_fixed_now_ms(1_700_000_000_000)
        .with_turn_host();
    for actual in [a, b] {
        let expected = control
            .call_stateless(&module, "draw", &[Value::Bool(false)], Some(&sig))
            .unwrap();
        assert_eq!(actual, expected);
    }

    // A cache hit must keep the host's narrower grant limit.
    let mut limited = IbexEngine::new(EngineConfig {
        grant_limit: Some(StatelessGrants {
            clock: false,
            crypto_random: false,
        }),
        ..EngineConfig::default()
    })
    .unwrap();
    for _ in 0..2 {
        let err = limited
            .call_stateless(&module, "draw", &[Value::Bool(false)], Some(&sig))
            .unwrap_err();
        assert!(matches!(err, RuntimeFault::RuntimeError { .. }));
        assert!(err.to_string().contains("crypto.random"), "{err}");
    }
    assert_eq!(
        (limited.template_captures(), limited.template_resets()),
        (1, 2)
    );
}

#[test]
fn argument_marshalling_matches_across_stack_and_heap_arities() {
    let module = compile_module(
        "arities.ts",
        r#"
        export function sum0(): number { return 0; }
        export function sum8(a:number,b:number,c:number,d:number,e:number,f:number,g:number,h:number): number {
            return a + b*2 + c*3 + d*4 + e*5 + f*6 + g*7 + h*8;
        }
        export function sum10(a:number,b:number,c:number,d:number,e:number,f:number,g:number,h:number,i:number,j:number): number {
            return a + b*2 + c*3 + d*4 + e*5 + f*6 + g*7 + h*8 + i*9 + j*10;
        }
        "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let out0 = engine.call_stateless(&module, "sum0", &[], None).unwrap();
    assert_eq!(
        Value::from_bytes(&out0.value_bytes).unwrap(),
        Value::Number(0.0)
    );

    let args8: Vec<Value> = (1..=8).map(|i| Value::Number(i as f64)).collect();
    let out8 = engine
        .call_stateless(&module, "sum8", &args8, None)
        .unwrap();
    let expected8: f64 = (1..=8).map(|i| (i * i) as f64).sum();
    assert_eq!(
        Value::from_bytes(&out8.value_bytes).unwrap(),
        Value::Number(expected8)
    );

    let args10: Vec<Value> = (1..=10).map(|i| Value::Number(i as f64)).collect();
    let out10 = engine
        .call_stateless(&module, "sum10", &args10, None)
        .unwrap();
    let expected10: f64 = (1..=10).map(|i| (i * i) as f64).sum();
    assert_eq!(
        Value::from_bytes(&out10.value_bytes).unwrap(),
        Value::Number(expected10)
    );
}

#[test]
fn local_call_shell_pool_preserves_isolation_across_sequential_concurrent_and_release() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let params10 = [num; 10];
    b.source("run10", &params10, num);
    let ping = b.source("ping", &[], num);
    b.module(ping, ("p", "local/p"), "ping", true, false, "", "", "");
    let src = r#"
        let finish: ((v: number) => void) | null = null;
        let dirty = 0;
        export function run10(a:number,b:number,c:number,d:number,e:number,f:number,g:number,h:number,i:number,j:number) {
            if (dirty !== 0 || (globalThis as any).leaked) throw Error("dirty shell");
            dirty = 1;
            (globalThis as any).leaked = a;
            const total = a+b+c+d+e+f+g+h+i+j;
            __exact_turn_host("local/p#ping", "{}");
            return new Promise<number>(resolve => { finish = (v: number) => resolve(total + v); });
        }
        export function __exactLocalPump() {
            const text = __exact_turn_host("poll", "");
            if (!text) return false;
            finish!(Number(text.slice(3)));
            return true;
        }
    "#;
    let ibc = compile_module("local_pool.ts", src).unwrap().bytes;
    let mut carrier =
        IbexAppCarrier::from_plan(b.finish().unwrap(), ibc, EngineConfig::default()).unwrap();
    let args = Value::list((1..=10).map(|i| Value::Number(i as f64)).collect()).to_bytes();

    // Sequential calls reuse the parked shell cleanly.
    for round in 1..=4 {
        let mut call = carrier.start_local_call("run10", &args);
        let req = call.take_requests().pop().unwrap();
        call.complete(req.id, Ok(Value::Number(round as f64).to_bytes()))
            .unwrap();
        assert_eq!(
            call.take_reply(),
            Some(Reply::Called(Ok(
                Value::Number(55.0 + round as f64).to_bytes()
            )))
        );
    }

    // release_idle_vm drops the parked local shell cleanly.
    assert!(carrier.release_idle_vm());
    assert!(!carrier.release_idle_vm());

    // Overlapping concurrent calls remain isolated even after carrier drops.
    let mut c1 = carrier.start_local_call("run10", &args);
    let mut c2 = carrier.start_local_call("run10", &args);
    let r1 = c1.take_requests().pop().unwrap().id;
    let r2 = c2.take_requests().pop().unwrap().id;
    drop(carrier);
    c2.complete(r2, Ok(Value::Number(20.0).to_bytes())).unwrap();
    c1.complete(r1, Ok(Value::Number(10.0).to_bytes())).unwrap();
    assert_eq!(
        c2.take_reply(),
        Some(Reply::Called(Ok(Value::Number(75.0).to_bytes())))
    );
    assert_eq!(
        c1.take_reply(),
        Some(Reply::Called(Ok(Value::Number(65.0).to_bytes())))
    );
}

#[cfg(feature = "intl")]
#[test]
fn intl_reads_the_locale_before_option_getters_and_reuses_the_output_buffer() {
    let locales = ["en-US", "fr-FR"];
    let blob = exact_js_intl_pack::pack_base(&exact_js_intl_pack::PackFilter {
        locales: Some(&locales),
        calendars: Some(&["gregory"]),
    })
    .unwrap();
    let module = compile_module(
        "intl_order.ts",
        r#"
        export function check(): string {
            const loc = ["en-US"];
            const opts = {
                get style() {
                    loc[0] = "fr-FR";
                    return "currency";
                },
                currency: "USD",
            };
            const nf = new Intl.NumberFormat(loc as any, opts as any);
            const lf = new Intl.ListFormat("en-US", { style: "long", type: "conjunction" });
            const big: string[] = [];
            for (let i = 0; i < 120; i++) big.push("item-payload-" + i);
            const bigLen = lf.format(big).length;
            const small = lf.format(["a", "b"]);
            const rtf = new Intl.RelativeTimeFormat("en-US", { numeric: "auto" });
            return nf.resolvedOptions().locale + "|" + nf.format(12.5) + "|" + bigLen + "|" + small + "|" + rtf.format(-1, "day");
        }
        "#,
    )
    .unwrap();
    let sig = CallSignature {
        args: vec![],
        result: Some(Shape::String),
    };
    let mut engine = IbexEngine::new(EngineConfig::default())
        .unwrap()
        .with_intl_postcard(&blob)
        .unwrap();
    let out = engine
        .call_stateless(&module, "check", &[], Some(&sig))
        .unwrap();
    let val = Value::from_bytes(&out.value_bytes).unwrap();
    let text = val.as_str().expect("expected string");
    assert!(
        text.starts_with("en-US|$12.50|"),
        "ECMA-402 must read locales before options getters: {text}"
    );
    assert!(
        text.ends_with("|a and b|yesterday"),
        "unexpected tail: {text}"
    );
}
