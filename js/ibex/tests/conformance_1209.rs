use exact_js_api::{
    CompiledModule, EngineConfig, ExecutionMode, JsEngine, RuntimeFault, StatelessGrants,
};
use exact_js_ibex::{ActorState, IbexActorRuntime, IbexEngine};
use exact_js_ibex_compile::compile_module;
use exact_plan::Value;

#[test]
fn ibex3_enforces_typeof_process_undefined_and_disables_eval_and_function() {
    let module = compile_module(
        "confinement.js",
        r#"
export function checkConfinement() {
    const processAbsent = typeof process === "undefined";
    let evalBlocked = false;
    try { eval("1 + 1"); } catch (_e) { evalBlocked = true; }
    let fnBlocked = false;
    try { new Function("return 1")(); } catch (_e) { fnBlocked = true; }
    let fetchAbsent = typeof fetch === "undefined";
    let xhrAbsent = typeof XMLHttpRequest === "undefined";
    let idbAbsent = typeof indexedDB === "undefined";
    return processAbsent && evalBlocked && fnBlocked && fetchAbsent && xhrAbsent && idbAbsent;
}
"#,
    )
    .expect("compile confinement module");

    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let outcome = engine
        .call_stateless(&module, "checkConfinement", &[], None)
        .expect("call checkConfinement");
    assert_eq!(
        Value::from_bytes(&outcome.value_bytes).unwrap(),
        Value::Bool(true)
    );
}

