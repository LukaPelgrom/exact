#![cfg(feature = "local-chat")]

use exact_windows::{Display, Held, Input, LocalForm, LocalGet, Program};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

const UI: &str = include_str!("../../../apps/local-chat/app.contract");
const ORIGIN: &str = "http://127.0.0.1:11434";

fn service(origin: &str) -> LocalForm {
    LocalForm {
        post: format!("{origin}/api/chat"),
        read: LocalGet {
            url: format!("{origin}/api/tags"),
            manifest: format!(r#"{{"grants":["net.fetch {origin}"]}}"#),
        },
    }
}

#[test]
fn seeded_only_the_declared_origin_and_path_can_connect() {
    let plan = contract::compile(UI).unwrap();
    let refused =
        |endpoint| Display::with_calls(plan.clone(), endpoint, (440, 360), 96, || {}).is_err();
    assert!(refused(service("http://127.0.0.1:1")));
    for url in [
        "http://localhost:11434/api/tags",
        "http://127.0.0.1:0/api/tags",
        "http://user@127.0.0.1:11434/api/tags",
        "http://127.0.0.1:11434/api/tags?q=x",
        "http://127.0.0.1:11434/api/tags#fragment",
        "http://127.0.0.1:11434/api/../tags",
    ] {
        assert!(display::Loopback::origin(url).is_err(), "{url}");
    }
    let mut wrong = service(ORIGIN);
    wrong.read.url.push_str("/other");
    assert!(refused(wrong));
    for url in [
        "http://127.0.0.1:11434/api/pull",
        "http://127.0.0.1:1/api/chat",
    ] {
        assert!(refused(LocalForm {
            post: url.into(),
            ..service(ORIGIN)
        }));
    }
    for manifest in ["{}", r#"{"grants":["net.fetch http:"]}"#] {
        let mut missing = service(ORIGIN);
        missing.read.manifest = manifest.into();
        assert!(refused(missing));
    }
}

#[test]
fn seeded_key_handler_cannot_spend_a_press() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let key_handler = r#"  action key(k: string, event: KeyboardEvent):
    if k == "F5":
      connect()
  view:
    column keydown=key "#;
    let source = UI
        .replace(ORIGIN, &origin)
        .replace("  view:\n    column ", key_handler);
    let plan = contract::compile(&source).unwrap();
    let mut window = Display::with_calls(plan, service(&origin), (440, 360), 96, || {}).unwrap();
    window.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    window
        .dispatch(Input::Stroke("F5", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert!(window.host.find("failed").is_some());
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn request(listener: &TcpListener, first: &str) -> (std::net::TcpStream, Vec<u8>) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let peer = loop {
        assert!(std::time::Instant::now() < deadline, "missing connection");
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::yield_now(),
            Err(e) => panic!("{e}"),
        }
    };
    peer.set_nonblocking(false).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    peer.set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&peer);
    let request = reader
        .by_ref()
        .lines()
        .map(Result::unwrap)
        .take_while(|s| !s.is_empty())
        .collect::<Vec<_>>();
    assert_eq!(request[0], first);
    let length = request
        .iter()
        .find_map(|line| {
            line.to_lowercase()
                .strip_prefix("content-length: ")?
                .parse::<usize>()
                .ok()
        })
        .unwrap_or_default();
    assert!(length <= 65536);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (peer, body)
}

fn receive(listener: &TcpListener) -> std::net::TcpStream {
    let (peer, body) = request(listener, "GET /api/tags HTTP/1.1");
    assert!(body.is_empty());
    peer
}

