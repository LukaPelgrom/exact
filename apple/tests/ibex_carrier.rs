#![cfg(feature = "ibex-carrier")]

use exact_apple_session::ibex_carrier::{
    exact_ibex_carrier_call, exact_ibex_carrier_create, exact_ibex_carrier_error,
    exact_ibex_carrier_free, exact_ibex_carrier_pump_session, AppleIbexCarrier,
};
use exact_engine_api::Reply;
use exact_js_api::EngineConfig;
use exact_js_ibex_compile::compile_module;
use exact_plan::Value;

const CONTRACT: &str = r#"
component AppleCarrierCheck
  state text = "hello"
  resource count = countChars(text) as shape number else empty()
  view
    text `Count: ${count}`
"#;

const MODULE: &str = r#"
export function countChars(text: string): number {
  if (text === "spin") {
    while (true) {}
  }
  return text.length * 2;
}
"#;

#[test]
fn apple_session_ibex_carrier_executes_precompiled_ibc_and_recovers_from_timeout() {
    let plan_bytes = contract::compile(CONTRACT)
        .expect("compile contract")
        .encode();
    let ibc = compile_module("app.ts", MODULE).expect("compile .ibc");

    // 1. Rust session-owned API + Pair C template bursts + timeout containment recovery.
    let cfg = EngineConfig {
        runaway_timeout_ms: 40,
        ..EngineConfig::default()
    };
    let mut carrier =
        AppleIbexCarrier::open(&plan_bytes, ibc.bytes.clone(), cfg).expect("open apple carrier");
    let args = Value::list(vec![Value::str("exact")]).to_bytes();
    match carrier.call("countChars", &args) {
        Reply::Called(Ok(bytes)) => {
            assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(10.0));
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    let spin_args = Value::list(vec![Value::str("spin")]).to_bytes();
    match carrier.call("countChars", &spin_args) {
        Reply::Called(Err(failure)) => {
            assert!(
                failure.message.contains("time") || failure.message.contains("timeout"),
                "expected timeout fault, got: {}",
                failure.message
            );
        }
        other => panic!("expected timeout refusal, got {other:?}"),
    }

    // Subsequent call automatically replaces the retired runtime and succeeds.
    match carrier.call("countChars", &args) {
        Reply::Called(Ok(bytes)) => {
            assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(10.0));
        }
        other => panic!("expected post-timeout recovery, got {other:?}"),
    }

    // 2. C-ABI entrypoints used by Swift/Obj-C hosts.
    unsafe {
        let handle = exact_ibex_carrier_create(
            plan_bytes.as_ptr(),
            plan_bytes.len(),
            ibc.bytes.as_ptr(),
            ibc.bytes.len(),
        );
        assert!(!handle.is_null());
        let src = b"countChars";
        let mut out_ptr: *const u8 = std::ptr::null();
        let mut out_len: usize = 0;
        let ok = exact_ibex_carrier_call(
            handle,
            src.as_ptr(),
            src.len(),
            args.as_ptr(),
            args.len(),
            &mut out_ptr,
            &mut out_len,
        );
        assert!(ok, "expected C-ABI ibex call to succeed");
        let reply_bytes = std::slice::from_raw_parts(out_ptr, out_len);
        assert_eq!(Value::from_bytes(reply_bytes).unwrap(), Value::Number(10.0));

        let bad_src = b"missingExport";
        let ok_bad = exact_ibex_carrier_call(
            handle,
            bad_src.as_ptr(),
            bad_src.len(),
            args.as_ptr(),
            args.len(),
            &mut out_ptr,
            &mut out_len,
        );
        assert!(!ok_bad);
        let mut err_len = 0;
        let err_ptr = exact_ibex_carrier_error(handle, &mut err_len);
        let err_msg = std::str::from_utf8(std::slice::from_raw_parts(err_ptr, err_len)).unwrap();
        assert!(
            err_msg.contains("missingExport"),
            "unexpected error: {err_msg}"
        );
        assert!(!exact_ibex_carrier_pump_session(
            std::ptr::null_mut(),
            handle
        ));
        exact_ibex_carrier_free(handle);
    }
}

#[test]
fn ibex_carrier_pumps_session_app_calls_end_to_end() {
    use exact_apple_session::{core_engine, Session, DEFAULT_VIEWPORT};
    use exact_engine_api::Platform;
    use exact_scene::Metrics;

    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: (text.chars().count() as f32) * size * 0.6,
                height: size * 1.2,
                baseline: size,
            }
        }
    }

    let plan_bytes = contract::compile(CONTRACT)
        .expect("compile contract")
        .encode();
    let ibc = compile_module("app.ts", MODULE).expect("compile .ibc");
    let engine = core_engine(&plan_bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT).unwrap();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let mut carrier =
        AppleIbexCarrier::open(&plan_bytes, ibc.bytes, EngineConfig::default()).unwrap();

    let delivered = unsafe {
        exact_ibex_carrier_pump_session(
            (&mut session as *mut Session).cast(),
            (&mut carrier as *mut AppleIbexCarrier).cast(),
        )
    };
    assert!(delivered, "expected initial app-source call to be pumped");
    assert!(
        !unsafe {
            exact_ibex_carrier_pump_session(
                (&mut session as *mut Session).cast(),
                (&mut carrier as *mut AppleIbexCarrier).cast(),
            )
        },
        "second pump with no new calls must be idle"
    );
    let rev = session.take().expect("revision after ibex call delivery");
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&rev).unwrap();
    assert!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .any(|(_, t)| t == "Count: 10"),
        "expected delivered ibex answer in scene texts, got {:?}",
        snapshot.tables().sides.texts
    );
}

