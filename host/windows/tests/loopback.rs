#![cfg(feature = "local-chat")]

#[path = "../src/win32/attention.rs"]
mod attention;
#[path = "../build_input.rs"]
mod build_input;
#[path = "../chat/service.rs"]
mod service;
use exact_windows::{Display, Held, Input, LocalForm, LocalGet, Program};
use service::Session;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

const UI: &str = include_str!("../../../apps/local-chat/app.contract");
const ORIGIN: &str = "http://127.0.0.1:11434";

#[test]
fn seeded_build_diagnostic_names_the_authored_file_and_contract_span() {
    let path = "../../apps/local-chat/app.contract";
    let source = "component App\n  view\n    text missingValue\n";
    let error = contract::compile(source).err().expect("unknown binding");
    let message = build_input::diagnostic(path, &error);
    assert!(
        message.starts_with("apps/local-chat/app.contract:3:10 [type-unknown-name] "),
        "{message}"
    );
    assert!(message.contains("missingValue"));
    build_input::require(
        path,
        contract::compile(&source.replace("missingValue", "42")),
    );
}

#[test]
fn seeded_restore_retires_a_queued_taskbar_request() {
    let mut window = attention::Attention::default();
    assert!(!window.request(0));
    window.resize(true);
    let first = window.epoch();
    assert!(window.request(first));
    assert!(!window.request(first));
    assert!(!window.resize(false));
    window.resize(true);
    assert!(!window.take(false));
    assert!(!window.request(first));
    assert!(window.request(window.epoch()));
    assert!(!window.take(true));
    assert!(!window.take(false));
    assert!(window.request(window.epoch()));
    assert!(window.take(false));
    assert!(!window.take(false));
    assert!(window.resize(false));
    assert!(!window.resize(false));
}

fn service(origin: &str) -> LocalForm {
    LocalForm {
        post: format!("{origin}/api/chat"),
        read: LocalGet {
            url: format!("{origin}/api/tags"),
            manifest: include_str!("../../../apps/local-chat/app.json").replace(ORIGIN, origin),
        },
    }
}

#[test]
fn seeded_only_the_declared_origin_and_path_can_connect() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/local-chat/app.contract");
    let error = contract::compile_path(&path)
        .err()
        .expect("unsupported host");
    assert_eq!(error.id, "ndjson-post-target", "{}", error.message);
    let dynamic =
        contract::compile(&UI.replace("scrollFollowEnd=true", "scrollFollowEnd=streamed")).unwrap();
    let calls = Session::new(&dynamic, service(ORIGIN)).unwrap();
    assert!(
        matches!(Display::with_calls(dynamic, calls, (440,360),96, || {}), Err(why) if why.contains("scrollFollowEnd"))
    );
    let plan = contract::compile(UI).unwrap();
    let enabled =
        contract::compile(&UI.replace("state flash = false", "state flash = true")).unwrap();
    let local = Session::new(&enabled, service(ORIGIN)).unwrap();
    assert!(
        matches!(Display::with_calls(enabled, local, (440,360),96, || {}), Err(why) if why.contains("start false"))
    );
    let refused = |endpoint| {
        let local = Session::new(&plan, endpoint).unwrap();
        Display::with_calls(plan.clone(), local, (440, 360), 96, || {}).is_err()
    };
    assert!(refused(service("http://127.0.0.1:1")));
    for (from, to) in [
        ("\"stream\"", "\"model\""),
        ("\"receiving\"", "\"draft\""),
        ("\"opened\"", "\"append\""),
        ("\"append\"", "\"pick\""),
        ("60000", "0"),
        ("\"ask\"", "\"catalogue\""),
    ] {
        let mut invalid = service(ORIGIN);
        invalid.read.manifest = invalid.read.manifest.replace(from, to);
        assert!(refused(invalid), "{from} -> {to}");
    }
    for grant in ["net.fetch", "clipboard.write", "fs.write doc:/"] {
        let mut missing = service(ORIGIN);
        missing.read.manifest = missing.read.manifest.replace(grant, "unrelated");
        assert!(refused(missing), "{grant}");
    }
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
        .replace("  view:\n    column keydown=cancelLeave ", key_handler);
    let plan = contract::compile(&source).unwrap();
    let local = Session::new(&plan, service(&origin)).unwrap();
    let mut window = Display::with_calls(plan, local, (440, 360), 96, || {}).unwrap();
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
    let local = Session::new(&plan, service(&origin)).unwrap();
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
                "200 OK\r\nContent-Type: application/json\r\nContent-Type: Application/X-NDJSON; charset=utf-8\r\n\r\n{\"models\":[]}\n",
            ),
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

    // A stream can stay silent. Refuse it while the server still holds the body.
    for media in [
        "text/event-stream",
        "application/ndjson",
        "application/json-seq",
    ] {
        display
            .dispatch(Input::Stroke("Enter", Held::default(), false), |f, _| Ok(f))
            .unwrap();
        let mut stream = receive(&listener);
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {media}\r\n\r\n").unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        display.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        assert!(display.host.find("failed").is_some(), "{media}");
    }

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

fn point(app: &Display<Session>, name: &str) -> (i32, i32) {
    let node = app.host.find(name).unwrap();
    let rect = app
        .host
        .presented()
        .unwrap()
        .controls
        .iter()
        .find(|control| control.node == node)
        .unwrap()
        .rect;
    (rect.x + 8, rect.y + 8)
}

