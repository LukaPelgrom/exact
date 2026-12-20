use super::*;
use exact_windows::{Display, Held, Input};
use std::{sync::mpsc, time::Duration};

#[path = "../document/retry.rs"]
mod retry;

fn open(input: &str) -> Display<History> {
    launch(input).0
}

fn launch(input: &str) -> (Display<History>, mpsc::Receiver<()>) {
    let plan = plan().unwrap();
    let history = History::new(&plan, input.to_owned()).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut window = Display::with_calls(plan, history, (640, 480), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    window.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    settle(&mut window, &rx);
    (window, rx)
}

fn settle(window: &mut Display<History>, rx: &mpsc::Receiver<()>) {
    while window.host.unanswered() != 0 {
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        window.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    }
    assert!(
        window.host.find("failed").is_none(),
        "history failed to load"
    );
}

#[test]
fn seeded_attachments_stay_with_their_message_and_leave_text_intact() {
    let red = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGP4z8AARAAI/gH/xp559wAAAABJRU5ErkJggg==";
    let conversation = serde_json::json!({"messages":[
        {"role":"user","content":"Paint","images":[red,"bm90IGFuIGltYWdl",red]},
        {"role":"assistant","content":"Red","images":[]}
    ]});
    let (mut app, rx) = launch(&conversation.to_string());
    let key = |app: &mut Display<History>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), |f, _| Ok(f))
            .unwrap();
        settle(app, &rx);
    };
    let painted = |app: &Display<History>| {
        app.host
            .presented()
            .unwrap()
            .frame
            .pixels
            .contains(&0xffff0000)
    };
    assert_eq!(app.host.text("body").as_deref(), Some("Paint"));
    assert!(app.host.find("view-image").is_some());
    assert!(!painted(&app));
    key(&mut app, "ArrowRight");
    assert_eq!(app.host.text("dimensions").as_deref(), Some("2 × 1"));
    assert!(painted(&app));
    key(&mut app, "ArrowRight");
    assert!(app.host.find("image-error").is_some());
    assert!(!painted(&app));
    key(&mut app, "ArrowLeft");
    assert!(painted(&app));
    assert_eq!(
        app.host.text("image-index").as_deref(),
        Some("Image 1 of 3")
    );
    key(&mut app, "Escape");
    assert_eq!(app.host.text("body").as_deref(), Some("Paint"));
    assert!(!painted(&app));
    key(&mut app, "ArrowRight");
    assert!(painted(&app));
    key(&mut app, "ArrowDown");
    assert_eq!(app.host.text("body").as_deref(), Some("Red"));
    assert!(app.host.find("view-image").is_none());
    assert!(!painted(&app));
    key(&mut app, "Home");
    app.dispatch(
        Input::Stroke("ArrowRight", Held::default(), false),
        |f, _| Ok(f),
    )
    .unwrap();
    key(&mut app, "End");
    assert_eq!(app.host.text("body").as_deref(), Some("Red"));
    assert!(!painted(&app));
}

#[test]
fn seeded_retry_restores_the_open_conversation() {
    let input = r#"{"messages":[{"role":"user","content":"Tea"}]}"#;
    let app = retry::run(input.to_owned(), 1, |_| {});
    assert_eq!(app.host.text("body").as_deref(), Some("Tea"));
}

