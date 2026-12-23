//! An app's `exact:http` import, bound under the `net.fetch` lines its bytecode carries and
//! sending only while an action's `send` runs its declared operation.
use exact_engine_api::{reply_authority::ReplyEpoch, Call, CapabilityInfo, Recovery, Reply};
use exact_js_api::EngineConfig;
use exact_js_ibex::capsec_carriers::{CarrierError, HttpRequest, HttpResponse, HttpTransport};
use exact_js_ibex::IbexAppCarrier;
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{TypeKind, Value};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Recorded(Mutex<Vec<HttpRequest>>);

/// Every byte value, so a lossy text conversion anywhere on the way changes it.
fn every_byte() -> Vec<u8> {
    (0..=255).collect()
}

impl HttpTransport for Recorded {
    fn resolve_ips(&self, _: &str) -> Result<Vec<IpAddr>, String> {
        Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
    }
    fn send_hop(
        &self,
        req: &HttpRequest,
        _: IpAddr,
        _: &mut dyn FnMut(usize) -> Result<(), CarrierError>,
    ) -> Result<HttpResponse<Box<dyn std::io::Read>>, CarrierError> {
        self.0.lock().unwrap().push(req.clone());
        if !req.url.ends_with("/blob") {
            return Ok(HttpResponse {
                status: 200,
                headers: vec![("content-type".into(), "text/plain".into())],
                body: Box::new(std::io::Cursor::new(b"hello".to_vec())),
            });
        }
        let trace = req.headers.iter().find(|(n, _)| n == "x-trace");
        Ok(HttpResponse {
            status: 201,
            headers: vec![
                ("Content-Type".into(), "application/octet-stream".into()),
                (
                    "X-Echo".into(),
                    trace.map_or(String::new(), |(_, v)| v.clone()),
                ),
                ("x-echo".into(), "second".into()),
            ],
            body: Box::new(std::io::Cursor::new(every_byte())),
        })
    }
}

/// `label` is a resource read; `save` is the operation an action sends. A top-level request
/// runs on every evaluation of the module.
const SOURCE: &str = r#"import { fetch } from "exact:http";
let opened = "unsent";
try { opened = fetch("https://api.example.test/opened", "POST", "opened"); } catch (e) { opened = e.reason; }
function label() { return "label:" + opened; }
async function save(url) {
    await null;
    try { return fetch(url, "POST", "saved"); } catch (e) { return "refused:" + e.reason; }
}
function sneak(url) {
    try { return fetch(url); } catch (e) { return "refused:" + e.reason; }
}
function upload(url) {
    const bytes = new Uint8Array(4096);
    for (let i = 0; i < bytes.length; i++) bytes[i] = (i * 31) & 255;
    const headers = { Authorization: "Bearer t", "Content-Type": "application/octet-stream", "x-trace": "abc", "x-tab": "a\tb" };
    try {
        const r = fetch(url, { method: "PUT", headers, body: bytes });
        if (!Object.isFrozen(r) || !Object.isFrozen(r.headers)) return "mutable response";
        return [r.status, r.headers["content-type"], r.headers["x-echo"], new Uint8Array(r.body).join(",")].join("|");
    } catch (e) { return "refused:" + (e.reason || e.message); }
}
function parts(url) {
    const bytes = new Uint8Array([1, 128, 255, 4]);
    function refuses(bodies) {
        for (const body of bodies) {
            try { fetch(url, { method: "POST", body }); }
            catch (e) { if (e instanceof TypeError) continue; throw e; }
            throw new Error("sent an unreadable body");
        }
    }
    try {
        for (const body of [bytes.buffer, bytes.subarray(1, 3), new DataView(bytes.buffer, 2, 1), "é", "語🌐"]) {
            fetch(url, { method: "POST", body });
        }
        const buffer = new ArrayBuffer(12, { maxByteLength: 16 });
        new Uint8Array(buffer).set(bytes, 4);
        const words = new Uint16Array(buffer, 4);
        const data = new DataView(buffer, 4);
        const fixed = new Int32Array(buffer, 4, 1);
        fetch(url, { method: "POST", body: fixed });
        const four = new DataView(buffer, 4, 4);
        buffer.resize(7);
        refuses([fixed, four]);
        for (const body of [words, data]) fetch(url, { method: "POST", body });
        buffer.resize(8);
        fetch(url, { method: "POST", body: words });
        fetch(url, { method: "POST", body: new ArrayBuffer(0) });
        const whole = new DataView(buffer);
        buffer.transfer();
        refuses([buffer, fixed, words, whole]);
        return "sent";
    } catch (e) { return e.message; }
}
function spoof(url) {
    for (const headers of [
        { "Content-Length": "5" }, { "Transfer-Encoding": "chunked" }, { Connection: "close" },
        { "Keep-Alive": "timeout=1" }, { TE: "trailers" }, { Trailer: "Digest" },
        { Upgrade: "h2c" }, { Expect: "100-continue" }, { "": "v" }, { "bad name": "v" },
        { x: "a\rb" }, { x: "a\nb" }, { x: "a\0b" }, { x: "a\x01b" }, { x: "a\x7fb" }, { x: 1 }
    ]) {
        try { fetch(url, { headers }); return "sent " + JSON.stringify(headers); }
        catch (e) { if (!(e instanceof TypeError)) return "unexpected: " + e.message; }
    }
    try { return "" + fetch(url, { headers: { Host: "other.example.test" } }).status; }
    catch (e) { return "refused:" + (e.reason || e.message); }
}
export { label, save, sneak, upload, parts, spoof };"#;