#[test]
fn seeded_send_posts_one_confirmed_draft_and_keeps_the_next_edit() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let plan = contract::compile(&UI.replace(ORIGIN, &origin)).unwrap();
    let (tx, rx) = mpsc::channel();
    let local = Session::new(&plan, service(&origin)).unwrap();
    let mut app = Display::with_calls(plan, local, (640, 480), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let (copy, copied) = mpsc::channel();
    let (save, saved) = mpsc::channel();
    app.host
        .on_copy(move |text| copy.send(text.to_owned()).unwrap());
    app.host.on_text_export(move |name, text| {
        save.send((name.to_owned(), text.to_owned())).unwrap();
    });
    let press = |app: &mut Display<Session>, name: &str| {
        let target = app
            .host
            .find(name)
            .unwrap_or_else(|| panic!("missing {name}"));
        app.host.press(target).unwrap();
        app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    };
    let wait =
        |app: &mut Display<Session>, label: &str, ready: &dyn Fn(&Display<Session>) -> bool| {
            let end = std::time::Instant::now() + Duration::from_secs(5);
            while !ready(app) {
                rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now()))
                    .unwrap_or_else(|_| {
                        panic!(
                            "waiting for {label}, status {:?}, partial {:?}, failure {:?}",
                            app.host.text("waiting"),
                            app.host.text("partial"),
                            app.host.text("uncertain")
                        )
                    });
                app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
            }
        };
    let reply = |app: &mut Display<Session>, mut peer: std::net::TcpStream, json: &str| {
        write!(
            peer,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{json}"
        )
        .unwrap();
        drop(peer);
        wait(app, "one answer", &|app| {
            app.host.find("waiting").is_none() && app.host.find("pending").is_none()
        });
    };
    let show = |frame, _| Ok(frame);
    let watch = app.targets().watch_buttons();
    let command = |name: &str| {
        watch
            .current()
            .iter()
            .find(|button| button.name == name)
            .map(|button| button.id)
            .expect(name)
    };
    let invoke = |name: &str| watch.invoke(command(name)).expect(name);
    app.dispatch(Input::Expose, show).unwrap();
    app.deliver(invoke("Connect"), show).unwrap();
    reply(
        &mut app,
        receive(&listener),
        r#"{"models":[{"name":"cedar","size":32000000},{"name":"tea","size":12000000}]}"#,
    );
    let model = command("Use tea");
    app.deliver(watch.invoke(model).unwrap(), show).unwrap();
    assert!(watch.invoke(model).is_none());
    assert!(watch.invoke(command("Review")).is_none(), "empty draft");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let first = draft.replace(0..0, "old").unwrap().unwrap();
    app.deliver(app.targets().edit(first), |f, _| Ok(f))
        .unwrap();
    assert!(
        app.dispatch(Input::Close, show).unwrap(),
        "lost unsent text"
    );
    assert_eq!(app.host.focus(), Some(app.host.find("stay").unwrap()));
    assert!(saved.try_recv().is_err());
    let save_draft = invoke("Save draft…");
    app.deliver(invoke("Save draft…"), show).unwrap();
    assert_eq!(saved.try_recv().unwrap(), ("Draft.md".into(), "old".into()));
    assert!(
        app.host.find("discard").is_some(),
        "cancel must leave the choice open"
    );
    assert!(app
        .dispatch(Input::Stroke("Escape", Held::default(), false), show)
        .unwrap());
    assert!(app.host.find("discard").is_none());
    assert_eq!(app.host.field_text(face.field.node), "old");
    app.deliver(invoke("Review"), show).unwrap();
    let confirm = "Send once to tea, 1 message";
    let prior = command(confirm);
    let queued = watch.invoke(prior).unwrap();
    app.deliver(invoke("Turn on taskbar flash"), show).unwrap();
    command("Turn off taskbar flash");
    assert!(watch.invoke(prior).is_none());
    app.deliver(queued, show).unwrap();
    let send = command(confirm);
    let pending = watch.invoke(send).unwrap();
    assert!(app.host.find("flash-note").is_some());
    let question = "How do you say “tea”?\nお茶";
    let edit = draft.replace(0..3, question).unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("send").is_none());
    assert!(watch.invoke(send).is_none());
    assert!(app.dispatch(Input::Close, show).unwrap());
    app.deliver(save_draft, show).unwrap();
    assert!(saved.try_recv().is_err(), "saved a replacement draft");
    press(&mut app, "save-draft");
    assert_eq!(
        saved.try_recv().unwrap(),
        ("Draft.md".into(), question.into())
    );
    press(&mut app, "stay");
    press(&mut app, "review");
    app.deliver(pending, show).unwrap();
    assert!(app.host.find("flash-note").is_none());
    assert_eq!(app.host.text("outgoing").as_deref(), Some(question));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let button = app.host.find("send").unwrap();
    let (send_x, send_y) = point(&app, "send");
    let once = command(confirm);
    let duplicate = watch.invoke(once).unwrap();
    app.deliver(invoke(confirm), show).unwrap();
    app.deliver(duplicate, show).unwrap();
    assert!(watch.invoke(once).is_none());
    app.host.press(button).unwrap();
    assert!(app.host.find("send").is_none());
    assert_eq!(app.host.title(), Some("Replying — Local Chat"));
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
    assert_eq!(app.host.title(), Some("Reply ready — Local Chat"));
    assert!(!app.host.take_post_attention());
    assert_eq!(app.host.text("reply").as_deref(), Some("Ocha"));
    assert!(
        app.host.find("new-message").is_none(),
        "keep the next draft"
    );
    assert!(app.host.find("copy-reply").is_some());
    assert!(app.host.find("save-reply").is_some());
    // A fast reply may arrive between two clicks at the Send position.
    for input in [Input::Down(send_x, send_y), Input::Up(send_x, send_y)] {
        app.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert!(copied.try_recv().is_err() && saved.try_recv().is_err());
    assert_eq!(app.host.field_text(face.field.node), "another question");
    press(&mut app, "review");
    assert!(app.host.find("copy-reply").is_none());
    assert!(app.host.find("save-reply").is_none());
    assert_eq!(app.host.title(), Some("Local Chat"));
    assert!(app.host.find("previous").is_none());
    for option in ["attention", "attention", "stream", "stream", "include"] {
        let (x, y) = point(&app, "send");
        app.dispatch(Input::Down(x, y), show).unwrap();
        press(&mut app, option);
        app.dispatch(Input::Up(x, y), show).unwrap();
        assert!(
            app.host.find("send").is_some(),
            "sent after changing {option}"
        );
    }
    command("Send once to tea, 3 messages");
    drop(watch);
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
    press(&mut app, "attention");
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
    assert!(app.host.take_post_attention());
    assert!(!app.host.take_post_attention());
    press(&mut app, "older");
    assert_eq!(app.host.text("question").as_deref(), Some(question));
    assert_eq!(app.host.text("reply").as_deref(), Some("Ocha"));
    press(&mut app, "switch-part");
    assert!(app.host.find("reply").is_none());
    assert!(app.host.find("save-reply").is_none());
    assert!(
        app.host.find("reuse-question").is_none(),
        "keep the edited draft"
    );
    press(&mut app, "latest");
    assert_eq!(app.host.text("reply").as_deref(), Some("Green tea"));
    assert!(!app.host.take_post_attention());
    press(&mut app, "older");
    for name in ["copy-reply", "save-reply"] {
        let (x, y) = point(&app, name);
        app.dispatch(Input::Down(x, y), |f, _| Ok(f)).unwrap();
        press(&mut app, "latest");
        assert_eq!(point(&app, name), (x, y));
        app.dispatch(Input::Up(x, y), |f, _| Ok(f)).unwrap();
        assert!(copied.try_recv().is_err() && saved.try_recv().is_err());
        press(&mut app, "older");
    }
    let keep = |app: &mut Display<Session>, expected: &str| {
        for name in ["copy-reply", "save-reply"] {
            let (x, y) = point(app, name);
            for event in [Input::Down(x, y), Input::Up(x, y)] {
                app.dispatch(event, |f, _| Ok(f)).unwrap();
            }
        }
        assert_eq!(copied.try_recv().unwrap(), expected);
        assert_eq!(
            saved.try_recv().unwrap(),
            ("Model reply.md".into(), expected.into())
        );
        assert!(copied.try_recv().is_err() && saved.try_recv().is_err());
    };
    keep(&mut app, "Ocha");
    press(&mut app, "latest");
    keep(&mut app, "Green tea");
    let preview = |app: &mut Display<Session>, expected: &str| {
        press(app, "export-chat");
        assert!(app.host.find("older").is_none());
        assert!(app.host.find("review").is_none());
        wait(app, expected, &|app| app.host.find(expected).is_some());
        assert!(saved.try_recv().is_err());
    };
    preview(&mut app, "save-chat");
    assert_eq!(app.host.text("prompt-0").as_deref(), Some(question));
    assert_eq!(app.host.text("answer-1").as_deref(), Some("Green tea"));
    let (x, y) = point(&app, "save-chat");
    app.dispatch(Input::Down(x, y), |f, _| Ok(f)).unwrap();
    press(&mut app, "cancel-export");
    app.dispatch(Input::Up(x, y), |f, _| Ok(f)).unwrap();
    let save_preview = |app: &mut Display<Session>| {
        preview(app, "save-chat");
        let (x, y) = point(app, "save-chat");
        for event in [Input::Down(x, y), Input::Up(x, y)] {
            app.dispatch(event, |f, _| Ok(f)).unwrap();
        }
        let (name, text) = saved.try_recv().unwrap();
        assert_eq!(name, "Conversation.json");
        text
    };
    let text = save_preview(&mut app);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        serde_json::json!({
            "messages": [
                {"role":"user", "content": question},
                {"role":"assistant", "content":"Ocha"},
                {"role":"user", "content":"Say more"},
                {"role":"assistant", "content":"Green tea"}
            ]
        })
    );
    press(&mut app, "cancel-export");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(app.host.field_text(face.field.node), "Third");
    assert_eq!(app.host.text("reply").as_deref(), Some("Green tea"));
    press(&mut app, "older");
    preview(&mut app, "save-chat");
    let (x, y) = point(&app, "save-chat");
    app.dispatch(Input::Down(x, y), show).unwrap();
    press(&mut app, "export-scope");
    wait(&mut app, "one exchange", &|app| {
        app.host.find("save-chat").is_some() && app.host.find("answer-1").is_none()
    });
    app.dispatch(Input::Up(x, y), show).unwrap();
    assert!(saved.try_recv().is_err());
    assert_eq!(app.host.text("prompt-0").as_deref(), Some(question));
    assert_eq!(app.host.text("answer-0").as_deref(), Some("Ocha"));
    let (x, y) = point(&app, "save-chat");
    for event in [Input::Down(x, y), Input::Up(x, y)] {
        app.dispatch(event, show).unwrap();
    }
    let (name, text) = saved.try_recv().unwrap();
    assert_eq!(name, "Exchange.json");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        serde_json::json!({"messages": [
            {"role":"user", "content": question},
            {"role":"assistant", "content":"Ocha"}
        ]})
    );
    let (x, y) = point(&app, "save-chat");
    app.dispatch(Input::Down(x, y), show).unwrap();
    press(&mut app, "export-format");
    let note_ready = |app: &Display<Session>| app.host.find("save-markdown").is_some();
    wait(&mut app, "one note", &note_ready);
    app.dispatch(Input::Up(x, y), show).unwrap();
    assert!(saved.try_recv().is_err(), "held press changed format");
    let save_note = |app: &mut Display<Session>| {
        let (x, y) = point(app, "save-markdown");
        for event in [Input::Down(x, y), Input::Up(x, y)] {
            app.dispatch(event, show).unwrap();
        }
        saved.try_recv().unwrap()
    };
    let first = format!("## You\n\n{question}\n\n## Assistant\n\nOcha\n");
    assert_eq!(save_note(&mut app), ("Exchange.md".into(), first.clone()));
    press(&mut app, "export-scope");
    wait(&mut app, "all messages in a note", &note_ready);
    let both = format!("{first}\n## You\n\nSay more\n\n## Assistant\n\nGreen tea\n");
    assert_eq!(save_note(&mut app), ("Conversation.md".into(), both));
    press(&mut app, "cancel-export");
    preview(&mut app, "save-chat");
    assert_eq!(app.host.text("answer-1").as_deref(), Some("Green tea"));
    press(&mut app, "cancel-export");
    assert_eq!(app.host.field_text(face.field.node), "Third");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    press(&mut app, "review");
    assert!(app.host.find("older").is_none());
    assert_eq!(app.host.text("outgoing").as_deref(), Some("Third"));
    assert!(app.host.find("previous").is_none());
    press(&mut app, "include");
    assert_eq!(app.host.text("previous").as_deref(), Some("Say more"));
    assert_eq!(app.host.text("context").as_deref(), Some("Green tea"));
    press(&mut app, "back");
    assert!(app.host.find("model-1").is_none(), "lost the conversation");
    assert!(app.host.find("send").is_none());
    press(&mut app, "stay");
    assert_eq!(app.host.text("context").as_deref(), Some("Green tea"));
    press(&mut app, "back");
    assert!(app.dispatch(Input::Close, show).unwrap());
    assert!(
        app.host.find("save-draft").is_none(),
        "switch keeps the draft"
    );
    press(&mut app, "discard");
    assert_eq!(app.host.field_text(face.field.node), "Third");
    press(&mut app, "model-1");
    assert!(app.host.find("older").is_none());

    let prompt = "Which leaves should I pick?\n".repeat(100);
    let edit = draft.replace(0..draft.units(), &prompt).unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    press(&mut app, "review");
    assert_eq!(app.host.text("outgoing").unwrap(), prompt);
    let pane = |app: &Display<Session>| app.host.presented().unwrap().scrollers[0];
    let stroke = |app: &mut Display<Session>, key| {
        app.dispatch(Input::Stroke(key, Held::default(), false), show)
            .unwrap();
    };
    let clear_of_focus = |app: &Display<Session>, label| {
        let id = app.host.find(label).unwrap();
        let text = app.host.snapshot().item(id).unwrap().node;
        assert!(
            text.width + 8. <= pane(app).port.w as f32,
            "focus covers {label}"
        );
    };
    clear_of_focus(&app, "outgoing");
    stroke(&mut app, "PageDown");
    assert!(pane(&app).offset > 0., "cannot read the rest of the draft");
    stroke(&mut app, "Escape");
    assert_eq!(app.host.focus(), Some(face.field.node));
    assert!(app.host.find("send").is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    press(&mut app, "review");
    assert_eq!(pane(&app).offset, 0.);
    stroke(&mut app, "End");
    assert!(pane(&app).offset + pane(&app).port.h as f32 >= pane(&app).content - 1.);
    press(&mut app, "send");
    let (peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["messages"][0]["content"],
        prompt
    );
    let port = pane(&app).port;
    app.dispatch(Input::Wheel(port.x + 10, port.y + 10, 96.), |f, _| Ok(f))
        .unwrap();
    assert_eq!(pane(&app).offset, 96.);
    let edit = draft.replace(0..draft.units(), "Third").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    let focus = app.host.focus();
    reply(
        &mut app,
        peer,
        r#"{"done":true,"message":{"role":"assistant","content":"The newest two."}}"#,
    );
    assert_eq!(app.host.focus(), focus);
    assert_eq!(app.host.text("reply").as_deref(), Some("The newest two."));
    assert!(
        pane(&app).content <= pane(&app).port.h as f32 + 1.,
        "short answer below the fold"
    );
    assert_eq!(pane(&app).offset, 0.);
    press(&mut app, "switch-part");
    assert_eq!(app.host.text("question").unwrap(), prompt);
    assert!(app.host.find("copy-reply").is_none());
    app.dispatch(Input::Stroke("PageDown", Held::default(), false), |f, _| {
        Ok(f)
    })
    .unwrap();
    assert!(pane(&app).offset > 0.);
    press(&mut app, "switch-part");
    assert_eq!(pane(&app).offset, 0.);
    assert_eq!(app.host.text("reply").as_deref(), Some("The newest two."));
    assert_eq!(app.host.field_text(face.field.node), "Third");

    preview(&mut app, "save-chat");
    let transcript = app.host.find("transcript").unwrap();
    for _ in 0..app.host.presented().unwrap().controls.len() {
        if app.host.focus() == Some(transcript) {
            break;
        }
        stroke(&mut app, "Tab");
    }
    assert_eq!(app.host.focus(), Some(transcript));
    clear_of_focus(&app, "prompt-0");
    stroke(&mut app, "PageDown");
    assert!(pane(&app).offset > 0.);
    stroke(&mut app, "Escape");
    assert!(app.host.find("save-chat").is_none());
    assert!(saved.try_recv().is_err());
    assert_eq!(app.host.focus(), app.host.find("export-chat"));

    press(&mut app, "review");
    press(&mut app, "include");
    let review = app.host.find("review-text").unwrap();
    assert_eq!(app.host.focus(), Some(review));
    assert_eq!(pane(&app).offset, 0.);
    stroke(&mut app, "End");
    assert!(pane(&app).offset > 0.);
    press(&mut app, "include");
    assert_eq!(pane(&app).offset, 0.);
    press(&mut app, "send");
    let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
    // An oversized answer must leave the earlier exchange available for export.
    let answer =
        serde_json::json!({"done":true,"message":{"role":"assistant","content":"a".repeat(16385)}});
    reply(&mut app, peer, &answer.to_string());
    assert!(app.host.find("format-reply").is_none());
    assert!(app.host.find("copy-reply").is_some());
    press(&mut app, "older");
    preview(&mut app, "export-limit");
    assert!(app.host.find("save-chat").is_none());
    press(&mut app, "export-scope");
    wait(&mut app, "shorter preview", &|app| {
        app.host.find("save-chat").is_some()
    });
    assert_eq!(
        app.host.text("answer-0").as_deref(),
        Some("The newest two.")
    );
    assert!(app.host.find("answer-1").is_none());
    press(&mut app, "export-scope");
    assert!(app.host.find("save-chat").is_none());
    assert!(app.host.find("export-limit").is_some());
    press(&mut app, "cancel-export");
    press(&mut app, "back");
    press(&mut app, "discard");
    press(&mut app, "model-1");

    let envelope = serde_json::json!({"messages": [
        {"role":"user","content":"Third"},
        {"role":"assistant","content":""}
    ]})
    .to_string()
    .len();
    let prefix = format!("茶🦊\"\\{}", "\u{1}".repeat(10900));
    let fill = 65536 - envelope - (serde_json::to_string(&prefix).unwrap().len() - 2);
    for extra in [0, 1] {
        press(&mut app, "review");
        press(&mut app, "send");
        let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
        let content = format!("{prefix}{}", "a".repeat(fill + extra));
        let data =
            serde_json::json!({"done":true,"message":{"role":"assistant","content":content}});
        reply(&mut app, peer, &data.to_string());
        assert_eq!(pane(&app).offset, 0., "single answers start at the top");
        if extra == 0 {
            let text = save_preview(&mut app);
            assert_eq!(text.len(), 65536);
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).unwrap()["messages"][1]["content"],
                content
            );
        } else {
            preview(&mut app, "export-limit");
            assert!(app.host.find("save-chat").is_none());
        }
        press(&mut app, "cancel-export");
    }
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
    assert!(app.host.find("output-limit").is_some());
    assert!(app.host.find("copy-reply").is_none());
    assert!(app.host.find("save-reply").is_none());
    preview(&mut app, "export-limit");
    assert!(app.host.find("save-chat").is_none());
    press(&mut app, "cancel-export");
    press(&mut app, "review");
    assert!(app.host.find("context-limit").is_some());
    assert!(app.host.find("include").is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    press(&mut app, "revise");
    press(&mut app, "review");
    press(&mut app, "send");
    let (mut stream, _) = request(&listener, "POST /api/chat HTTP/1.1");
    writeln!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n{}",
        r#"{"done":true,"message":{"role":"assistant","content":"one row"}}"#,
    )
    .unwrap();
    drop(stream);
    wait(&mut app, "refusal of NDJSON", &|app| {
        app.host.find("waiting").is_none()
    });
    assert!(app.host.find("uncertain").is_some());
    assert!(app.host.find("reply").is_none());
    assert!(app.host.find("copy-reply").is_none());
    assert!(app.host.find("older").is_none());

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
        assert!(app.host.find("copy-reply").is_none());
        assert!(app.host.find("save-reply").is_none());
        assert!(app.host.find("older").is_none());
        assert!(app.host.find("reply").is_none());
        assert!(app.host.find("send").is_none());
    }

    press(&mut app, "review");
    press(&mut app, "send");
    let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
    reply(
        &mut app,
        peer,
        r#"{"done":true,"message":{"role":"assistant","content":"a\u0000b"}}"#,
    );
    assert!(app.host.find("output-limit").is_some());
    assert!(app.host.find("copy-reply").is_none());
    assert!(app.host.find("save-reply").is_none());

    preview(&mut app, "export-limit");
    assert!(app.host.find("save-chat").is_none());
    press(&mut app, "cancel-export");

    // Fill the history, then lose the reply that displaces its oldest pair.
    for i in 1..=9 {
        let area = app.input_face().unwrap().0.area;
        press(&mut app, "review");
        press(&mut app, "send");
        let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
        reply(
            &mut app,
            peer,
            &format!(r#"{{"done":true,"message":{{"role":"assistant","content":"reply {i}"}}}}"#),
        );
        assert_eq!(
            app.input_face().unwrap().0.area,
            area,
            "reply must not rewrap the draft"
        );
        assert!(
            app.host.find("new-message").is_some(),
            "offer a fresh draft"
        );
        if i == 3 {
            press(&mut app, "older");
            press(&mut app, "switch-part");
            let (x, y) = point(&app, "reuse-question");
            app.dispatch(Input::Down(x, y), |f, _| Ok(f)).unwrap();
            press(&mut app, "older");
            press(&mut app, "switch-part");
            assert_eq!(point(&app, "reuse-question"), (x, y));
            app.dispatch(Input::Up(x, y), |f, _| Ok(f)).unwrap();
            assert!(app.take_replacement().is_none());
            press(&mut app, "latest");
        }
        if i == 2 {
            press(&mut app, "older");
            assert!(app.host.find("new-message").is_none());
            press(&mut app, "latest");
            press(&mut app, "new-message");
            let (revision, clear) = app.take_replacement().unwrap();
            assert_eq!(revision, draft.revision());
            assert_eq!(clear.range, Some([0, 4096]));
            assert!(clear.text.is_empty());
            assert!(!app.host.field_text(face.field.node).is_empty());
            let edit = draft.replace(0..draft.units(), "").unwrap().unwrap();
            app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
            assert!(app.host.find("new-message").is_none());
            assert_eq!(app.host.text("reply").as_deref(), Some("reply 2"));
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            press(&mut app, "older");
            assert!(app.host.find("reuse-question").is_none());
            press(&mut app, "switch-part");
            let expected = app.host.text("question").unwrap();
            press(&mut app, "reuse-question");
            let (revision, reuse) = app.take_replacement().unwrap();
            assert_eq!(revision, draft.revision());
            assert_eq!(reuse.range, Some([0, 4096]));
            assert_eq!(reuse.text, expected);
            let edit = draft.replace(0..0, &reuse.text).unwrap().unwrap();
            app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
            assert!(app.host.find("reuse-question").is_none());
            assert!(app.host.find("send").is_none());
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock
            );
            press(&mut app, "latest");
            let edit = draft.replace(0..draft.units(), "Next").unwrap().unwrap();
            app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
        }
    }
    press(&mut app, "review");
    press(&mut app, "send");
    let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
    assert!(app.host.find("older").is_none());
    reply(&mut app, peer, "not JSON");
    assert!(app.host.find("new-message").is_none());
    preview(&mut app, "save-chat");
    assert!(app.host.find("omissions").is_some());
    assert_eq!(app.host.text("answer-0").as_deref(), Some("reply 2"));
    assert_eq!(app.host.text("answer-7").as_deref(), Some("reply 9"));
    assert!(app.host.find("answer-8").is_none());
    press(&mut app, "cancel-export");
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("h", ctrl, false), show).unwrap();
    assert_eq!(app.host.text("excerpt-0").as_deref(), Some("reply 2"));
    assert_eq!(app.host.text("excerpt-7").as_deref(), Some("reply 9"));
    assert!(app.host.find("excerpt-8").is_none());
    assert!(app.host.find("uncertain").is_some());
    assert!(app.host.find("save-reply").is_none());
    app.dispatch(Input::Stroke("Escape", Held::default(), false), show)
        .unwrap();
    assert!(app.host.find("excerpt-0").is_none());
    assert_eq!(app.host.text("position").as_deref(), Some("Latest"));
    app.dispatch(Input::Stroke("h", ctrl, false), show).unwrap();
    for _ in 0..8 {
        app.dispatch(Input::Stroke("Tab", Held::default(), false), show)
            .unwrap();
    }
    app.dispatch(Input::Stroke("Enter", Held::default(), false), show)
        .unwrap();
    assert_eq!(app.host.text("reply").as_deref(), Some("reply 9"));
    press(&mut app, "latest");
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
    press(&mut app, "history");
    assert!(app.host.find("copy-reply").is_none());
    press(&mut app, "exchange-5");
    assert_eq!(app.host.text("reply").as_deref(), Some("reply 7"));
    assert_eq!(app.host.field_text(face.field.node), "Fresh");
    assert!(app.host.find("uncertain").is_some());
    press(&mut app, "history");
    press(&mut app, "review");
    assert!(app.host.find("history").is_none());
    assert!(app.host.find("excerpt-0").is_none());
    assert!(app.host.find("uncertain").is_some());
    assert!(app.host.find("include").is_none());
    assert_eq!(app.host.text("outgoing").as_deref(), Some("Fresh"));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    press(&mut app, "send");
    let (peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        json["messages"],
        serde_json::json!([{"role":"user","content":"Fresh"}])
    );

    reply(&mut app, peer, "not JSON");
    press(&mut app, "back");
    press(&mut app, "discard");
    press(&mut app, "model-1");
    let start = |app: &mut Display<Session>, toggle| {
        press(app, "review");
        press(app, "attention");
        if toggle {
            press(app, "stream");
        }
        press(app, "send");
        let (mut peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["stream"], true);
        assert_eq!(json["messages"].as_array().unwrap().len(), 1);
        peer.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
        peer
    };
    let fragment = |peer: &mut std::net::TcpStream, text: &str, done: bool| {
        writeln!(
            peer,
            "{}",
            serde_json::json!({"message":{"role":"assistant","content":text},"done":done})
        )
        .unwrap();
    };
    let mut live = start(&mut app, true);
    assert_eq!(app.host.title(), Some("Replying — Local Chat"));
    fragment(&mut live, "お", false);
    wait(&mut app, "first character", &|app| {
        app.host.text("partial").as_deref() == Some("お")
    });
    assert!(app.dispatch(Input::Close, show).unwrap());
    let (x, y) = point(&app, "discard");
    let stale = [Input::Down(x, y), Input::Up(x, y)].map(|e| app.targets().capture(e));
    let edit = draft
        .replace(0..draft.units(), "Next draft")
        .unwrap()
        .unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    for message in stale {
        assert!(app.deliver(message, show).unwrap());
    }
    assert!(app.host.find("discard").is_none());
    fragment(&mut live, "**茶**", false);
    fragment(&mut live, "!", true);
    wait(&mut app, "last fragment", &|app| {
        app.host.text("partial").as_deref() == Some("お**茶**!")
    });
    assert!(!app.host.take_post_attention());
    assert_eq!(app.host.title(), Some("Replying — Local Chat"));
    for name in [
        "reply",
        "save-reply",
        "copy-reply",
        "export-chat",
        "format-reply",
    ] {
        assert!(app.host.find(name).is_none());
    }
    drop(live);
    wait(&mut app, "completed reply", &|app| {
        app.host.find("reply").is_some()
    });
    assert_eq!(app.host.title(), Some("Reply ready — Local Chat"));
    assert!(app.host.take_post_attention());
    let raw = "お**茶**!";
    assert_eq!(app.host.text("reply").as_deref(), Some(raw));
    let (x, y) = point(&app, "copy-reply");
    app.dispatch(Input::Down(x, y), show).unwrap();
    press(&mut app, "format-reply");
    app.dispatch(Input::Up(x, y), show).unwrap();
    assert!(copied.try_recv().is_err());
    assert_eq!(app.host.text("reply").as_deref(), Some("お茶!"));
    keep(&mut app, raw);
    press(&mut app, "format-reply");
    assert_eq!(app.host.text("reply").as_deref(), Some(raw));
    press(&mut app, "format-reply");
    press(&mut app, "switch-part");
    assert!(app.host.find("format-reply").is_none());
    press(&mut app, "switch-part");
    assert_eq!(app.host.text("reply").as_deref(), Some(raw));
    assert_eq!(app.host.field_text(face.field.node), "Next draft");
    let mut live = start(&mut app, false);
    fragment(&mut live, "Incomplete", false);
    wait(&mut app, "first fragment", &|app| {
        app.host.find("partial").is_some()
    });
    press(&mut app, "stop");
    wait(&mut app, "stop", &|app| {
        app.host.find("uncertain").is_some()
    });
    assert_eq!(app.host.title(), Some("Reply incomplete — Local Chat"));
    assert!(!app.host.take_post_attention());
    assert_eq!(app.host.text("partial").as_deref(), Some("Incomplete"));
    drop(live);
    for suffix in [false, true] {
        let mut live = start(&mut app, false);
        fragment(&mut live, "Incomplete", suffix);
        if suffix {
            fragment(&mut live, "Trailing", true);
        }
        drop(live);
        wait(&mut app, "invalid ending", &|app| {
            app.host.find("uncertain").is_some()
        });
        assert!(app.host.find("copy-reply").is_none());
        assert!(app.host.find("format-reply").is_none());
        assert_eq!(app.host.text("partial").as_deref(), Some("Incomplete"));
        assert_eq!(app.host.title(), Some("Reply incomplete — Local Chat"));
        preview(&mut app, "save-chat");
        assert_eq!(app.host.text("answer-0").as_deref(), Some(raw));
        assert!(app.host.find("answer-1").is_none());
        press(&mut app, "cancel-export");
    }
    press(&mut app, "review");
    assert!(app.host.find("include").is_none());
    press(&mut app, "stream");
    press(&mut app, "send");
    let (peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["stream"],
        false
    );
    reply(
        &mut app,
        peer,
        r#"{"message":{"role":"assistant","content":"Ordinary"},"done":true}"#,
    );
    assert_eq!(app.host.title(), Some("Reply ready — Local Chat"));
    keep(&mut app, "Ordinary");

    let at_end = |app: &Display<Session>| {
        let view = pane(app);
        let gap = view.content - (view.port.h as f32 + view.offset);
        assert!(
            view.offset > 0. && gap.abs() <= 1.,
            "unread gap {gap} in {view:?}"
        );
    };
    let mut live = start(&mut app, true);
    let edit = draft
        .replace(0..draft.units(), "Continue")
        .unwrap()
        .unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    let focus = app.host.focus();
    let append = |app: &mut Display<Session>, peer: &mut std::net::TcpStream, text: &str| {
        let mut next = app.host.text("partial").unwrap_or_default();
        next.push_str(text);
        fragment(peer, text, false);
        wait(app, "long answer", &|app| {
            app.host.text("partial").as_deref() == Some(&next)
        });
    };
    append(&mut app, &mut live, "The harvest\n");
    assert_eq!(pane(&app).offset, 0.);
    let lines = "A leaf\n".repeat(30);
    append(&mut app, &mut live, &lines);
    at_end(&app);
    app.dispatch(Input::Resize((800, 550), 120), |f, _| Ok(f))
        .unwrap();
    at_end(&app);
    let wheel = |app: &mut Display<Session>, delta| {
        let port = pane(app).port;
        app.dispatch(
            Input::Wheel((port.x + 8) * 5 / 4, (port.y + 8) * 5 / 4, delta),
            |f, _| Ok(f),
        )
        .unwrap();
    };
    let old = pane(&app).offset;
    wheel(&mut app, -96.);
    let held = pane(&app).offset;
    assert!(held < old);
    append(&mut app, &mut live, &lines);
    assert_eq!(pane(&app).offset, held);
    wheel(&mut app, 10_000.);
    append(&mut app, &mut live, &lines);
    at_end(&app);
    assert_eq!(app.host.focus(), focus);
    fragment(&mut live, "Last", true);
    drop(live);
    wait(&mut app, "long completion", &|app| {
        app.host.find("reply").is_some()
    });
    at_end(&app);
    assert_eq!(app.host.field_text(face.field.node), "Continue");
    let mut live = start(&mut app, false);
    append(&mut app, &mut live, &lines);
    assert_eq!(
        pane(&app).offset,
        0.,
        "a long first record opens at the start"
    );
    append(&mut app, &mut live, "More");
    assert_eq!(pane(&app).offset, 0.);
    app.host.set_focus(Some(pane(&app).node));
    let key = |app: &mut Display<Session>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), |f, _| Ok(f))
            .unwrap();
    };
    key(&mut app, "End");
    at_end(&app);
    let old = pane(&app).offset;
    key(&mut app, "PageUp");
    let held = pane(&app).offset;
    assert!(held < old);
    append(&mut app, &mut live, &lines);
    assert_eq!(pane(&app).offset, held);
    key(&mut app, "End");
    append(&mut app, &mut live, &lines);
    at_end(&app);
    wheel(&mut app, -1.);
    let held = pane(&app).offset;
    append(&mut app, &mut live, &lines);
    assert_eq!(
        pane(&app).offset,
        held,
        "one logical pixel exceeds a physical pixel at 125%"
    );
    app.dispatch(Input::Resize((800, 3200), 120), |f, _| Ok(f))
        .unwrap();
    assert_eq!(pane(&app).offset, 0.);
    app.dispatch(Input::Resize((800, 550), 120), |f, _| Ok(f))
        .unwrap();
    assert_eq!(pane(&app).offset, 0., "a clamp cannot repin the reader");
    press(&mut app, "stop");
    assert!(app.dispatch(Input::Close, show).unwrap());
    assert!(
        app.host.find("save-draft").is_none(),
        "untouched sent question"
    );
    assert!(app
        .dispatch(Input::Stroke("Tab", Held::default(), false), show)
        .unwrap());
    assert_eq!(app.host.focus(), app.host.find("discard"));
    assert!(!app
        .dispatch(Input::Stroke("Enter", Held::default(), false), show)
        .unwrap());
}

