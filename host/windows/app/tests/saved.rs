//! What a packaged app keeps between launches (LLP 1271.004 D1, D3 and D4).
#![cfg(feature = "standard")]
mod support;
use exact_windows::{Display, Record};
use exact_windows_api::{describe, App};
use exact_windows_app::{saved::Folder, Standard};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{channel, Receiver},
    },
    time::Duration,
};
use support::*;

const LIMIT: Duration = Duration::from_secs(20);

fn silent(_: &str) {}

fn start(source: &str, folder: &Path) -> (Display<Standard>, Receiver<()>) {
    start_with(source, folder, silent)
}

fn start_with(source: &str, folder: &Path, notify: fn(&str)) -> (Display<Standard>, Receiver<()>) {
    let (woke, wakes) = channel();
    let plan = contract::compile(source).unwrap();
    let wake = move || woke.send(()).unwrap_or_default();
    let kept = Some((folder, notify));
    (launch(folder, App::default(), plan, kept, wake), wakes)
}

fn until(display: &mut Display<Standard>, wakes: &Receiver<()>, name: &str, text: &str) {
    while display.host.text(name).as_deref() != Some(text) {
        let shown = display.host.text(name);
        wakes
            .recv_timeout(LIMIT)
            .unwrap_or_else(|_| panic!("{name} stayed {shown:?}"));
        show(display);
    }
}

const COUNTER: &str = r#"component App:
  state count = 0 persist
  state draft = 0
  action more:
    count = count + 1
    draft = draft + 1
  view:
    column align-items="start":
      text `${count} ${draft}` testId="told"
      button press=more testId="more":
        text "More"
"#;

#[test]
fn seeded_a_persisted_value_outlives_the_process_and_a_changed_type_does_not() {
    let folder = tempfile::tempdir().unwrap();
    let (mut display, _) = start(COUNTER, folder.path());
    click(&mut display, "more");
    click(&mut display, "more");
    // A second process of the app cannot use the folder.
    assert!(Folder::open(folder.path().into()).unwrap().is_none());
    drop(display);
    let (display, _) = start(COUNTER, folder.path());
    assert_eq!(display.host.text("told").as_deref(), Some("2 0"));
    drop(display);
    let words = COUNTER
        .replace("count = 0 persist", "count = \"new\" persist")
        .replace("    count = count + 1\n", "");
    let (display, _) = start(&words, folder.path());
    assert_eq!(display.host.text("told").as_deref(), Some("new 0"));
}

#[test]
fn seeded_a_stopped_or_damaged_write_never_reads_as_a_value() {
    let folder = tempfile::tempdir().unwrap();
    let held = Folder::open(folder.path().into()).unwrap().unwrap();
    let held = std::sync::Arc::new(held);
    let mut entry = held.entry("value");
    assert_eq!(entry.read().unwrap(), None);
    entry.write(b"old").unwrap();
    // The process stopped before the new file took the old one's place.
    std::fs::write(folder.path().join("value.new"), b"half").unwrap();
    assert_eq!(entry.read().unwrap().as_deref(), Some(&b"old"[..]));
    entry.write(b"new").unwrap();
    assert_eq!(entry.read().unwrap().as_deref(), Some(&b"new"[..]));
    let file = folder.path().join("value");
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(&file, &bytes[..bytes.len() - 1]).unwrap();
    assert!(entry.read().unwrap_err().contains("damaged"));
}

#[test]
fn seeded_notes_keeps_an_edit_of_its_sample_rows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/notes");
    let folder = tempfile::tempdir().unwrap();
    let open = || {
        let compiled = contract::CompileSession::new()
            .compile_path_ported_for_target(&root.join("app.contract"), "windows");
        let Ok(contract::PortCompiled::Ordinary(plan, _)) = compiled else {
            panic!("notes does not compile")
        };
        let app = describe(&root, false).unwrap();
        launch(&root, app, plan, Some((folder.path(), silent)), || {})
    };
    let shown = |display: &Display<Standard>, text: &str| {
        let scene = display.host.view().snapshot;
        let order = scene.all_reading_order();
        let named = |&id: &u32| scene.name(id).as_deref() == Some(text);
        order.iter().any(named)
    };
    let mut display = open();
    click(&mut display, "row-2");
    let title = display.host.find("title").expect("the title field");
    assert!(!shown(&display, "Changed here"));
    display.host.enter(title, "Changed here".into()).unwrap();
    show(&mut display);
    click(&mut display, "save");
    drop(display);
    assert!(shown(&open(), "Changed here"));
}