fn carrier(grants: &[&str]) -> (IbexAppCarrier, Arc<Recorded>) {
    let mut b = PlanBuilder::new(0, 0);
    let text = b.primitive(TypeKind::String);
    b.source("label", &[], text);
    b.source("save", &[text], text);
    b.source("sneak", &[text], text);
    b.source("upload", &[text], text);
    b.source("parts", &[text], text);
    b.source("spoof", &[text], text);
    let maybe = b.option(text);
    let none = b.constant(&Value::Option(None));
    let url = b.str("https://api.example.test/items");
    // Leave `label` and `sneak` outside the set of operations an action sends.
    for (mutation, name) in [
        ("saved", "save"),
        ("uploaded", "upload"),
        ("sent", "parts"),
        ("spoofed", "spoof"),
    ] {
        let slot = b.slot(mutation, maybe, none);
        let target = b.mutation(mutation, slot, text);
        let source = b.str(name);
        let mut send = Asm::new();
        send.op(exact_plan::Opcode::Str, &[exact_plan::asm::Arg::Str(url)])
            .send(target, source, 1);
        let send = b.code(send);
        b.action(name, &[], &[], send);
    }
    let plan = b.finish().unwrap();
    let range = SOURCE.rfind("export {").unwrap()..SOURCE.len();
    let bindings = ["label", "save", "sneak", "upload", "parts", "spoof"]
        .map(|n| (n.to_owned(), n.to_owned()));
    let input = exact_js_ibex_compile::BundleInput::admit(SOURCE, range.clone(), &bindings)
        .unwrap()
        .with_http();
    let module =
        exact_js_ibex_compile::compile_bundle("app.bundle.mjs", &input, Some(range)).unwrap();
    let lines: Vec<String> = grants.iter().map(|g| g.to_string()).collect();
    let bytes = module.with_fetch_grants(&lines).bytes;
    let transport = Arc::new(Recorded::default());
    let carrier = IbexAppCarrier::from_plan(plan, bytes, EngineConfig::default())
        .unwrap()
        .with_http_transport(transport.clone())
        .unwrap();
    (carrier, transport)
}

/// A call the engine issued for `target`, the resource or mutation it answers.
fn issued(target: &str, source: &str, args: Vec<Value>) -> Call<CapabilityInfo> {
    Call {
        capability: ReplyEpoch::default().issue_for_owner(1, 2, 3).0,
        target: target.into(),
        source: source.into(),
        args: Value::list(args).to_bytes(),
    }
}