#[cfg(target_os = "macos")]
#[test]
fn swift_ibex_carrier_host_runs_real_app_ts_off_main_thread() {
    use std::ffi::{c_char, c_void, CString};
    use std::{fs, path::Path, process::Command};

    extern "C" {
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }

    type SwiftVerify = unsafe extern "C" fn(
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        *mut u8,
        usize,
    ) -> isize;

    let plan_bytes = contract::compile(
        "component Notes\n  state body = \"hi\"\n  resource out = formatNote(body) as shape string else empty()\n  view\n    text out\n",
    )
    .expect("compile notes contract")
    .encode();
    let ibc = compile_module(
        "app.ts",
        "let turns = 0;\nexport function formatNote(body: string): string { turns += 1; return `${turns}:${body.toUpperCase()}`; }\n",
    )
    .expect("compile notes app.ts");

    let dir = std::env::temp_dir().join(format!("exact-swift-ibex-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let header = dir.join("Links.h");
    fs::write(
        &header,
        "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\
void *exact_ibex_carrier_create(const uint8_t *plan, size_t plan_len, const uint8_t *ibc, size_t ibc_len);\n\
bool exact_ibex_carrier_call(void *handle, const uint8_t *source, size_t source_len, const uint8_t *args, size_t args_len, const uint8_t **out_ptr, size_t *out_len);\n\
const uint8_t *exact_ibex_carrier_error(void *handle, size_t *out_len);\n\
void exact_ibex_carrier_free(void *handle);\n\
void *exact_mac_calls_start(const uint8_t *, size_t, const uint8_t *, size_t, const char *, void *, void (*)(void *, bool), void (*)(void *));\n\
bool exact_mac_calls_pump(void *, void *);\n\
void exact_mac_calls_close(void *);\n",
    )
    .unwrap();
    let harness = dir.join("Harness.swift");
    fs::write(
        &harness,
        "import Foundation\n\
func installIbexHTTP(_ worker: UnsafeMutableRawPointer) -> UnsafeMutableRawPointer? { worker }\n\
final class SessionView: NSObject {\n\
  func transferIbexImports(_: UnsafeMutableRawPointer?) -> Bool { false }\n\
  func dispatchIbexImports() {}\n\
  func refuse(_: String) {}\n\
  func take() {}\n\
}\n\
@_cdecl(\"exact_swift_verify_ibex_carrier\")\n\
public func exactSwiftVerifyIbexCarrier(\n\
  _ planPtr: UnsafePointer<UInt8>, _ planLen: Int,\n\
  _ ibcPtr: UnsafePointer<UInt8>, _ ibcLen: Int,\n\
  _ argsPtr: UnsafePointer<UInt8>, _ argsLen: Int,\n\
  _ outPtr: UnsafeMutablePointer<UInt8>, _ outCap: Int\n\
) -> Int {\n\
  let plan = Data(bytes: planPtr, count: planLen)\n\
  let ibc = Data(bytes: ibcPtr, count: ibcLen)\n\
  let host = IbexCarrierHost(plan: plan, ibc: ibc)\n\
  let args = Data(bytes: argsPtr, count: argsLen)\n\
  guard let first = try? host.callSync(\"formatNote\", args: args),\n\
        let second = try? host.callSync(\"formatNote\", args: args),\n\
        first == second, first.count <= outCap\n\
  else { host.close(); return -1 }\n\
  do { _ = try host.callSync(\"missingExport\", args: args); host.close(); return -2 } catch {}\n\
  host.close()\n\
  do { _ = try host.callSync(\"formatNote\", args: args); return -3 } catch {}\n\
  let owner = NSObject()\n\
  IbexCarrierHost.attach(host, to: owner)\n\
  guard IbexCarrierHost.attached(to: owner) === host else { return -4 }\n\
  host.reload(plan: plan, ibc: ibc)\n\
  guard (try? host.callSync(\"formatNote\", args: args)) == first else { return -5 }\n\
  IbexCarrierHost.detach(from: owner)\n\
  guard IbexCarrierHost.attached(to: owner) == nil else { return -6 }\n\
  guard (try? host.callSync(\"formatNote\", args: args)) == nil else { return -7 }\n\
  first.copyBytes(to: outPtr, count: first.count)\n\
  return first.count\n\
}\n",
    )
    .unwrap();

    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let swift_host = manifest.join("swift/IbexCarrier.swift");
    let worker = manifest.join("native-views/AppWorker.swift");
    let cache = manifest.join("../target/swift-cache");
    let library = dir.join("ibex_host.dylib");
    let s = |p: &Path| p.display().to_string();
    let out = Command::new("xcrun")
        .args([
            "swiftc",
            "-emit-library",
            "-parse-as-library",
            "-module-name",
            "ExactIbexHostCheck",
            "-Xlinker",
            "-undefined",
            "-Xlinker",
            "dynamic_lookup",
        ])
        .args(["-import-objc-header", &s(&header)])
        .args(["-module-cache-path", &s(&cache), "-o", &s(&library)])
        .args([s(&worker), s(&swift_host), s(&harness)])
        .output()
        .expect("xcrun swiftc runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let args = Value::list(vec![Value::str("hello")]).to_bytes();
    let mut reply = vec![0u8; 256];
    let n = unsafe {
        let handle = dlopen(CString::new(s(&library)).unwrap().as_ptr(), 2);
        if handle.is_null() {
            let err = dlerror();
            let msg = if err.is_null() {
                "unknown dlopen error".to_owned()
            } else {
                std::ffi::CStr::from_ptr(err).to_string_lossy().into_owned()
            };
            panic!("Swift ibex dylib loads: {msg}");
        }
        let sym = dlsym(
            handle,
            CString::new("exact_swift_verify_ibex_carrier")
                .unwrap()
                .as_ptr(),
        );
        assert!(!sym.is_null(), "Swift ibex entrypoint resolves");
        let verify: SwiftVerify = std::mem::transmute(sym);
        verify(
            plan_bytes.as_ptr(),
            plan_bytes.len(),
            ibc.bytes.as_ptr(),
            ibc.bytes.len(),
            args.as_ptr(),
            args.len(),
            reply.as_mut_ptr(),
            reply.len(),
        )
    };
    let _ = fs::remove_dir_all(&dir);
    assert!(n > 0, "Swift IbexCarrierHost verification failed: {n}");
    assert_eq!(
        Value::from_bytes(&reply[..n as usize]).unwrap(),
        Value::str("1:HELLO")
    );
}

#[test]
fn chained_http_reply_triggers_dependent_ibex_carrier_resource_and_applier_pumps_in_take() {
    use exact_engine_api::{Engine, Reply};

    unsafe extern "C" fn measure_stub(
        _: *const u8,
        len: usize,
        _: f32,
        _: f32,
        out: *mut exact_scene::Metrics,
    ) {
        *out = exact_scene::Metrics {
            width: (len as f32) * 8.0,
            height: 20.0,
            baseline: 16.0,
        };
    }

    let contract_src = r#"
type Payload = {
  count: number,
}
type Summary = {
  label: string,
}
source fetchCount() -> Payload:
  url "http://127.0.0.1:4747/count"

component App:
  resource payload = fetchCount() as shape Payload else empty()
  resource summary = formatCount(payload.count) as shape Summary else empty()
  view:
    text summary.label
"#;
    let ts_src = r#"
export function formatCount(count: number): { label: string } {
  return { label: `items=${count}` };
}
"#;
    let plan_bytes = contract::compile(contract_src).expect("compile").encode();
    let ibc = compile_module("app.ts", ts_src).expect("compile ibc");
    let raw = unsafe {
        exact_apple_session::exact_session_create(
            plan_bytes.as_ptr(),
            plan_bytes.len(),
            1,
            390.0,
            844.0,
            16.0,
            Some(measure_stub),
            std::ptr::null_mut(),
        )
    };
    assert!(!raw.is_null());
    let session = unsafe { &mut *raw.cast::<exact_apple_session::Session>() };
    assert!(session.open("/"));
    let mut carrier =
        AppleIbexCarrier::open(&plan_bytes, ibc.bytes, EngineConfig::default()).unwrap();

    // Initial pump answers formatCount(0) before HTTP arrives.
    assert!(exact_apple_session::ibex_carrier::pump_session_calls(
        session,
        &mut carrier
    ));
    let rev1 = session.take().expect("initial revision");
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&rev1).unwrap();
    assert!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .any(|(_, t)| t == "items=0"),
        "expected initial ibex output 'items=0', got {:?}",
        snapshot.tables().sides.texts
    );
    let ack1 = exact_engine_api::Acknowledgement {
        session: rev1.header.session,
        revision: rev1.header.revision,
        generation: rev1.header.generation,
    };
    assert!(session.acknowledge_revision(ack1));

    // Deliver the async HTTP reply; this schedules a chained app-source call to formatCount(7).
    let work = session.engine().unwrap().take_work();
    assert_eq!(work.len(), 1);
    let verdict = session.engine().unwrap().deliver(
        &work[0].capability,
        Reply::Response {
            status: 200,
            headers: vec![],
            body: br#"{"count":7}"#.to_vec(),
        },
    );
    assert_eq!(verdict, exact_engine_api::Verdict::Accepted);

    // Pumping ibex-carrier before taking the next revision answers the chained call.
    assert!(
        exact_apple_session::ibex_carrier::pump_session_calls(session, &mut carrier),
        "dependent app.ts resource must be pumped after HTTP delivery"
    );
    let rev2 = session
        .take()
        .expect("revision after HTTP + chained ibex pump");
    assert!(rev2.header.revision > rev1.header.revision);
    snapshot.apply(&rev2).unwrap();
    assert!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .any(|(_, t)| t == "items=7"),
        "expected chained ibex output 'items=7' after HTTP delivery, got {:?}",
        snapshot.tables().sides.texts
    );

    // Source contract: ApplierTake.swift must call pumpIbexCarrier(self) inside take() after the
    // acknowledgement/session guard, rearm the host wake unconditionally afterward (so newly
    // enabled tasks are armed even without a visual revision), and run before both
    // exact_canvas_take and exact_session_take.
    let applier_take = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/swift/ApplierTake.swift"
    ))
    .unwrap();
    let take_body = applier_take
        .split("func take() {")
        .nth(1)
        .expect("func take()");
    let guard_pos = take_body
        .find("guard acknowledgement == nil, let session = session else")
        .expect("take() must guard acknowledgement and session");
    let pump_pos = take_body
        .find("pumpIbexCarrier(self)")
        .expect("take() must pump ibex carrier");
    let canvas_take_pos = take_body
        .find("exact_canvas_take(session)")
        .expect("exact_canvas_take(session)");
    let session_take_pos = take_body
        .find("exact_session_take(session)")
        .expect("exact_session_take(session)");
    let between_pump_and_take = &take_body[pump_pos..canvas_take_pos];
    let post_pump_rearm = between_pump_and_take.contains("rearmWakeIfClock()")
        || between_pump_and_take.contains("wake.rearm(self)");
    assert!(
        guard_pos < pump_pos
            && pump_pos < canvas_take_pos
            && pump_pos < session_take_pos
            && post_pump_rearm,
        "pumpIbexCarrier(self) must run after acknowledgement/session guard, rearm wake after pump, and run before exact_canvas_take / exact_session_take"
    );

    unsafe {
        exact_apple_session::exact_session_free(raw);
    }
}