/// Admission passes a read of a foreign host global behind its own `typeof` guard
/// (LLP 1192 D3) because the guard is false in every native realm. A realm that
/// defined one of these names would run the read.
#[test]
fn seeded_no_native_realm_defines_a_foreign_host_global() {
    // The names `js/admit` classifies as foreign host globals, then one that exists.
    let names = [
        "window",
        "document",
        "process",
        "global",
        "self",
        "top",
        "parent",
        "frames",
        "opener",
        "content",
        "navigator",
        "localStorage",
        "Array",
    ];
    let probes = names.map(|n| format!(r#"typeof {n} !== "undefined" ? {n}.length : "absent""#));
    let source = format!(
        "export function read() {{ return [{}].join(); }}",
        probes.join(", ")
    );
    let module = compile_module("guards.js", &source).unwrap();
    let expected = Value::str(&format!("{}1", "absent,".repeat(12)));

    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let stateless = engine.call_stateless(&module, "read", &[], None).unwrap();
    assert_eq!(Value::from_bytes(&stateless.value_bytes).unwrap(), expected);

    let mut actor =
        IbexActorRuntime::new(EngineConfig::default(), 1, ExecutionMode::StatefulActor, [])
            .unwrap();
    let instance = actor.instance();
    let (_, turn) = actor
        .call_turn(&instance, &module, "read", &[], None)
        .unwrap();
    assert_eq!(Value::from_bytes(&turn.value_bytes).unwrap(), expected);
}

/// `typeof X.member` evaluates `X`, so it throws where `X` is absent, and admission
/// treats it as a read of `X` (LLP 1192 D3). `compile_module` refuses only the four
/// browser names, so a probe of `process` compiles and shows what the runtime does.
#[test]
fn seeded_typeof_of_a_member_evaluates_an_absent_global() {
    let read = "export function read() { return typeof navigator.userAgent; }";
    assert!(matches!(
        compile_module("probe.js", read),
        Err(RuntimeFault::ForbiddenGlobal { name }) if name == "navigator"
    ));
    let module = compile_module(
        "probes.js",
        r#"
export function member() { return typeof process.env; }
export function bare() { return typeof process; }
export function guarded() {
    return typeof navigator !== "undefined" && typeof navigator.userAgent === "string";
}
"#,
    )
    .unwrap();
    each_native_realm(&module, |call| {
        let fault = call("member").unwrap_err().to_string();
        assert!(
            fault.contains("ReferenceError: process is not defined"),
            "{fault}"
        );
        assert_eq!(call("bare").unwrap(), Value::str("undefined"));
        assert_eq!(call("guarded").unwrap(), Value::Bool(false));
    });
}

/// A package function that reads a refused global, and a package that probes
/// `typeof X.member` of an absent one, are admitted with the read replaced by a throw
/// (LLP 1192 D3). These sources are that rewrite as `js/admit` emits it
/// (`seeded_ungranted_globals_and_lazy_trap_rewrite` holds the text). The error names
/// the global, it is the `ReferenceError` a read of an absent global raises, and a
/// trap that is not reached changes nothing.
#[test]
fn seeded_a_trapped_read_throws_an_error_that_names_the_global() {
    let module = compile_module(
        "trapped.js",
        r#"
export function read() {
    return (()=>{throw new ReferenceError("Native code may not read `navigator`");})().userAgent;
}
export function caught() {
    try {
        return { window: (()=>{throw new ReferenceError("Native code may not read `window`");})(), ok: 1 };
    } catch (error) {
        return error instanceof ReferenceError ? error.message : "another error";
    }
}
export function unreached(flag) {
    return flag ? (()=>{throw new ReferenceError("Native code may not read `navigator`");})().userAgent : "safe";
}
let kind = "absent";
if (typeof navigator !== "undefined") {
    kind = typeof (()=>{throw new ReferenceError("Native code may not read `navigator`");})().userAgent;
}
export function topLevel() { return kind; }
"#,
    )
    .unwrap();
    each_native_realm(&module, |call| {
        let fault = call("read").unwrap_err().to_string();
        assert!(
            fault.contains("ReferenceError: Native code may not read `navigator`"),
            "{fault}"
        );
        let message = Value::str("Native code may not read `window`");
        assert_eq!(call("caught").unwrap(), message);
        assert_eq!(call("unreached").unwrap(), Value::str("safe"));
        assert_eq!(call("topLevel").unwrap(), Value::str("absent"));
    });
}

/// Calls exports of `module` without arguments on the stateless engine, then on an actor.
fn each_native_realm(
    module: &CompiledModule,
    check: impl Fn(&mut dyn FnMut(&str) -> Result<Value, RuntimeFault>),
) {
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    check(&mut |name| {
        let outcome = engine.call_stateless(module, name, &[], None)?;
        Ok(Value::from_bytes(&outcome.value_bytes).unwrap())
    });
    let mut actor =
        IbexActorRuntime::new(EngineConfig::default(), 1, ExecutionMode::StatefulActor, [])
            .unwrap();
    let instance = actor.instance();
    check(&mut |name| {
        let (_, turn) = actor.call_turn(&instance, module, name, &[], None)?;
        Ok(Value::from_bytes(&turn.value_bytes).unwrap())
    });
}

#[test]
fn seeded_url_search_updates_the_same_params_and_both_serializations() {
    let module = compile_module(
        "query.js",
        r#"
        const url = new URL("https://example.test/items?old=1#part");
        const params = url.searchParams;
        export function assign() {
            url.search = "page=2";
            return [url.search, url.href, url.toString(), params === url.searchParams,
                    params.get("page"), params.has("old")].join("|");
        }
        export function edit() {
            const saved = Object.freeze(params);
            url.href = "https://example.test/new?q=a%20b";
            saved.append("page", "2");
            url.hash = "end";
            const changed = url.href;
            url.search = { toString() { url.pathname = "/next"; return "??key=value"; } };
            return [changed, url.href, saved.get("?key")].join("|");
        }
        export function refused() {
            url.href = "https://example.test/items?page=2#part";
            try {
                url.search = "a=b&".repeat(65537);
                return "accepted";
            } catch (error) {
                return [error.name, url.href, params.get("page")].join("|");
            }
        }
        export function replace() {
            url.search = "?q=a b#c&q=+";
            const before = [url.search, params.getAll("q").join(",")];
            url.search = "?";
            const empty = [url.search, url.href, params.size];
            url.search = "";
            return [...before, ...empty, url.href, params.size].join("|");
        }
        "#,
    )
    .unwrap();
    each_native_realm(&module, |call| {
        let href = "https://example.test/items?page=2#part";
        assert_eq!(
            call("assign").unwrap(),
            Value::str(&format!("?page=2|{href}|{href}|true|2|false"))
        );
        assert_eq!(
            call("edit").unwrap(),
            Value::str(concat!(
                "https://example.test/new?q=a+b&page=2#end|",
                "https://example.test/next??key=value#end|value"
            ))
        );
        assert_eq!(
            call("refused").unwrap(),
            Value::str(&format!("RangeError|{href}|2"))
        );
        assert_eq!(
            call("replace").unwrap(),
            Value::str(concat!(
                "?q=a%20b%23c&q=+|a b#c, ||https://example.test/items?#part|0|",
                "https://example.test/items#part|0"
            ))
        );
    });
}

#[test]
fn seeded_url_keeps_query_bytes_until_params_change() {
    let module = compile_module(
        "encoding.js",
        r#"
        export function read() {
            const url = new URL("https://example.test/items?q=a%20b%2Bc~&flag&empty=");
            const params = url.searchParams;
            const before = [url.href, url.toString(), params.toString(), url.toJSON()];
            params.set("empty", "a b");
            const after = [url.href, url.toString(), url.search];
            params.delete("empty");
            params.delete("q");
            params.delete("flag");
            return [...before, ...after, url.href].join("|");
        }
        "#,
    )
    .unwrap();
    let base = "https://example.test/items";
    let original = format!("{base}?q=a%20b%2Bc~&flag&empty=");
    let form = "q=a+b%2Bc%7E&flag=&empty=";
    let changed = format!("{base}?{form}a+b");
    let expected =
        format!("{original}|{original}|{form}|{original}|{changed}|{changed}|?{form}a+b|{base}");
    each_native_realm(&module, |call| {
        assert_eq!(call("read").unwrap(), Value::str(&expected));
    });
}

#[test]
fn ibex3_beta_sdk_pkce_sha256_and_validation_run_deterministically() {
    let module = compile_module(
        "beta_sdk.js",
        r#"
export async function pkceAndValidate(input) {
    if (typeof input !== "string" || input.length < 3) {
        return "invalid";
    }
    const bytes = new Uint8Array(input.length);
    for (let i = 0; i < input.length; i++) bytes[i] = input.charCodeAt(i);
    const digest = await crypto.subtle.digest("SHA-256", bytes);
    const view = new Uint8Array(digest);
    const uuid = crypto.randomUUID();
    return view.length === 32 && uuid.length === 36 ? uuid : "bad";
}
"#,
    )
    .expect("compile beta sdk module")
    .with_grants(StatelessGrants::CRYPTO_RANDOM);

    let cfg = EngineConfig {
        agent_seed: Some(0x1209_0001),
        ..EngineConfig::default()
    };
    let mut e1 = IbexEngine::new(cfg.clone()).unwrap();
    let mut e2 = IbexEngine::new(cfg).unwrap();
    let o1 = e1
        .call_stateless(
            &module,
            "pkceAndValidate",
            &[Value::str("notes-verifier")],
            None,
        )
        .unwrap();
    let o2 = e2
        .call_stateless(
            &module,
            "pkceAndValidate",
            &[Value::str("notes-verifier")],
            None,
        )
        .unwrap();
    assert_eq!(
        o1.value_bytes, o2.value_bytes,
        "seeded verify runs must be deterministic"
    );
    assert_eq!(o1.entropy_draws, 1);
}

#[test]
fn seeded_actor_runtime_fences_epoch_grants_timers_build_taint_and_shutdown() {
    let module = compile_module(
        "actor.js",
        r#"
export function readRand() { return Math.random(); }
export function readClock() { return Date.now(); }
export function echo(x) { return x; }
"#,
    )
    .unwrap()
    .with_grants(StatelessGrants::BOTH);

    // BuildBake refuses both sources of nondeterminism (LLP 1209.001 D1).
    let mut baker = IbexActorRuntime::new(
        EngineConfig {
            agent_seed: Some(7),
            ..EngineConfig::default()
        },
        1,
        ExecutionMode::BuildBake,
        [],
    )
    .unwrap();
    let bake = baker.instance();
    assert!(matches!(
        baker.call_turn(&bake, &module, "readRand", &[], None),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));
    assert!(matches!(
        baker.call_turn(&bake, &module, "readClock", &[], None),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));
    assert!(baker
        .call_turn(&bake, &module, "echo", &[Value::Number(42.0)], None)
        .is_ok());

    // StatefulActor enforces origin grants, epoch fencing, deterministic timers, and D4 shutdown.
    let mut actor = IbexActorRuntime::new(
        EngineConfig {
            agent_seed: Some(99),
            ..EngineConfig::default()
        },
        5,
        ExecutionMode::StatefulActor,
        ["https://api.notes.example".into()],
    )
    .unwrap();
    assert!(actor
        .check_origin_grant("https://api.notes.example/v1/notes")
        .is_ok());
    assert!(actor
        .check_origin_grant("https://api.notes.example:443/v1/notes")
        .is_ok());
    assert!(actor
        .check_origin_grant("HTTPS://API.NOTES.EXAMPLE/v1/notes")
        .is_ok());
    assert!(matches!(
        actor.check_origin_grant("https://api.notes.example:8443/v1/notes"),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));
    assert!(matches!(
        actor.check_origin_grant("https://evil.example/steal"),
        Err(RuntimeFault::ForbiddenGlobal { .. })
    ));

    // Allowed origins themselves are normalized on construction (uppercase + default port).
    let norm_actor = IbexActorRuntime::new(
        EngineConfig::default(),
        6,
        ExecutionMode::StatefulActor,
        ["HTTPS://API.NOTES.EXAMPLE:443".into()],
    )
    .unwrap();
    assert!(norm_actor
        .check_origin_grant("https://api.notes.example/v1")
        .is_ok());
    let queued = norm_actor.instance();
    assert!(matches!(
        actor.call_turn(&queued, &module, "echo", &[Value::Number(1.0)], None),
        Err(RuntimeFault::EngineRetired { .. })
    ));

    let t1 = actor.schedule_timer(50, None, "refresh").unwrap();
    let t2 = actor.schedule_timer(25, Some(25), "heartbeat").unwrap();
    let due1 = actor.advance_clock_ms(30);
    assert_eq!(due1.len(), 1);
    assert_eq!(due1[0].id, t2);
    assert!(actor.cancel_timer(t1));
    let due2 = actor.advance_clock_ms(30);
    assert_eq!(due2.len(), 1);
    assert_eq!(due2[0].id, t2);

    let active = actor.instance();
    let cancelled = actor.begin_shutdown();
    assert_eq!(cancelled, 1);
    assert_eq!(actor.state(), ActorState::Closed);
    assert_eq!(actor.live_vm_count(), 0);
    assert!(matches!(
        actor.call_turn(&active, &module, "echo", &[Value::Number(1.0)], None),
        Err(RuntimeFault::EngineRetired { .. })
    ));
}

#[test]
fn seeded_stateless_calls_require_the_matching_grant() {
    // Compile below admission so every refusal must come from the runtime.
    let module = compile_module(
        "doors.js",
        r#"
        const now = Date.now;
        const uuid = crypto.randomUUID;
        export function pure() { return new Date(Date.UTC(1970,0,1)).getTime() + Date.parse("1970-01-01"); }
        export function clock() { return now(); }
        export function date() { return Date(); }
        export function construct() { return new Date().getTime(); }
        export function internal() { return __ibex_now_ms(); }
        export function random() { return Math.random(); }
        export function id() { return uuid(); }
        export function bytes() { return crypto.getRandomValues(new Uint8Array(1))[0]; }
        export async function digest() {
            return (await crypto.subtle.digest("SHA-256", new Uint8Array(1))).byteLength;
        }
    "#,
    )
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default())
        .unwrap()
        .with_fixed_now_ms(123);
    for grants in [
        StatelessGrants::CLOCK,
        StatelessGrants::CRYPTO_RANDOM,
        StatelessGrants::default(),
    ] {
        let app = module.clone().with_grants(grants);
        let pure = engine.call_stateless(&app, "pure", &[], None).unwrap();
        assert_eq!(
            Value::from_bytes(&pure.value_bytes).unwrap(),
            Value::Number(0.0)
        );
        assert_eq!((pure.clock_reads, pure.entropy_draws), (0, 0));
        for (name, clock) in [
            ("clock", true),
            ("date", true),
            ("construct", true),
            ("internal", true),
            ("random", false),
            ("id", false),
            ("bytes", false),
            ("digest", false),
        ] {
            let result = engine.call_stateless(&app, name, &[], None);
            let allowed = if clock {
                grants.clock
            } else {
                grants.crypto_random
            };
            if allowed {
                let out = result.unwrap();
                assert_eq!(out.clock_reads, u64::from(clock), "{name}");
                assert_eq!(
                    out.entropy_draws,
                    u64::from(!clock && name != "digest"),
                    "{name}"
                );
            } else {
                let err = result.expect_err(name);
                let grant = if clock { "clock" } else { "crypto.random" };
                assert!(err.to_string().contains(grant), "{name}: {err}");
            }
            assert!(engine.last_used_template());
        }
    }
}

#[test]
fn seeded_denial_precedes_initialization_effects_and_preserves_entropy() {
    let config = EngineConfig {
        agent_seed: Some(7),
        grant_limit: Some(StatelessGrants::CLOCK),
        ..Default::default()
    };
    let mut limited = IbexEngine::new(config.clone())
        .unwrap()
        .with_fixed_now_ms(12);
    let app = compile_module(
        "init.js",
        r#"
        const start = Date.now();
        const buf = new Uint8Array([42]);
        let refused = 0;
        try { crypto.getRandomValues(buf); } catch { refused++; }
        try { crypto.randomUUID(); } catch { refused++; }
        try { Math.random(); } catch { refused++; }
        export function run() { return start === Date.now() && refused === 3 && buf[0] === 42; }
    "#,
    )
    .unwrap()
    .with_grants(StatelessGrants::BOTH);
    let mut no_clock = IbexEngine::new(EngineConfig {
        grant_limit: Some(StatelessGrants::CRYPTO_RANDOM),
        ..config.clone()
    })
    .unwrap();
    let err = no_clock
        .verify_callable_exports(&app, &["run".into()])
        .unwrap_err();
    assert!(err.to_string().contains("clock"), "{err}");
    let out = limited.call_stateless(&app, "run", &[], None).unwrap();
    assert!(!limited.last_used_template());
    assert_eq!(
        Value::from_bytes(&out.value_bytes).unwrap(),
        Value::Bool(true)
    );
    assert_eq!((out.clock_reads, out.entropy_draws), (2, 0));

    let mut engine = IbexEngine::new(EngineConfig {
        grant_limit: None,
        ..config
    })
    .unwrap();
    let mut control = IbexEngine::new(engine.config().clone()).unwrap();
    let module = compile_module(
        "uuid.js",
        "export function run() { return crypto.randomUUID(); }",
    )
    .unwrap();
    assert!(engine.call_stateless(&module, "run", &[], None).is_err());
    let granted = module.with_grants(StatelessGrants::CRYPTO_RANDOM);
    assert_eq!(
        engine.call_stateless(&granted, "run", &[], None).unwrap(),
        control.call_stateless(&granted, "run", &[], None).unwrap()
    );
}

#[cfg(any(target_vendor = "apple", target_os = "android", target_os = "linux"))]
#[test]
fn seeded_local_dates_follow_the_device_clock() {
    // Isolate TZ from other tests and from the system zone cache.
    const CHILD: &str = "EXACT_TEST_DATE_ZONE";
    let Ok(zone) = std::env::var(CHILD) else {
        for zone in ["Asia/Singapore", "America/New_York"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "seeded_local_dates_follow_the_device_clock"])
                .env(CHILD, zone)
                .env("TZ", zone)
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && log.contains("1 passed"),
                "{zone} {log}{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    };

    let module = compile_module(
        "app.ts",
        r#"
        export function read(instant: string) {
            const d = new Date(instant);
            return [d.getHours(), d.getUTCHours(), -d.getTimezoneOffset()].join(",");
        }
        export function live() {
            const d = new Date();
            return d.getHours() === (d.getUTCHours() + 8) % 24 && d.getTimezoneOffset() === -480;
        }
        export function transitions() {
            const skipped = new Date(2024, 2, 10, 2, 30);
            const later = new Date("2024-03-10T04:30:00");
            const repeated = new Date(2024, 10, 3, 1, 30);
            return [skipped, later, repeated].map(d => d.toISOString()).join(",");
        }
        "#,
    )
    .unwrap();
    let app = module.clone().with_grants(StatelessGrants::CLOCK);
    let mut engine = IbexEngine::new(EngineConfig::default()).unwrap();
    let call = |engine: &mut IbexEngine, name, args: &[Value]| {
        let result = engine.call_stateless(&app, name, args, None).unwrap();
        assert!(engine.last_used_template());
        Value::from_bytes(&result.value_bytes).unwrap()
    };
    if zone == "Asia/Singapore" {
        let evening = [Value::str("2026-12-17T11:17:00Z")];
        assert_eq!(call(&mut engine, "read", &evening), Value::str("19,11,480"));
        assert_eq!(call(&mut engine, "live", &[]), Value::Bool(true));
        engine.set_fixed_now_ms(Some(0));
        assert_eq!(call(&mut engine, "read", &evening), Value::str("11,11,0"));
        engine.set_fixed_now_ms(None);
        let pure = engine
            .call_stateless(&module, "read", &evening, None)
            .unwrap();
        assert_eq!(pure.clock_reads, 0);
        assert_eq!(
            Value::from_bytes(&pure.value_bytes).unwrap(),
            Value::str("11,11,0")
        );

        let init = compile_module(
            "init.ts",
            r#"const hour = new Date("2026-12-17T11:17:00Z").getHours();
               export function run() { return hour; }"#,
        )
        .unwrap()
        .with_grants(StatelessGrants::CLOCK);
        for _ in 0..2 {
            let result = engine.call_stateless(&init, "run", &[], None).unwrap();
            assert_eq!(
                Value::from_bytes(&result.value_bytes).unwrap(),
                Value::Number(19.)
            );
            assert!(!engine.last_used_template());
            assert_eq!(result.clock_reads, 1);
        }
    } else {
        // The spring gap and autumn fold, on both sides of the transition.
        for (instant, expected) in [
            ("2024-03-10T06:59:59.999Z", "1,6,-300"),
            ("2024-03-10T07:00:00Z", "3,7,-240"),
            ("2024-11-03T05:30:00Z", "1,5,-240"),
            ("2024-11-03T06:30:00Z", "1,6,-300"),
        ] {
            assert_eq!(
                call(&mut engine, "read", &[Value::str(instant)]),
                Value::str(expected)
            );
        }
        assert_eq!(
            call(&mut engine, "transitions", &[]),
            Value::str(
                "2024-03-10T07:30:00.000Z,2024-03-10T08:30:00.000Z,2024-11-03T05:30:00.000Z"
            )
        );
        assert_eq!(engine.template_captures(), 1);
    }
}

#[test]
fn seeded_url_keeps_the_authority_when_components_change() {
    let module = compile_module(
        "authority.js",
        r#"
        export function check() {
            const out = [];
            for (const href of ["https://xn--/", "http://a.b.c.xn--pokxncvks/"]) {
                out.push(URL.canParse(href));
                try { out.push(new URL(href).href); } catch (e) { out.push(e.name); }
            }
            const drive = new URL("/C:/", "file://host/");
            out.push(drive.href, drive.host);
            const u = new URL("https://a.test:8443/items");
            u.port = "\n\t";
            out.push(u.href, u.port);
            u.protocol = "file:";
            out.push(u.protocol);
            u.port = "";
            u.hostname = "xn--";
            out.push(u.hostname, u.origin);
            u.host = "xn--";
            u.protocol = "file:";
            out.push(u.protocol, u.href, u.origin);
            const path = new URL("foo:/p");
            path.pathname = "//p";
            out.push(path.href, path.host, path.pathname);
            const opaque = new URL("data:space ?query");
            opaque.search = "";
            out.push(opaque.href, new URL("///a", "https://b/").href);
            return out.join("|");
        }
        "#,
    )
    .unwrap();
    each_native_realm(&module, |call| {
        assert_eq!(
            call("check").unwrap(),
            Value::str(concat!(
            "true|https://xn--/|true|http://a.b.c.xn--pokxncvks/|file://host/C:/|host|",
            "https://a.test:8443/items|8443|https:|xn--|https://xn--|file:|file://xn--/items|null|",
            "foo:/.//p||//p|data:space%20|https://a/"
        ))
        );
    });
}

#[test]
fn seeded_url_links_cover_indirect_global_access() {
    use exact_plan::code_links;
    let selected = |body: &str| {
        let source = format!("export function check(key) {{ {body} }}");
        let module = compile_module("use.js", &source).unwrap();
        exact_js_ibex::links::for_module(&module.bytes) != code_links::NO_URL
    };
    assert!(!selected("return String(key)"));
    assert_eq!(exact_js_ibex::links::for_module(b""), "");
    assert!(selected("return new URL(key).href"));
    assert!(selected("return new URLSearchParams(key).size"));
    assert!(selected(r"return new U\u0052L(key).href"));
    assert!(selected(
        "const scope = globalThis; return new scope[key]('a')"
    ));
}