#[test]
fn seeded_loopback_requires_a_press_and_refuses_a_redirect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let plan = contract::compile(&UI.replace(ORIGIN, &origin)).unwrap();
    assert!(Program::admit(plan.clone(), "/").is_err());
    let (tx, rx) = mpsc::channel();
    let local = service(&origin);
    let mut display = Display::with_calls(plan, local, (440, 360), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let mut input = |i| display.dispatch(i, |frame, _| Ok(frame)).unwrap();
    input(Input::Expose);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    input(Input::Stroke("Tab", Held::default(), false));
    let large = format!(r#"{{"models":[]{}}}"#, " ".repeat(8 << 20));
    for (response, expected) in [
        (
            format!("200 OK\r\nContent-Length: {}\r\n\r\n{large}", large.len()),
            "failed",
        ),
        (
            format!("302 Found\r\nLocation: {origin}/other\r\nContent-Length: 0\r\n\r\n"),
            "failed",
        ),
        (
            String::from(
                "200 OK\r\nContent-Type: application/json\r\n\r\n{\"models\":[{\"name\":\"one\",\"size\":1500000000,\"details\":{} }]}",
            ),
            "count",
        ),
    ] {
        display
            .dispatch(Input::Stroke("Enter", Held::default(), false), |f, _| Ok(f))
            .unwrap();
        let mut peer = receive(&listener);
        if let Err(e) = write!(peer, "HTTP/1.1 {response}") {
            assert!(response.len() > 8 << 20 && matches!(e.kind(), std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted), "{e}");
        }
        drop(peer);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        display.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        assert!(display.host.find(expected).is_some(), "missing {expected}");
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    assert_eq!(display.host.text("count").as_deref(), Some("1"));
    assert_eq!(display.host.text("name-0").as_deref(), Some("one"));
    assert_eq!(display.host.text("size-0").as_deref(), Some("1.5 GB"));

    display
        .dispatch(Input::Stroke("Enter", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    let mut peer = receive(&listener);
    peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{")
        .unwrap();
    drop(display);
    match peer.read(&mut [0]) {
        Ok(0) => (),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => (),
        result => panic!("closing the window left the read open: {result:?}"),
    }
}

#[test]
fn seeded_send_posts_one_confirmed_draft_and_keeps_the_next_edit() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let plan = contract::compile(&UI.replace(ORIGIN, &origin)).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut app = Display::with_calls(plan, service(&origin), (640, 480), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let press = |app: &mut Display<LocalForm>, name: &str| {
        let target = app
            .host
            .find(name)
            .unwrap_or_else(|| panic!("missing {name}"));
        app.host.press(target).unwrap();
        app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    };
    let reply = |app: &mut Display<LocalForm>, mut peer: std::net::TcpStream, json: &str| {
        write!(
            peer,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{json}"
        )
        .unwrap();
        drop(peer);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    };
    app.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    press(&mut app, "connect");
    reply(
        &mut app,
        receive(&listener),
        r#"{"models":[{"name":"cedar","size":32000000},{"name":"tea","size":12000000}]}"#,
    );
    press(&mut app, "model-1");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let first = draft.replace(0..0, "old").unwrap().unwrap();
    app.deliver(app.targets().edit(first), |f, _| Ok(f))
        .unwrap();
    press(&mut app, "review");
    let question = "How do you say “tea”?\nお茶";
    let edit = draft.replace(0..3, question).unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("send").is_none());
    press(&mut app, "review");
    assert_eq!(app.host.text("outgoing").as_deref(), Some(question));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let button = app.host.find("send").unwrap();
    press(&mut app, "send");
    app.host.press(button).unwrap();
    assert!(app.host.find("send").is_none());
    let (peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({
            "model":"tea","messages":[{"role":"user","content":question}],"stream":false
        })
    );
    let edit = draft
        .replace(0..question.encode_utf16().count(), "another question")
        .unwrap()
        .unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    reply(
        &mut app,
        peer,
        r#"{"done":true,"message":{"role":"assistant","content":"Ocha"}}"#,
    );
    assert_eq!(app.host.text("reply").as_deref(), Some("Ocha"));
    assert_eq!(app.host.field_text(face.field.node), "another question");
    press(&mut app, "review");
    assert!(app.host.find("previous").is_none());
    press(&mut app, "include");
    assert_eq!(app.host.text("previous").as_deref(), Some(question));
    assert_eq!(app.host.text("context").as_deref(), Some("Ocha"));
    press(&mut app, "include");
    assert!(app.host.find("previous").is_none());
    assert!(app.host.find("context").is_none());
    press(&mut app, "include");
    let edit = draft
        .replace(0..draft.units(), "Say more")
        .unwrap()
        .unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("send").is_none());
    press(&mut app, "review");
    assert!(app.host.find("previous").is_none());
    press(&mut app, "include");
    assert_eq!(app.host.text("outgoing").as_deref(), Some("Say more"));
    assert_eq!(app.host.text("destination").as_deref(), Some("Model: tea"));
    let review = &app.host.presented().unwrap().scrollers[0];
    assert!(
        review.content <= review.port.h as f32 + 1.,
        "short follow-up needs {} pixels in a {} pixel review",
        review.content,
        review.port.h
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let button = app.host.find("send").unwrap();
    press(&mut app, "send");
    app.host.press(button).unwrap();
    let (peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({
            "model":"tea","stream":false,"messages":[
                {"role":"user","content":question},
                {"role":"assistant","content":"Ocha"},
                {"role":"user","content":"Say more"}
            ]
        })
    );
    let edit = draft.replace(0..draft.units(), "Third").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    reply(
        &mut app,
        peer,
        r#"{"done":true,"message":{"role":"assistant","content":"Green tea"}}"#,
    );
    press(&mut app, "older");
    assert_eq!(app.host.text("question").as_deref(), Some(question));
    assert_eq!(app.host.text("reply").as_deref(), Some("Ocha"));
    assert_eq!(app.host.field_text(face.field.node), "Third");
    press(&mut app, "latest");
    assert_eq!(app.host.text("reply").as_deref(), Some("Green tea"));
    press(&mut app, "older");
    press(&mut app, "review");
    assert!(app.host.find("older").is_none());
    assert_eq!(app.host.text("outgoing").as_deref(), Some("Third"));
    assert!(app.host.find("previous").is_none());
    press(&mut app, "include");
    assert_eq!(app.host.text("previous").as_deref(), Some("Say more"));
    assert_eq!(app.host.text("context").as_deref(), Some("Green tea"));
    press(&mut app, "back");
    press(&mut app, "model-1");
    assert!(app.host.find("older").is_none());
    press(&mut app, "review");
    assert!(app.host.find("include").is_none());
    press(&mut app, "send");
    let (peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json["messages"],
        serde_json::json!([{"role":"user","content":"Third"}])
    );
    let long = "A".repeat(70000);
    reply(
        &mut app,
        peer,
        &format!(r#"{{"done":true,"message":{{"role":"assistant","content":"{long}"}}}}"#),
    );
    assert!(app.host.find("history-limit").is_some());
    press(&mut app, "review");
    assert!(app.host.find("context-limit").is_some());
    assert!(app.host.find("include").is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    press(&mut app, "revise");
    for invalid in [
        r#"{"done":false,"message":{"role":"assistant","content":"partial"}}"#,
        r#"{"done":true,"message":{"role":"user","content":"echo"}}"#,
        "not JSON",
    ] {
        press(&mut app, "review");
        assert!(app.host.find("include").is_none());
        press(&mut app, "send");
        let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
        reply(&mut app, peer, invalid);
        assert!(app.host.find("uncertain").is_some());
        assert!(app.host.find("older").is_none());
        assert!(app.host.find("reply").is_none());
        assert!(app.host.find("send").is_none());
    }

    // Fill the history, then lose the reply that displaces its oldest pair.
    for i in 1..=9 {
        press(&mut app, "review");
        press(&mut app, "send");
        let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
        reply(
            &mut app,
            peer,
            &format!(r#"{{"done":true,"message":{{"role":"assistant","content":"reply {i}"}}}}"#),
        );
    }
    press(&mut app, "review");
    press(&mut app, "send");
    let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
    assert!(app.host.find("older").is_none());
    reply(&mut app, peer, "not JSON");
    for i in (2..=9).rev() {
        press(&mut app, "older");
        assert_eq!(app.host.text("reply").unwrap(), format!("reply {i}"));
    }
    assert_eq!(
        app.host.text("position").as_deref(),
        Some("Earlier · 8 of 8")
    );
    press(&mut app, "newer");
    assert_eq!(app.host.text("reply").as_deref(), Some("reply 3"));
    let edit = draft.replace(0..draft.units(), "Fresh").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert_eq!(app.host.text("reply").as_deref(), Some("reply 3"));
    assert!(app.host.find("uncertain").is_some());
    press(&mut app, "review");
    assert!(app.host.find("uncertain").is_some());
    assert!(app.host.find("include").is_none());
    assert_eq!(app.host.text("outgoing").as_deref(), Some("Fresh"));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    press(&mut app, "send");
    let (_, body) = request(&listener, "POST /api/chat HTTP/1.1");
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json["messages"],
        serde_json::json!([{"role":"user","content":"Fresh"}])
    );
}