#[cfg(any(target_os = "macos", feature = "app-modules"))]
fn worker_session(plan: &[u8]) -> exact_apple_session::Session {
    use exact_apple_session::{core_engine, Session, DEFAULT_VIEWPORT};
    use exact_engine_api::Platform;
    use exact_scene::Metrics;

    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: text.len() as f32 * size,
                height: size,
                baseline: size,
            }
        }
    }
    Session::prepared::<true>(core_engine(plan, 1, Box::new(Fixed), DEFAULT_VIEWPORT).unwrap())
        .unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn mac_worker_wakes_the_owner_and_delivers_a_typed_reply() {
    use exact_apple_session::{
        mac_calls::{
            exact_mac_calls_close, exact_mac_calls_idle, exact_mac_calls_pump,
            exact_mac_calls_start,
        },
        Session,
    };
    use std::{ffi::c_void, sync::mpsc, thread, time::Duration};

    type Signal = mpsc::Sender<thread::ThreadId>;
    unsafe extern "C" fn wake(ctx: *mut c_void, _refused: bool) {
        let _ = (&*ctx.cast::<Signal>()).send(thread::current().id());
    }
    unsafe extern "C" fn release(ctx: *mut c_void) {
        drop(Box::from_raw(ctx.cast::<Signal>()));
    }

    let plan = contract::compile(CONTRACT).unwrap().encode();
    let ibc = compile_module("app.ts", MODULE).unwrap().bytes;
    let (tx, rx) = mpsc::channel::<thread::ThreadId>();
    let worker = unsafe {
        exact_mac_calls_start(
            plan.as_ptr(),
            plan.len(),
            ibc.as_ptr(),
            ibc.len(),
            std::ptr::null(),
            Box::into_raw(Box::new(tx)).cast(),
            wake,
            release,
        )
    };
    assert!(!worker.is_null());
    let mut session = worker_session(&plan);
    let ptr = (&mut session as *mut Session).cast();
    let pump = || assert!(unsafe { exact_mac_calls_pump(worker, ptr) });
    assert!(unsafe { exact_mac_calls_idle(worker) });
    pump();
    assert!(!unsafe { exact_mac_calls_idle(worker) });
    let worker_id = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_ne!(worker_id, thread::current().id());
    pump();
    pump();
    assert!(unsafe { exact_mac_calls_idle(worker) });
    unsafe { exact_mac_calls_close(worker) };
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    // A corrupt update must signal launch failure before any app call is requested.
    unsafe extern "C" fn refused(ctx: *mut c_void, failed: bool) {
        if failed {
            wake(ctx, failed)
        }
    }
    let (tx, rx) = mpsc::channel::<thread::ThreadId>();
    let bad = unsafe {
        exact_mac_calls_start(
            plan.as_ptr(),
            plan.len(),
            ibc.as_ptr(),
            1,
            std::ptr::null(),
            Box::into_raw(Box::new(tx)).cast(),
            refused,
            release,
        )
    };
    assert!(!bad.is_null());
    let result = rx.recv_timeout(Duration::from_secs(5));
    unsafe { exact_mac_calls_close(bad) };
    result.expect("invalid bytecode must not count as a healthy launch");
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&session.take().unwrap()).unwrap();
    assert!(snapshot
        .tables()
        .sides
        .texts
        .values()
        .any(|(_, s)| s == "Count: 10"));
}

