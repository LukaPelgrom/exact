//! The Swift sender, compiled from its source and driven through `send_hop` and the carrier.
#![cfg(target_os = "macos")]
use super::*;
use exact_grants::{HttpMethod, Origin};
use exact_js_ibex::capsec_carriers::{CarrierError, ExactHttpCarrier};
use std::ffi::{c_char, CString};
use std::net::Ipv6Addr;
use std::path::Path;
use std::{sync::Arc, time::Duration};

extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const HEADER: &str = "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\
bool exact_http_sender_install(void *, void *(*)(const uint8_t *, size_t, const uint8_t *, size_t, const void *, bool (*)(const void *, uint8_t, uint16_t, const uint8_t *, size_t)), void (*)(void *, bool));\n";

// Stores the callbacks the sender installs in the two words `worker` points to.
const HARNESS: &str = r#"import Foundation
@_cdecl("exact_http_sender_install")
public func capture(
  _ worker: UnsafeMutableRawPointer?,
  _ start: (@convention(c) (UnsafePointer<UInt8>?, Int, UnsafePointer<UInt8>?, Int, UnsafeRawPointer?, (@convention(c) (UnsafeRawPointer?, UInt8, UInt16, UnsafePointer<UInt8>?, Int) -> Bool)?) -> UnsafeMutableRawPointer?)?,
  _ control: (@convention(c) (UnsafeMutableRawPointer?, Bool) -> Void)?
) -> Bool {
  let words = worker!.assumingMemoryBound(to: UnsafeRawPointer?.self)
  guard words[0] == nil else { return false }
  words[0] = unsafeBitCast(start, to: UnsafeRawPointer?.self)
  words[1] = unsafeBitCast(control, to: UnsafeRawPointer?.self)
  return true
}
func exact_mac_calls_close(_ worker: UnsafeMutableRawPointer) {
  let words = worker.assumingMemoryBound(to: UnsafeRawPointer?.self)
  precondition(words[0] != nil)
  words[0] = nil
}
@_cdecl("exact_test_install_http")
public func installForTest(_ worker: UnsafeMutableRawPointer) -> Bool { installIbexHTTP(worker) == worker }
"#;

fn load_sender(owner: &Arc<HttpCalls<()>>) -> Sender<()> {
    let dir = std::env::temp_dir().join(format!(
        "exact-http-sender-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let (header, harness) = (dir.join("Links.h"), dir.join("Harness.swift"));
    std::fs::write(&header, HEADER).unwrap();
    std::fs::write(&harness, HARNESS).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let library = dir.join("http_sender.dylib");
    let out = std::process::Command::new("xcrun")
        .args([
            "swiftc",
            "-emit-library",
            "-parse-as-library",
            "-module-name",
            "HttpSenderCheck",
        ])
        .arg("-import-objc-header")
        .arg(&header)
        .arg("-module-cache-path")
        .arg(manifest.join("../target/swift-cache"))
        .arg("-o")
        .args([
            &library,
            &manifest.join("native-views/HttpSender.swift"),
            &harness,
        ])
        .output()
        .expect("xcrun swiftc runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut words = [std::ptr::null_mut::<c_void>(); 2];
    unsafe {
        let path = CString::new(library.to_str().unwrap()).unwrap();
        let handle = dlopen(path.as_ptr(), 2);
        assert!(!handle.is_null(), "the sender library loads");
        let install = dlsym(handle, c"exact_test_install_http".as_ptr());
        assert!(
            !install.is_null(),
            "the sender library exports its installer"
        );
        let install: unsafe extern "C" fn(*mut c_void) -> bool = std::mem::transmute(install);
        assert!(install(words.as_mut_ptr().cast()));
        assert!(
            words.iter().all(|w| !w.is_null()),
            "the sender installed both callbacks"
        );
        let sender = Sender {
            owner: Arc::downgrade(owner),
            start: std::mem::transmute::<*mut c_void, Start>(words[0]),
            control: std::mem::transmute::<*mut c_void, Control>(words[1]),
        };
        // The double refuses a second installation and records one close.
        assert!(!install(words.as_mut_ptr().cast()));
        assert!(
            words[0].is_null(),
            "a refused installation leaked its worker"
        );
        let _ = std::fs::remove_dir_all(&dir);
        sender
    }
}

fn request(url: &str, host: &str, port: u16) -> HttpRequest {
    HttpRequest {
        url: url.into(),
        origin: Origin::new("http", host, port),
        method: HttpMethod::Get,
        headers: vec![],
        body: vec![],
    }
}

fn accept(listener: &TcpListener) -> TcpStream {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    listener.set_nonblocking(true).unwrap();
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                return socket;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(std::time::Instant::now() < deadline, "no request");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("{e}"),
        }
    }
}

fn read_head(socket: &mut TcpStream) -> String {
    use std::io::{BufRead, BufReader};
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut head = String::new();
    let mut reader = BufReader::new(socket);
    while !head.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut head).unwrap() > 0);
    }
    head
}