/// Accept one request, and return its first line and its body.
fn receive(server: &TcpListener) -> (TcpStream, String, String) {
    let (stream, _) = server.accept().unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    let mut reader = BufReader::new(&stream);
    let mut head = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        if line.trim().is_empty() {
            break;
        }
        if head.is_empty() {
            head = line.trim().into();
        }
    }
    let mut body = vec![0; length];
    std::io::Read::read_exact(&mut reader, &mut body).unwrap();
    drop(reader);
    (stream, head, String::from_utf8(body).unwrap())
}

fn reply(mut stream: TcpStream, status: &str, body: &str) {
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
    .unwrap();
}

fn saver(server: &TcpListener) -> String {
    format!(
        r#"source change(id: number, title: string) -> number:
  url "http://{}/items/{{id}}"
  method "PATCH"
  body json

component App:
  state id = 0
  mutation saved as shape number
  action save:
    let next = id + 1
    id = next
    send saved = change(next, "new")
  view:
    column align-items="start":
      button press=save testId="save":
        text "Save"
      text `${{match saved {{ case some(n) => n, case none => 0 }}}}` testId="told"
"#,
        server.local_addr().unwrap()
    )
}

static NOTICES: AtomicUsize = AtomicUsize::new(0);

#[test]
fn seeded_a_write_without_an_answer_is_never_sent_again() {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let source = saver(&server);
    let folder = tempfile::tempdir().unwrap();
    let notify = |detail: &str| {
        assert!(detail.contains("may already have taken effect"), "{detail}");
        NOTICES.fetch_add(1, Ordering::SeqCst);
    };
    let (mut display, wakes) = start_with(&source, folder.path(), notify);
    click(&mut display, "save");
    let (stream, head, body) = receive(&server);
    assert_eq!(head, "PATCH /items/1 HTTP/1.1");
    assert!(body.contains(r#""title":"new""#), "{body}");
    reply(stream, "200 OK", "1");
    until(&mut display, &wakes, "told", "1");
    assert_eq!(NOTICES.load(Ordering::SeqCst), 0);

    // The server takes the second request and hangs up.
    click(&mut display, "save");
    let (stream, head, _) = receive(&server);
    assert_eq!(head, "PATCH /items/2 HTTP/1.1");
    // Keep the state that a process killed here would leave.
    let killed = tempfile::tempdir().unwrap();
    std::fs::copy(folder.path().join("write"), killed.path().join("write")).unwrap();
    // While the app runs, it says so when the connection ends.
    drop(stream);
    while NOTICES.load(Ordering::SeqCst) == 0 {
        wakes.recv_timeout(LIMIT).expect("a notice");
        show(&mut display);
    }
    drop(display);

    // The next launch says so, sends nothing by itself, and then works again.
    NOTICES.store(0, Ordering::SeqCst);
    let (mut display, wakes) = start_with(&source, killed.path(), notify);
    while NOTICES.load(Ordering::SeqCst) == 0 {
        wakes.recv_timeout(LIMIT).expect("a notice");
        show(&mut display);
    }
    show(&mut display);
    server.set_nonblocking(true).unwrap();
    assert!(server.accept().is_err(), "the write was sent again");
    server.set_nonblocking(false).unwrap();
    click(&mut display, "save");
    let (stream, head, _) = receive(&server);
    assert_eq!(head, "PATCH /items/1 HTTP/1.1");
    reply(stream, "200 OK", "7");
    until(&mut display, &wakes, "told", "7");
    assert_eq!(NOTICES.load(Ordering::SeqCst), 1);
}

#[test]
fn seeded_the_folder_stays_taken_until_the_last_request_ends() {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (mut display, _wakes) = start(&saver(&server), folder.path());
    click(&mut display, "save");
    let (stream, _, _) = receive(&server);
    let path = folder.path().to_owned();
    let other = std::thread::spawn(move || {
        // The window closes meanwhile.
        for _ in 0..30 {
            assert!(Folder::open(path.clone()).unwrap().is_none());
            std::thread::sleep(Duration::from_millis(10));
        }
        reply(stream, "200 OK", "1");
    });
    drop(display);
    other.join().unwrap();
    assert!(Folder::open(folder.path().into()).unwrap().is_some());
}