#[cfg(feature = "app-modules")]
mod native {
    use exact_apple_session::{app_modules::exact_app_modules_take, Session};
    use std::ffi::c_void;

    type Starts = Vec<(u64, Vec<u8>)>;
    unsafe extern "C" fn start(
        ctx: *mut c_void,
        id: u64,
        _: u64,
        _: u64,
        _: u64,
        _: bool,
        _: u32,
        _: u32,
        target: *const u8,
        len: usize,
        _: *const u8,
        _: usize,
    ) {
        let name = std::slice::from_raw_parts(target, len).to_vec();
        (*ctx.cast::<Starts>()).push((id, name));
    }
    unsafe extern "C" fn cancel(ctx: *mut c_void, id: u64) {
        (*ctx.cast::<Starts>()).push((id, b"cancelled".to_vec()));
    }
    pub(super) fn raw(session: &mut Session) -> *mut c_void {
        (session as *mut Session).cast()
    }
    pub(super) fn take(session: &mut Session) -> Starts {
        let mut starts = Starts::new();
        let ctx = (&mut starts as *mut Starts).cast();
        unsafe { exact_app_modules_take(raw(session), ctx, false, start, cancel) };
        starts
    }
}

#[cfg(feature = "app-modules")]
#[test]
fn swift_refusals_expose_only_public_codes_and_adapter_messages_to_contract() {
    use exact_apple_session::app_modules::exact_app_modules_reply;
    use exact_engine_api::Acknowledgement;
    use exact_plan::{builder::PlanBuilder, SourcesId};

    let source = r#"
component App:
  resource item = read() as shape string else empty()
  view:
    text (match failure(item) { case some(f) => `${f.code}|${f.message}`, case none => "pending" })
"#;
    let mut plan = PlanBuilder::from_plan(contract::compile(source).unwrap());
    plan.module(
        SourcesId(0),
        ("probe", "local/probe"),
        "read",
        false,
        false,
        "",
        "",
        "",
    );
    let plan = plan.finish().unwrap().encode();
    let generic = "native provider declined the request";
    for (body, code, message) in [
        ("busy", "busy", generic),
        ("invalidArgument", "invalidArgument", generic),
        ("busy: private", "error", generic),
        ("unsafeInteger", "error", generic),
        ("unsafeInteger\0Field rows[].id", "error", "Field rows[].id"),
        ("", "error", generic),
    ] {
        let expected = format!("{code}|{message}");
        let mut session = worker_session(&plan);
        let mut scene = exact_scene::Snapshot::default();
        let revision = session.take().unwrap();
        scene.apply(&revision).unwrap();
        assert!(session.acknowledge_revision(Acknowledgement {
            session: revision.header.session,
            revision: revision.header.revision,
            generation: revision.header.generation,
        }));
        let [(ticket, target)] = native::take(&mut session).try_into().unwrap();
        assert_eq!(target, b"local/probe.read");
        let reply = |session: &mut _| unsafe {
            exact_app_modules_reply(
                native::raw(session),
                ticket,
                false,
                body.as_ptr(),
                body.len(),
            )
        };
        assert!(reply(&mut session));
        assert!(!reply(&mut session));
        scene.apply(&session.take().unwrap()).unwrap();
        let texts = &scene.tables().sides.texts;
        assert!(
            texts.values().any(|(_, s)| *s == expected),
            "{body}: {texts:?}"
        );
    }
}