fn answer_with_address(listener: TcpListener) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for _ in 0..2 {
            let mut socket = accept(&listener);
            let text = read_head(&mut socket).to_ascii_lowercase();
            let host = text
                .lines()
                .find_map(|l| l.strip_prefix("host: "))
                .unwrap_or("");
            let trace = text
                .lines()
                .find_map(|l| l.strip_prefix("x-trace: "))
                .unwrap();
            let body = format!("{} {host}", socket.local_addr().unwrap().ip());
            let reply = format!(
                "HTTP/1.1 200 OK\r\nX-Echo: {trace}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).unwrap();
        }
    })
}

#[test]
fn swift_sender_honors_the_selected_address_and_heap_limit() {
    // Loading the Swift class twice registers duplicate names with the Objective-C runtime.
    let owner = Arc::new(HttpCalls::default());
    owner.issue(0, ());
    let sender = load_sender(&owner);
    #[cfg(all(not(feature = "data-actor"), not(exact_core_product)))]
    cancellation_stops_a_hop_before_the_reply(&sender);
    each_hop_reaches_the_address_the_carrier_selected(&sender);
    response_headers_share_the_body_limit(&sender);
    the_carrier_stops_a_response_past_its_headroom_while_the_server_sends(sender);
}

fn each_hop_reaches_the_address_the_carrier_selected(sender: &Sender<()>) {
    let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
    let port = v6.local_addr().unwrap().port();
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    let servers = [answer_with_address(v6), answer_with_address(v4)];
    for host in ["localhost", "a.localhost"] {
        for ip in [
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
        ] {
            let url = format!("http://{host}:{port}/");
            let mut req = request(&url, host, port);
            req.headers.push(("X-Trace".into(), "a:b, c".into()));
            let mut response = sender.send_hop(&req, ip, &mut |_| Ok(())).unwrap();
            assert!(response
                .headers
                .iter()
                .any(|(name, value)| { name.eq_ignore_ascii_case("x-echo") && value == "a:b, c" }));
            let mut body = String::new();
            response.body.read_to_string(&mut body).unwrap();
            assert_eq!(body, format!("{ip} {host}:{port}"), "{url}");
        }
    }
    for server in servers {
        server.join().unwrap();
    }
}