#[test]
fn seeded_declared_post_stream_delivers_records_before_close_and_aborts_at_stop() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mut endpoint = service(&origin);
    endpoint.read.manifest = serde_json::json!({
        "grants":[format!("net.fetch {origin}")],
        "ndjson_posts":{"ask":{"gate":"reading","when_body":"live","on_open":"opened","on_record":"append","idle_ms":1000}}
    }).to_string();
    let plan = contract::compile(
        &r#"type Chunk = { content: string }
source listModels() -> Chunk:
  url "http://127.0.0.1:11434/api/tags"
source ask(live: bool) -> Chunk:
  url "http://127.0.0.1:11434/api/chat"
  method "POST"
  body json
component App:
  mutation result as shape Chunk
  mutation response as shape Chunk
  state draft = ""
  state reading = false
  state partial = ""
  derive why = match failure(response) { case some(f) => f.message, case none => "" }
  action edit(value: string):
    draft = value
  action models:
    send result = listModels()
  action submit:
    reading = true
    partial = ""
    send response = ask(true)
  action opened:
    partial = "Open"
  action append(chunk: Chunk):
    partial = partial + chunk.content
  action stop:
    reading = false
  view:
    column:
      input value=draft input=edit aria-label="Message" maxlength=256 height=32
      button "Models" press=models
      button "Ask" press=submit testId="ask"
      button "Stop" press=stop testId="stop"
      text partial testId="partial"
      text why testId="why"
      text (pending(response) ? "Waiting" : failed(response) ? "Failed" : "Ready") testId="state"
"#
        .replace(ORIGIN, &origin),
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    let mut window = Display::with_calls(plan, endpoint, (440, 360), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    window.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    let press = |app: &mut Display<LocalForm>, name| {
        app.host.press(app.host.find(name).unwrap()).unwrap();
        app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    };
    let wait = |app: &mut Display<LocalForm>, label, expected| {
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while app.host.text(label).as_deref() != Some(expected) {
            rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now()))
                .unwrap_or_else(|_| {
                    panic!(
                        "expected {label} {expected}, saw {:?}",
                        app.host.text(label)
                    )
                });
            app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        }
    };
    let start = |app: &mut Display<LocalForm>| {
        press(app, "ask");
        let (mut peer, body) = request(&listener, "POST /api/chat HTTP/1.1");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"live":true})
        );
        peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson; charset=utf-8\r\nConnection: close\r\n\r\n").unwrap();
        wait(app, "partial", "Open");
        peer
    };
    let disconnected = |mut peer: std::net::TcpStream| match peer.read(&mut [0]) {
        Ok(0) => (),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => (),
        result => panic!("stream still connected: {result:?}"),
    };
    let mut peer = start(&mut window);
    let data = "{\"content\":\"茶\"}\r\n{\"content\":\"葉\"}\n";
    for byte in data.bytes() {
        peer.write_all(&[byte]).unwrap();
    }
    wait(&mut window, "partial", "Open茶葉");
    assert_eq!(window.host.text("state").as_deref(), Some("Waiting"));
    drop(peer);
    wait(&mut window, "state", "Ready");
    let peer = start(&mut window);
    press(&mut window, "stop");
    disconnected(peer);
    wait(&mut window, "state", "Failed");
    let mut peer = start(&mut window);
    peer.write_all(b"{\"content\":\"one\"}\n{}\n{\"content\":\"two\"}\n")
        .unwrap();
    wait(&mut window, "state", "Failed");
    assert_eq!(window.host.text("partial").as_deref(), Some("Openone"));
    disconnected(peer);
    let mut peer = start(&mut window);
    peer.write_all(b"{\"content\":\"one\"}\n{\r\"content\":\"two\"}\n")
        .unwrap();
    drop(peer);
    wait(&mut window, "state", "Failed");
    assert_eq!(window.host.text("partial").as_deref(), Some("Openone"));
    let mut peer = start(&mut window);
    peer.write_all(&vec![b'x'; 65537]).unwrap();
    wait(&mut window, "state", "Failed");
    disconnected(peer);
    let peer = start(&mut window);
    wait(&mut window, "state", "Failed");
    assert_eq!(
        window.host.text("why").as_deref(),
        Some("response stream timed out")
    );
    disconnected(peer);
    press(&mut window, "ask");
    let (peer, _) = request(&listener, "POST /api/chat HTTP/1.1");
    press(&mut window, "stop");
    disconnected(peer);
    wait(&mut window, "state", "Failed");
    let peer = start(&mut window);
    drop(window);
    disconnected(peer);
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