fn call(carrier: &mut IbexAppCarrier, target: &str, source: &str, args: Vec<Value>) -> String {
    let call = issued(target, source, args);
    let Reply::Called(Ok(reply)) = carrier.answer(&call, call.capability.kind()) else {
        panic!("{source} gave no value");
    };
    Value::from_bytes(&reply)
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

/// Module evaluation and an export no action sends find the gate shut: zero requests, even
/// for a call issued for the sent mutation.
#[test]
fn loading_the_module_and_an_unrelated_export_send_nothing() {
    let (mut carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    assert_eq!(
        call(&mut carrier, "label", "label", vec![]),
        "label:outside_grant"
    );
    let url = Value::str("https://api.example.test/items");
    assert_eq!(
        call(&mut carrier, "saved", "sneak", vec![url]),
        "refused:outside_grant"
    );
    assert!(transport.0.lock().unwrap().is_empty());
}

/// The operation an action sends makes exactly its own request, and only to a granted origin.
#[test]
fn the_declared_operation_sends_exactly_one_request() {
    let (mut carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    let granted = Value::str("https://api.example.test/items");
    assert_eq!(call(&mut carrier, "saved", "save", vec![granted]), "hello");
    let other = Value::str("https://other.example.test/items");
    assert_eq!(
        call(&mut carrier, "saved", "save", vec![other]),
        "refused:outside_grant"
    );
    let seen = transport.0.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method.as_str(), "POST");
    assert_eq!(seen[0].url, "https://api.example.test/items");
}

/// The mutation keeps permission across a microtask. A direct call has no issued target.
#[test]
fn a_local_call_runs_the_declared_operation() {
    let (carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    let url = Value::str("https://api.example.test/items");
    let issued = issued("saved", "save", vec![url]);
    let mut call = carrier.start_local_answer(&issued, issued.capability.kind());
    let reply = call.take_reply().expect("settles after await");
    let Reply::Called(Ok(bytes)) = reply else {
        panic!("{reply:?}");
    };
    assert_eq!(Value::from_bytes(&bytes).unwrap().as_str(), Some("hello"));
    let mut direct = carrier.start_local_call("save", &issued.args);
    assert_eq!(
        direct.take_reply(),
        Some(Reply::Called(Ok(
            Value::str("refused:outside_grant").to_bytes()
        )))
    );
    assert_eq!(transport.0.lock().unwrap().len(), 1);
}

/// Without `net.fetch` lines the module cannot load the capability, so no request goes out.
#[test]
fn a_module_without_fetch_grants_has_no_http_capability() {
    let (mut carrier, transport) = carrier(&[]);
    let args = Value::list(vec![Value::str("https://api.example.test/items")]).to_bytes();
    let err = carrier.invoke_bytes("save", &args).unwrap_err().to_string();
    assert!(err.contains("fetch"), "{err}");
    assert!(transport.0.lock().unwrap().is_empty());
}

/// The options form sends its method, headers and binary body unchanged, and reads the
/// status, the response headers (by lowercase name) and a body that is not valid UTF-8.
#[test]
fn the_options_form_carries_headers_and_bytes_both_ways() {
    let (mut carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    let url = Value::str("https://api.example.test/blob");
    let every: Vec<String> = every_byte().iter().map(u8::to_string).collect();
    assert_eq!(
        call(&mut carrier, "uploaded", "upload", vec![url]),
        format!(
            "201|application/octet-stream|abc, second|{}",
            every.join(",")
        )
    );
    let seen = transport.0.lock().unwrap();
    let [req] = seen.as_slice() else {
        panic!("{} requests", seen.len());
    };
    assert_eq!(req.method.as_str(), "PUT");
    let headers = [
        ("Authorization", "Bearer t"),
        ("Content-Type", "application/octet-stream"),
        ("x-trace", "abc"),
        ("x-tab", "a\tb"),
    ]
    .map(|(n, v)| (n.to_owned(), v.to_owned()));
    assert_eq!(req.headers, headers);
    let sent: Vec<u8> = (0..4096u32).map(|i| (i * 31) as u8).collect();
    assert_eq!(req.body, sent);
}

#[test]
fn a_view_sends_only_the_selected_bytes() {
    let (mut carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    let url = Value::str("https://api.example.test/items");
    assert_eq!(call(&mut carrier, "sent", "parts", vec![url]), "sent");
    let seen = transport.0.lock().unwrap();
    let bodies: Vec<_> = seen.iter().map(|req| req.body.as_slice()).collect();
    assert_eq!(
        bodies,
        [
            &[1, 128, 255, 4][..],
            &[128, 255],
            &[255],
            "é".as_bytes(),
            "語🌐".as_bytes(),
            &[1, 128, 255, 4],
            &[1, 128],
            &[1, 128, 255],
            &[1, 128, 255, 0],
            &[],
        ]
    );
}

/// A header the transport owns is refused before any request leaves, as is an origin
/// outside the grants in the options form.
#[test]
fn a_transport_header_and_an_ungranted_origin_send_nothing() {
    let (mut carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    let url = Value::str("https://api.example.test/items");
    let refused = call(&mut carrier, "spoofed", "spoof", vec![url]);
    assert!(
        refused.starts_with("refused:") && refused.contains("host"),
        "{refused}"
    );
    let other = Value::str("https://other.example.test/blob");
    assert_eq!(
        call(&mut carrier, "uploaded", "upload", vec![other]),
        "refused:outside_grant"
    );
    assert!(transport.0.lock().unwrap().is_empty());
}

#[test]
fn replaying_a_durable_send_never_issues_http() {
    let (mut carrier, transport) = carrier(&["net.fetch https://api.example.test"]);
    let url = Value::str("https://api.example.test/items");
    let denied = Reply::Called(Ok(Value::str("refused:outside_grant").to_bytes()));
    for recovery in [Recovery::Idempotent, Recovery::Unknown] {
        let mut send = issued("saved", "save", vec![url.clone()]);
        send.capability = ReplyEpoch::default().issue_durable(1, 2, 3, recovery).0;
        let ordinary = carrier.answer(&send, send.capability.kind());
        let replay = carrier
            .start_local_answer(&send, send.capability.kind())
            .take_reply();
        let requests = transport.0.lock().unwrap();
        assert!(requests.is_empty(), "{recovery:?} sent {requests:?}");
        assert_eq!(ordinary, denied);
        assert_eq!(replay.as_ref(), Some(&denied));
    }
}

#[test]
fn the_request_must_fit_before_the_first_hop() {
    use exact_grants::policy::CarrierBudgetSpec;
    use exact_js_ibex::capsec::DenialReason;
    use exact_js_ibex::capsec_carriers::ExactHttpCarrier;
    let mut policy = exact_grants::policy::AppGrantPolicy::empty();
    policy.app = exact_grants::GrantSet::parse("net.fetch https://api.example.test").unwrap();
    policy.limits.insert(
        "net.fetch".into(),
        CarrierBudgetSpec {
            max_request_bytes: Some(31),
            ..Default::default()
        },
    );
    let session =
        exact_js_ibex::CapSecSession::new(Arc::new(policy.resolve(&Default::default()).unwrap()));
    let transport = Arc::new(Recorded::default());
    let carrier = ExactHttpCarrier::new(session, transport.clone());
    let url = "https://api.example.test/items";
    let post = |bytes, limit| carrier.fetch_simple("app", url, "POST", vec![0; bytes], limit);
    let upload = |bytes| {
        carrier.fetch(
            "app",
            url,
            "POST",
            vec![("X".into(), "é".into())],
            vec![0; bytes],
            30,
        )
    };
    let heap = |result| assert!(matches!(result, Err(CarrierError::HeapBudgetExceeded(_))));
    heap(post(31, 30));
    heap(upload(28));
    assert_eq!(post(30, 30).unwrap().body, b"hello");
    // Only one request byte remains. The name and value use three.
    assert!(
        matches!(upload(0), Err(CarrierError::Denied(d)) if d.reason == DenialReason::BudgetExhausted)
    );
    assert_eq!(transport.0.lock().unwrap().len(), 1);
    heap(post(1, 29));
}

#[test]
fn retirement_during_preparation_never_resumes_the_task() {
    use exact_js_ibex::capsec_carriers::HttpCalls;
    use std::sync::mpsc::channel;

    for close in [false, true] {
        let owner = Arc::new(HttpCalls::default());
        owner.issue(1, ());
        let weak = Arc::downgrade(&owner);
        HttpCalls::enter(&weak, 1);
        let (ready, wait) = channel();
        let (proceed, resume) = channel();
        let (started, starts) = channel();
        let worker = std::thread::spawn(move || {
            HttpCalls::start(
                &weak,
                || {
                    ready.send(()).unwrap();
                    resume.recv().unwrap();
                },
                |_| started.send(()).unwrap(),
            )
            .err()
        });
        wait.recv().unwrap();
        if close {
            drop(owner);
        } else {
            owner.finish(std::iter::once(1));
        }
        proceed.send(()).unwrap();
        assert_eq!(
            worker.join().unwrap().as_deref(),
            Some("HTTP call cancelled")
        );
        assert!(starts.try_recv().is_err());
    }
}

#[test]
fn a_stream_owns_the_task_and_reports_a_lost_reply_after_partial_data() {
    use exact_js_ibex::capsec_carriers::{HttpCalls, HttpEvent};
    use std::io::Read;

    let owner = Arc::new(HttpCalls::default());
    owner.issue(1, ());
    let calls = Arc::downgrade(&owner);
    HttpCalls::enter(&calls, 1);
    let task = Arc::new(());
    let live = Arc::downgrade(&task);
    let pending = HttpCalls::start(&calls, || task, |_| {}).unwrap();
    let (send, events) = std::sync::mpsc::sync_channel(3);
    send.send(HttpEvent::Head(200, vec![])).unwrap();
    send.send(HttpEvent::Chunk(b"partial".to_vec())).unwrap();
    send.send(HttpEvent::End(Err("lost reply".into()))).unwrap();
    drop(send);

    let mut response = pending.response(events, &mut |_| Ok(())).unwrap();
    assert!(live.upgrade().is_some());
    let mut data = Vec::new();
    let error = response.body.read_to_end(&mut data).unwrap_err();
    assert_eq!(error.to_string(), "lost reply");
    assert_eq!(data, b"partial");
    drop(response);
    assert!(live.upgrade().is_none());
}