fn the_carrier_stops_a_response_past_its_headroom_while_the_server_sends(sender: Sender<()>) {
    const MIB: usize = 1 << 20;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut socket = accept(&listener);
        socket
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        read_head(&mut socket);
        let length = 72 * MIB;
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
        let chunk = vec![b'x'; MIB];
        socket.write_all(head.as_bytes()).unwrap();
        for count in 0..length / MIB {
            if count == 65 {
                socket
                    .set_read_timeout(Some(Duration::from_millis(500)))
                    .unwrap();
                if matches!(socket.read(&mut [0]), Ok(0)) {
                    return true;
                }
            }
            if let Err(error) = socket.write_all(&chunk) {
                use std::io::ErrorKind::{BrokenPipe, ConnectionReset};
                assert!(
                    matches!(error.kind(), BrokenPipe | ConnectionReset),
                    "{error}"
                );
                return true;
            }
        }
        false
    });
    let grants = format!("net.fetch http://127.0.0.1:{port}\nnet.fetch local-network development");
    let policy = exact_grants::policy::AppGrantPolicy {
        app: exact_grants::GrantSet::parse(&grants).unwrap(),
        ..exact_grants::policy::AppGrantPolicy::empty()
    };
    let session =
        exact_js_ibex::CapSecSession::new(Arc::new(policy.resolve(&Default::default()).unwrap()));
    let carrier = ExactHttpCarrier::new(session, Arc::new(sender));
    let url = format!("http://127.0.0.1:{port}/large");
    let refused = carrier.fetch_simple("app", &url, "GET", vec![], 16 * MIB);
    assert!(
        matches!(refused, Err(CarrierError::HeapBudgetExceeded(_))),
        "{refused:?}"
    );
    assert!(
        server.join().unwrap(),
        "the server finished writing the response"
    );
}

#[test]
fn https_names_use_the_relay_unless_the_system_bypasses_it() {
    // Return the request head in place of a response so this check does not need a TLS identity.
    unsafe extern "C" fn capture(
        head: *const u8,
        len: usize,
        _: *const u8,
        _: usize,
        out: *const c_void,
        event: Event,
    ) -> *mut c_void {
        event(out, 3, 0, head, len);
        std::ptr::null_mut()
    }
    unsafe extern "C" fn control(_: *mut c_void, _: bool) {}
    let mut hop = request("https://localhost/", "localhost", 443);
    hop.origin.scheme = "https".into();
    let owner = Arc::new(HttpCalls::default());
    owner.issue(0, ());
    let sender = Sender {
        owner: Arc::downgrade(&owner),
        start: capture,
        control,
    };
    let Err(CarrierError::Transport(head)) =
        sender.send_hop(&hop, Ipv4Addr::LOCALHOST.into(), &mut |_| Ok(()))
    else {
        panic!("expected captured request or refusal")
    };
    assert!(head.contains("loopback IP"), "{head}");
    hop.origin.host = "api.example.test".into();
    hop.url = "https://api.example.test/".into();
    let Err(CarrierError::Transport(head)) =
        sender.send_hop(&hop, Ipv4Addr::LOCALHOST.into(), &mut |_| Ok(()))
    else {
        panic!("expected captured request or refusal")
    };
    let port = head
        .strip_prefix("https://api.example.test/\nGET\n")
        .unwrap();
    assert_ne!(port.parse::<u16>().unwrap(), 0);
}

#[test]
fn a_large_delegate_callback_is_split_before_copying_into_the_channel() {
    let (events, received) = sync_channel::<Message>(4);
    const SIZE: usize = 128 * 1024 + 1;
    let producer = std::thread::spawn(move || unsafe {
        let out = Box::into_raw(Box::new(events)).cast::<c_void>();
        let bytes = vec![1; SIZE];
        assert!(event(out, 1, 0, bytes.as_ptr(), bytes.len()));
        assert!(event(out, 2, 0, std::ptr::null(), 0));
    });
    let mut total = 0;
    for message in received {
        if let Message::Chunk(chunk) = message {
            assert!(chunk.len() <= 64 * 1024, "queued {} bytes", chunk.len());
            total += chunk.len();
        }
    }
    producer.join().unwrap();
    assert_eq!(total, SIZE);
}