#[test]
fn seeded_contract_history_preserves_messages_and_keyboard_selection() {
    let entries = (0..1200)
        .map(|i| {
            let role = if i % 2 == 0 { "user" } else { "assistant" };
            serde_json::json!({"role": role, "content": format!("海 {i}\n🥭")})
        })
        .collect::<Vec<_>>();
    let mut app = open(&serde_json::json!({"messages": entries}).to_string());
    assert_eq!(app.host.title(), Some("Chat history"));
    assert_eq!(app.host.text("body").as_deref(), Some("海 0\n🥭"));
    assert!(app.host.presented().unwrap().controls.len() < 40);
    for (key, index) in [
        ("ArrowDown", 1),
        ("End", 1199),
        ("ArrowUp", 1198),
        ("Home", 0),
    ] {
        app.dispatch(Input::Stroke(key, Held::default(), false), |f, _| Ok(f))
            .unwrap();
        assert_eq!(app.host.text("body"), Some(format!("海 {index}\n🥭")));
        assert_eq!(
            app.host.text("author").as_deref(),
            Some(if index % 2 == 0 { "You" } else { "Assistant" })
        );
        visible(&app, index);
    }
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    app.dispatch(Input::Stroke("F5", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(app.host.text("body").as_deref(), Some("海 1\n🥭"));
    visible(&app, 0);
    app.dispatch(
        Input::Stroke("ArrowDown", Held::default(), false),
        |f, _| Ok(f),
    )
    .unwrap();
    assert_eq!(app.host.text("body").as_deref(), Some("海 3\n🥭"));
    visible(&app, 1);
    let (tx, rx) = mpsc::channel();
    app.host
        .on_copy(move |text| tx.send(text.to_owned()).unwrap());
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("c", ctrl, false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(rx.try_recv().unwrap(), "海 3\n🥭");
}

#[test]
fn seeded_history_bounds_the_conversation_and_keeps_text_intact() {
    let item = serde_json::json!({"role":"user","content":"Open"});
    let mut rows = vec![item; 4096];
    let document = |rows: &[serde_json::Value]| serde_json::json!({"messages": rows}).to_string();
    let mut app = open(&document(&rows));
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    visible(&app, 4095);
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "PEN").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert_eq!(app.host.text("matches").as_deref(), Some("4096 matches"));
    assert!(app.host.presented().unwrap().controls.len() < 40);
    visible(&app, 0);
    rows.push(rows[0].clone());
    assert!(open(&document(&rows)).host.find("error").is_some());
    for text in ["x".repeat(16385), "bad\0text".into()] {
        let oversized = serde_json::json!({"messages":[{"role":"user","content":text}]});
        assert!(open(&oversized.to_string()).host.find("error").is_some());
    }
}

fn visible(app: &Display<History>, index: usize) {
    let node = app
        .host
        .find(&format!("choose-{index}"))
        .unwrap_or_else(|| {
            panic!(
                "active message {index} missing at {:?}",
                app.host.text("position")
            )
        });
    assert!(
        app.host
            .presented()
            .unwrap()
            .controls
            .iter()
            .any(|c| c.node == node
                && c.rect.y >= c.clip.y
                && c.rect.y + c.rect.h <= c.clip.y + c.clip.h),
        "hidden message {index}"
    );
}

#[test]
fn seeded_refuse_incomplete_or_non_text_conversations() {
    let too_many = serde_json::json!({"messages":[
        {"role":"user","content":"Paint","images":vec!["AAAA";9]}
    ]});
    for input in [
        &too_many.to_string(),
        "invalid",
        "{}",
        r#"{"messages":[]}"#,
        r#"{"messages":[{"role":"user","content":"ok"},{"role":"agent","content":"unknown"}]}"#,
        r#"{"messages":[{"role":"user","content":"ok","images":["photo"]}]}"#,
        r#"{"messages":[{"role":"user","content":"ok","images":["https://example.org/a.png"]}]}"#,
        r#"{"messages":[{"role":"user","content":"ok","images":[null]}]}"#,
        r#"{"messages":[{"role":"assistant","content":[{"type":"image_url"}]}]}"#,
    ] {
        assert!(open(input).host.find("error").is_some(), "{input}");
    }
}

#[test]
fn seeded_search_uses_whole_messages_and_intersects_the_reply_filter() {
    let body = format!("{}\nMango 海 🥭", "x".repeat(120));
    let mut messages = vec![serde_json::json!({"role":"user","content":"Mango tea"}); 96];
    messages[4] = serde_json::json!({"role":"assistant","content":body});
    messages[95] = serde_json::json!({"role":"assistant","content":"Coffee"});
    let mut app = open(&serde_json::json!({"messages":messages}).to_string());
    let key = |app: &mut Display<History>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), |f, _| Ok(f))
            .unwrap();
    };
    key(&mut app, "End");
    let (face, shown) = app.input_face().expect("search the conversation");
    assert_eq!(face.label, "Search messages");
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let targets = app.targets();
    let mut search = |app: &mut Display<History>, text: &str| {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(targets.edit(edit), |f, _| Ok(f)).unwrap();
        assert_eq!(app.host.unanswered(), 0);
    };
    search(&mut app, "mAnGo");
    assert_eq!(app.host.text("position").as_deref(), Some("1 of 96"));
    assert_eq!(app.host.text("matches").as_deref(), Some("95 matches"));
    visible(&app, 0);
    search(&mut app, "");
    assert_eq!(app.host.text("position").as_deref(), Some("1 of 96"));
    visible(&app, 0);
    search(&mut app, "mAnGo");
    key(&mut app, "F5");
    assert_eq!(app.host.text("position").as_deref(), Some("5 of 96"));
    assert_eq!(app.host.text("matches").as_deref(), Some("1 match"));
    assert_eq!(app.host.text("body").as_ref(), Some(&body));
    search(&mut app, "tea");
    assert!(app.host.find("empty-search").is_some());
    assert!(app.host.find("copy").is_none());
    assert!(app.host.find("note").is_none());
    search(&mut app, "海 🥭");
    let (tx, rx) = mpsc::channel();
    app.host
        .on_copy(move |text| tx.send(text.to_owned()).unwrap());
    app.dispatch(
        Input::Stroke(
            "c",
            Held {
                control: true,
                ..Held::default()
            },
            false,
        ),
        |f, _| Ok(f),
    )
    .unwrap();
    assert_eq!(rx.try_recv().unwrap(), body);
    let (save, note) = mpsc::channel();
    app.host.on_text_export(move |name, text| {
        save.send((name.to_owned(), text.to_owned())).unwrap();
    });
    let chord = Held {
        control: true,
        shift: true,
        ..Default::default()
    };
    for repeat in [false, true] {
        app.dispatch(Input::Stroke("s", chord, repeat), |f, _| Ok(f))
            .unwrap();
    }
    assert_eq!(note.try_recv().unwrap(), ("Message 5.md".into(), body));
    assert!(note.try_recv().is_err());
    assert!(rx.try_recv().is_err());
    search(&mut app, "");
    key(&mut app, "End");
    assert_eq!(app.host.text("body").as_deref(), Some("Coffee"));
}