#[cfg(feature = "app-modules")]
#[test]
fn nested_imports_finish_while_the_scene_and_ordinary_replies_wait() {
    use exact_apple_session::{
        app_modules::{exact_app_modules_live, exact_app_modules_reply},
        mac_calls::{
            exact_mac_calls_close, exact_mac_calls_idle, exact_mac_calls_pump,
            exact_mac_calls_start, exact_mac_calls_transfer,
        },
    };
    use exact_engine_api::{Acknowledgement, Engine};
    use exact_plan::{builder::PlanBuilder, TypeKind};
    use native::{raw, take};
    use std::{ffi::c_void, ptr::null_mut, sync::mpsc, time::Duration};

    type Signal = mpsc::Sender<bool>;
    unsafe extern "C" fn wake(ctx: *mut c_void, refused: bool) {
        let _ = (&*ctx.cast::<Signal>()).send(refused);
    }
    unsafe extern "C" fn release(ctx: *mut c_void) {
        drop(Box::from_raw(ctx.cast::<Signal>()));
    }
    let contract = r#"
component App:
  resource label = title() as shape string else empty()
  resource count = write() as shape number else empty()
  view:
    text `${label}: ${count}`
"#;
    let mut builder = PlanBuilder::from_plan(contract::compile(contract).unwrap());
    let number = builder.primitive(TypeKind::Number);
    let stamp = builder.source("stamp", &[], number);
    builder.module(
        stamp,
        ("probe", "local/probe"),
        "stamp",
        true,
        false,
        "",
        "",
        "",
    );
    let plan = builder.finish().unwrap().encode();
    // The local import bridge needs only one outstanding promise for this loop.
    let source = r#"
let finish;
function stamp() {
  __exact_turn_host("local/probe#stamp", "{}");
  return new Promise(resolve => { finish = resolve; });
}
export function __exactLocalPump() {
  const reply = __exact_turn_host("poll", "");
  if (!reply) return false;
  finish(Number(reply.slice(reply.indexOf(":+") + 2)));
  return true;
}
export function title() { return "Saved"; }
export async function write() {
  let total = 0;
  for (let i = 0; i < 6; i++) total += await stamp();
  return total;
}
"#;
    let ibc = compile_module("app.ts", source).unwrap().bytes;
    let mut session = worker_session(&plan);
    let (tx, rx) = mpsc::channel::<bool>();
    let worker = unsafe {
        exact_mac_calls_start(
            plan.as_ptr(),
            plan.len(),
            ibc.as_ptr(),
            ibc.len(),
            null_mut(),
            Box::into_raw(Box::new(tx)).cast(),
            wake,
            release,
        )
    };
    assert!(!worker.is_null());
    let wait = || assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(false));
    assert!(take(&mut session).is_empty());
    assert!(!unsafe {
        exact_apple_session::mac_calls::take_worker_modules(worker, |_| {
            panic!("an idle worker locked the module inbox")
        })
    });
    assert!(!unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
    assert!(unsafe { exact_mac_calls_pump(worker, raw(&mut session)) });
    let revision = session.take().unwrap();
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&revision).unwrap();
    let before = session.engine().unwrap().next_turn_index();

    // The first wake also carries title's ordinary reply. No engine pump until acknowledgement.
    for value in 1..=6 {
        wait();
        assert!(!unsafe { exact_mac_calls_transfer(worker, null_mut()) });
        assert!(unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
        assert!(!unsafe { exact_mac_calls_transfer(null_mut(), raw(&mut session)) });
        // The last normal pump can leave an import in the inbox ahead of its wake.
        assert!(unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
        let starts = take(&mut session);
        let [(id, target)] = starts.as_slice() else {
            panic!("expected one import at step {value}, got {starts:?}");
        };
        assert_eq!(target, b"local/probe.stamp");
        assert!(unsafe { exact_app_modules_live(raw(&mut session), *id) });
        let body = value.to_string();
        assert!(!unsafe {
            exact_app_modules_reply(raw(&mut session), *id, true, body.as_ptr(), body.len())
        });
        assert!(!unsafe { exact_app_modules_live(raw(&mut session), *id) });
        assert_eq!(session.engine().unwrap().next_turn_index(), before);
    }
    wait();
    assert!(!unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
    assert!(!unsafe { exact_mac_calls_idle(worker) });
    assert_eq!(session.engine().unwrap().next_turn_index(), before);
    assert!(session.acknowledge_revision(Acknowledgement {
        session: revision.header.session,
        revision: revision.header.revision,
        generation: revision.header.generation,
    }));
    assert!(unsafe { exact_mac_calls_pump(worker, raw(&mut session)) });
    assert!(unsafe { exact_mac_calls_idle(worker) });
    unsafe { exact_mac_calls_close(worker) };
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    // close clears the Swift handle. A late wake must never use the freed address.
    assert!(!unsafe { exact_mac_calls_transfer(null_mut(), raw(&mut session)) });
    snapshot.apply(&session.take().unwrap()).unwrap();
    assert!(snapshot
        .tables()
        .sides
        .texts
        .values()
        .any(|(_, text)| text == "Saved: 21"));
}

#[cfg(feature = "app-modules")]
#[test]
fn background_local_calls_support_concurrent_promises_errors_and_cancellation() {
    use exact_apple_session::ibex_carrier::{
        exact_ibex_carrier_call_local, exact_ibex_local_bridge_cancel,
        exact_ibex_local_bridge_complete, exact_ibex_local_bridge_create,
        exact_ibex_local_bridge_free,
    };
    use exact_plan::{builder::PlanBuilder, TypeKind};
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    let contract = r#"
component App:
  resource r1 = bgConcurrent() as shape bool else empty()
  resource r2 = bgCatchError() as shape bool else empty()
  resource r3 = bgBadReply() as shape bool else empty()
  resource r4 = bgWrongType() as shape bool else empty()
  resource r5 = bgExpire() as shape bool else empty()
  resource r6 = bgUncaught() as shape bool else empty()
  view:
    text `${r1 ? "1" : "0"}${r2 ? "1" : "0"}${r3 ? "1" : "0"}${r4 ? "1" : "0"}${r5 ? "1" : "0"}${r6 ? "1" : "0"}`
"#;
    let mut builder = PlanBuilder::from_plan(contract::compile(contract).unwrap());
    let str_ty = builder.primitive(TypeKind::String);
    let req_ty = builder.record("FetchArgs", &[("key", str_ty)]);
    let fetch_src = builder.source("fetch", &[req_ty], str_ty);
    builder.module(
        fetch_src,
        ("probe", "local/probe"),
        "fetch",
        true,
        false,
        "",
        "",
        "",
    );
    let plan = builder.finish().unwrap().encode();
    let source = r#"
const waiting = new Map();
function fetchLocal(options) {
  const id = __exact_turn_host("local/probe#fetch", JSON.stringify(options));
  return new Promise((resolve, reject) => { waiting.set(id, { resolve, reject }); });
}
export function __exactLocalPump() {
  const reply = __exact_turn_host("poll", "");
  if (!reply) return false;
  const colon = reply.indexOf(":");
  const id = reply.slice(0, colon);
  const entry = waiting.get(id);
  if (!entry) return true;
  waiting.delete(id);
  if (reply[colon + 1] === "+") entry.resolve(JSON.parse(reply.slice(colon + 2)));
  else {
    const coded = reply[colon + 1] === "!";
    const split = coded ? reply.indexOf(" ", colon + 2) : colon + 1;
    const error = new Error(reply.slice(split + 1));
    if (coded) error.code = reply.slice(colon + 2, split);
    entry.reject(error);
  }
  return true;
}
export async function bgConcurrent() {
  const [a, b] = await Promise.all([fetchLocal({ key: "a" }), fetchLocal({ key: "b" })]);
  return a === "val-a" && b === "val-b";
}
export async function bgCatchError() {
  for (const key of ["fail", "busy", "invalidArgument"]) {
    try { await fetchLocal({ key }); return false; }
    catch (e) {
      if (e.message !== "native provider declined the request") throw e;
      if (e.code !== (key === "fail" ? undefined : key)) return false;
    }
  }
  return true;
}
export async function bgUncaught() {
  await fetchLocal({ key: "fail" });
  return true;
}
export async function bgBadReply() {
  await fetchLocal({ key: "bad-json" });
  return true;
}
export async function bgWrongType() {
  await fetchLocal({ key: "wrong-type" });
  return true;
}
export async function bgExpire() {
  await fetchLocal({ key: "hang" });
  return true;
}
"#;
    let ibc = compile_module("app.ts", source).unwrap().bytes;

    struct DispatchCtx {
        bridge: usize,
        started: Arc<Mutex<Vec<(u64, String, String)>>>,
        delivered: Arc<Mutex<Vec<u64>>>,
        pending_a: Mutex<Option<u64>>,
        hang_tx: Option<std::sync::mpsc::Sender<u64>>,
    }
    unsafe extern "C" fn on_start(
        ctx: *mut c_void,
        id: u64,
        target_ptr: *const u8,
        target_len: usize,
        args_ptr: *const u8,
        args_len: usize,
    ) {
        let state = &*(ctx as *const DispatchCtx);
        let target = std::str::from_utf8(std::slice::from_raw_parts(target_ptr, target_len))
            .unwrap()
            .to_owned();
        let args = std::str::from_utf8(std::slice::from_raw_parts(args_ptr, args_len))
            .unwrap()
            .to_owned();
        state
            .started
            .lock()
            .unwrap()
            .push((id, target, args.clone()));
        let bridge = state.bridge as *mut c_void;
        if args.contains("\"a\"") {
            *state.pending_a.lock().unwrap() = Some(id);
        } else if args.contains("\"b\"") {
            // Deterministically deliver B before A with zero sleeps.
            let body_b = b"\"val-b\"";
            state.delivered.lock().unwrap().push(id);
            exact_ibex_local_bridge_complete(bridge, id, true, body_b.as_ptr(), body_b.len());
            if let Some(id_a) = state.pending_a.lock().unwrap().take() {
                let body_a = b"\"val-a\"";
                state.delivered.lock().unwrap().push(id_a);
                exact_ibex_local_bridge_complete(bridge, id_a, true, body_a.as_ptr(), body_a.len());
            }
        } else if args.contains("\"bad-json\"") {
            let bad = b"not-json";
            exact_ibex_local_bridge_complete(bridge, id, true, bad.as_ptr(), bad.len());
        } else if args.contains("\"wrong-type\"") {
            let wrong = b"123";
            exact_ibex_local_bridge_complete(bridge, id, true, wrong.as_ptr(), wrong.len());
        } else if args.contains("\"hang\"") {
            if let Some(tx) = &state.hang_tx {
                let _ = tx.send(id);
            }
        } else {
            let body: &[u8] = match args.as_str() {
                r#"{"key":"busy"}"# => b"busy",
                r#"{"key":"invalidArgument"}"# => b"invalidArgument",
                _ => b"busy: /private/WAKE_PATH/db SELECT WAKE_SQL",
            };
            exact_ibex_local_bridge_complete(bridge, id, false, body.as_ptr(), body.len());
        }
    }

    let empty_args = Value::list(vec![]).to_bytes();
    unsafe {
        let handle = exact_ibex_carrier_create(plan.as_ptr(), plan.len(), ibc.as_ptr(), ibc.len());
        assert!(!handle.is_null());

        let run = |name: &str,
                   precancel: bool,
                   cancel_on_hang: bool|
         -> (bool, Vec<u8>, String, Vec<(u64, String, String)>, Vec<u64>) {
            let bridge = exact_ibex_local_bridge_create();
            if precancel {
                exact_ibex_local_bridge_cancel(bridge);
            }
            let started = Arc::new(Mutex::new(Vec::new()));
            let delivered = Arc::new(Mutex::new(Vec::new()));
            let (hang_tx, hang_rx) = std::sync::mpsc::channel();
            let bridge_addr = bridge as usize;
            let cancel_thread = cancel_on_hang.then(|| {
                std::thread::spawn(move || {
                    let hang_id = hang_rx.recv_timeout(Duration::from_secs(5));
                    exact_ibex_local_bridge_cancel(bridge_addr as *mut c_void);
                    if let Ok(id) = hang_id {
                        let late = b"\"late\"";
                        exact_ibex_local_bridge_complete(
                            bridge_addr as *mut c_void,
                            id,
                            true,
                            late.as_ptr(),
                            late.len(),
                        );
                    }
                    hang_id.is_ok()
                })
            });
            let ctx = DispatchCtx {
                bridge: bridge_addr,
                started: Arc::clone(&started),
                delivered: Arc::clone(&delivered),
                pending_a: Mutex::new(None),
                hang_tx: cancel_on_hang.then_some(hang_tx),
            };
            let mut out_ptr: *const u8 = std::ptr::null();
            let mut out_len = 0;
            let ok = exact_ibex_carrier_call_local(
                handle,
                bridge,
                name.as_ptr(),
                name.len(),
                empty_args.as_ptr(),
                empty_args.len(),
                (&ctx as *const DispatchCtx).cast_mut().cast(),
                on_start,
                &mut out_ptr,
                &mut out_len,
            );
            let saw_hang = cancel_thread.map(|t| t.join().unwrap()).unwrap_or(false);
            if cancel_on_hang {
                assert!(saw_hang, "hang request never started before timeout");
            }
            let bytes = if ok && !out_ptr.is_null() && out_len > 0 {
                std::slice::from_raw_parts(out_ptr, out_len).to_vec()
            } else {
                Vec::new()
            };
            let mut err_len = 0;
            let err_ptr = exact_ibex_carrier_error(handle, &mut err_len);
            let err = if !err_ptr.is_null() && err_len > 0 {
                std::str::from_utf8(std::slice::from_raw_parts(err_ptr, err_len))
                    .unwrap()
                    .to_owned()
            } else {
                String::new()
            };
            exact_ibex_local_bridge_cancel(bridge);
            exact_ibex_local_bridge_free(bridge);
            let started_list = started.lock().unwrap().clone();
            let delivered_list = delivered.lock().unwrap().clone();
            (ok, bytes, err, started_list, delivered_list)
        };

        let (ok, bytes, err, started, delivered) = run("bgConcurrent", false, false);
        assert!(ok, "concurrent calls failed: {err}");
        assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Bool(true));
        assert_eq!(started.len(), 2);
        assert_eq!(delivered, vec![started[1].0, started[0].0]);

        let (ok, _, err, _, _) = run("bgUncaught", false, false);
        assert!(!ok, "an uncaught refusal must fail the wake");
        assert!(
            err.contains("native provider declined the request"),
            "{err}"
        );
        assert!(
            !err.contains("WAKE_"),
            "carrier log includes provider detail: {err}"
        );

        let (ok, bytes, err, _, _) = run("bgCatchError", false, false);
        assert!(ok, "caught provider error failed: {err}");
        assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Bool(true));

        let (ok, _, err, started, _) = run("bgBadReply", false, false);
        assert!(!ok, "malformed JSON reply must fail");
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].1, "local/probe.fetch");
        assert!(started[0].2.contains("bad-json"), "{started:?}");
        assert!(!err.is_empty());

        let (ok, _, err, started, _) = run("bgWrongType", false, false);
        assert!(!ok, "wrong-type JSON reply must fail");
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].1, "local/probe.fetch");
        assert!(started[0].2.contains("wrong-type"), "{started:?}");
        assert!(
            err.to_lowercase().contains("string"),
            "expected string shape error, got: {err}"
        );

        let (ok, _, err, started, _) = run("bgExpire", false, true);
        assert!(!ok, "expired wake must fail");
        assert!(err.contains("expired"), "unexpected error: {err}");
        assert_eq!(started.len(), 1);

        let (ok, _, err, started, _) = run("bgConcurrent", true, false);
        assert!(!ok, "pre-cancelled wake must fail");
        assert!(err.contains("expired"), "unexpected error: {err}");
        assert_eq!(started.len(), 0);

        exact_ibex_carrier_free(handle);
    }
}