#[cfg(all(not(feature = "data-actor"), not(exact_core_product)))]
fn cancellation_stops_a_hop_before_the_reply(sender: &Sender<()>) {
    use crate::mac_calls::*;
    use exact_engine_api::{Answered, Engine, Event, Question, Verdict};
    use exact_js_ibex_compile::{compile_bundle, BundleInput};
    use std::ptr::null_mut;

    unsafe extern "C" fn notify(_: *mut c_void, _: bool) {}
    unsafe extern "C" fn release(_: *mut c_void) {}

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let plan = contract::compile(
        r#"component App:
  mutation saved as shape string
  action persist:
    send saved = save()
  view:
    button press=persist testId="save":
      text "Save"
"#,
    )
    .unwrap()
    .encode();
    let module = format!(
        r#"import {{ fetch }} from "exact:http";
function save() {{ return fetch("{origin}/save", "POST", ""); }}
export {{ save }};"#
    );
    let range = module.rfind("export").unwrap()..module.len();
    let bindings = [("save".into(), "save".into())];
    let bundle = BundleInput::admit(&module, range.clone(), &bindings)
        .unwrap()
        .with_http();
    let ibc = compile_bundle("app.bundle.mjs", &bundle, Some(range))
        .unwrap()
        .with_fetch_grants(&[format!("net.fetch {origin}")])
        .bytes;

    for replace in [false, true] {
        let mut session = crate::Session::boot::<true>(
            &plan,
            1,
            320.,
            480.,
            17.,
            Box::new(crate::tests::Measured),
        )
        .unwrap();
        let worker = unsafe {
            let ptr = exact_mac_calls_start(
                plan.as_ptr(),
                plan.len(),
                ibc.as_ptr(),
                ibc.len(),
                std::ptr::null(),
                null_mut(),
                notify,
                release,
            );
            assert!(exact_http_sender_install(ptr, sender.start, sender.control));
            ptr
        };
        let send = |session: &mut crate::Session| {
            let engine = session.engine().unwrap();
            let Ok(Answered::Node(Some(node))) = engine.sync(Question::Find {
                test_id: "save".into(),
            }) else {
                panic!("save button")
            };
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            assert!(unsafe { exact_mac_calls_pump(worker, session as *mut _ as *mut c_void) });
        };
        send(&mut session);
        let mut socket = accept(&listener);
        assert!(read_head(&mut socket).starts_with("POST /save "));
        if replace {
            send(&mut session);
        } else {
            unsafe { exact_mac_calls_close(worker) };
        }
        assert!(
            matches!(socket.read(&mut [0]), Ok(0)),
            "hop still open after cancellation, replaced={replace}"
        );
        if replace {
            unsafe { exact_mac_calls_close(worker) };
        }
    }
}

fn response_headers_share_the_body_limit(sender: &Sender<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let serve = std::thread::spawn(move || {
        for name in ["Location", "X-Result"] {
            let mut socket = accept(&listener);
            read_head(&mut socket);
            write!(
                socket,
                "HTTP/1.1 201 Created\r\n{name}: {}\r\nContent-Length: 0\r\n\r\n",
                "x".repeat(4097)
            )
            .unwrap();
        }
    });
    let mut policy = exact_grants::policy::AppGrantPolicy::empty();
    policy.app = exact_grants::GrantSet::parse(&format!("net.fetch {origin}")).unwrap();
    let session =
        exact_js_ibex::CapSecSession::new(Arc::new(policy.resolve(&Default::default()).unwrap()));
    let carrier = ExactHttpCarrier::new(session, Arc::new(sender.clone()));
    let refused = ["Location", "X-Result"].map(|_| {
        matches!(
            carrier.fetch_simple("app", &origin, "POST", vec![], 4096),
            Err(CarrierError::HeapBudgetExceeded(_))
        )
    });
    serve.join().unwrap();
    assert_eq!(refused, [true, true], "Location and X-Result");
}

#[test]
fn retirement_interrupts_the_upstream_writability_wait() {
    // A full socket cannot complete POLLOUT. Only closing the task can wake the relay.
    let (mut blocked, _peer) = UnixStream::pair().unwrap();
    blocked.set_nonblocking(true).unwrap();
    while let Ok(n) = blocked.write(&[0; 8192]) {
        assert_ne!(n, 0);
    }
    let (cancel, stop) = UnixStream::pair().unwrap();
    let (tx, rx) = sync_channel(0);
    let relay = std::thread::spawn(move || {
        tx.send(wait(&blocked, libc::POLLOUT, &stop)).unwrap();
    });
    drop(cancel);
    assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap().is_err());
    relay.join().unwrap();
}