#[test]
fn seeded_open_a_search_hit_in_context_and_return_to_the_same_reply() {
    let mut messages = vec![serde_json::json!({"role":"user","content":"Tea"}); 1200];
    for i in [2, 1187] {
        messages[i] = serde_json::json!({"role":"assistant","content":"Tea"});
    }
    let mut app = open(&serde_json::json!({"messages": messages}).to_string());
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "tea").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    let key = |app: &mut Display<History>, name| {
        let held = Held {
            control: name == "Enter",
            ..Held::default()
        };
        app.dispatch(Input::Stroke(name, held, false), |f, _| Ok(f))
            .unwrap();
    };
    key(&mut app, "F5");
    key(&mut app, "End");
    assert_eq!(app.host.text("position").as_deref(), Some("1188 of 1200"));
    key(&mut app, "Enter");
    visible(&app, 1187);
    key(&mut app, "ArrowUp");
    assert_eq!(app.host.text("position").as_deref(), Some("1187 of 1200"));
    assert_eq!(app.host.text("author").as_deref(), Some("You"));
    key(&mut app, "Enter");
    assert_eq!(app.host.field_text(face.field.node), "tea");
    assert_eq!(app.host.text("position").as_deref(), Some("1188 of 1200"));
    assert_eq!(app.host.text("matches").as_deref(), Some("2 matches"));
    visible(&app, 1);
    key(&mut app, "Enter");
    let edit = draft.replace(0..3, "coffee").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("empty-search").is_some());
    assert!(app.host.find("context").is_none());
}

#[test]
fn seeded_keyboard_search_keeps_the_count_clear_of_the_field() {
    let mut app = open(
        r#"{"messages":[{"role":"user","content":"Tea"},{"role":"assistant","content":"Coffee"}]}"#,
    );
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    for (text, label) in [("ee", "1 match"), ("x", "0 matches"), ("e", "2 matches")] {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
        assert_eq!(app.host.text("matches").as_deref(), Some(label));
        assert_eq!(app.input_face().unwrap().0.area, face.area);
    }
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("f", ctrl, false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(app.host.focus(), Some(face.field.node));
    assert_eq!(app.host.field_text(face.field.node), "e");
}
