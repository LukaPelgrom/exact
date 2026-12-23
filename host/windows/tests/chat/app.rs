use super::*;
use exact_windows::{Display, Held, Input};
use std::{sync::mpsc, time::Duration};

#[path = "../document/retry.rs"]
mod retry;

#[test]
fn seeded_chat_launch_distinguishes_cancel_from_a_failed_picker() {
    let no_paths = std::iter::empty;
    type Choice = Option<std::path::PathBuf>;
    assert_eq!(file::one_path::<Choice>(no_paths(), || Ok(None)), Ok(None));
    assert_eq!(
        file::one_path::<Choice>(no_paths(), || Err("Unavailable".into())),
        Err("Unavailable".into())
    );
}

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

const RED: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGP4z8AARAAI/gH/xp559wAAAABJRU5ErkJggg==";

#[test]
fn seeded_expanded_picture_returns_to_an_offscreen_match_and_drops_old_actions() {
    let mut rows = vec![serde_json::json!({"role":"user","content":"Tea"}); 512];
    rows[511] = serde_json::json!({"role":"assistant","content":"Tea again","images":[RED]});
    let (mut app, rx) = launch(&serde_json::json!({"messages": rows}).to_string());
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let show = |f, _| Ok(f);
    let edit = draft.replace(0..0, "tea").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), show).unwrap();
    for key in ["End", "ArrowRight"] {
        app.dispatch(Input::Stroke(key, Held::default(), false), show)
            .unwrap();
        settle(&mut app, &rx);
    }
    let watch = app.targets().watch_buttons();
    app.dispatch(Input::Expose, show).unwrap();
    let invoke = |name| {
        let id = watch
            .current()
            .iter()
            .find(|b| b.name == name)
            .expect(name)
            .id;
        watch.invoke(id).unwrap()
    };
    let stale = invoke("Expand image");
    app.deliver(invoke("Expand image"), show).unwrap();
    app.deliver(stale, show).unwrap();
    assert!(app.host.find("timeline").is_none());
    assert_eq!(app.input_face().unwrap().0.area, face.area);
    app.deliver(invoke("Show message list"), show).unwrap();
    visible(&app, 511);
    app.deliver(invoke("Expand image"), show).unwrap();
    app.dispatch(Input::Stroke("ArrowUp", Held::default(), false), show)
        .unwrap();
    visible(&app, 510);
    assert!(app.host.find("photo").is_none());
    assert_eq!(app.host.text("passage").as_deref(), Some("Tea"));
}

#[test]
fn seeded_attachments_stay_with_their_message_and_leave_text_intact() {
    let conversation = serde_json::json!({"messages":[
        {"role":"user","content":"Paint","images":[RED,"bm90IGFuIGltYWdl",RED]},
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
    let area = |app: &Display<History>| {
        app.host
            .presented()
            .unwrap()
            .frame
            .pixels
            .iter()
            .filter(|&&pixel| pixel == 0xffff0000)
            .count()
    };
    let small = area(&app);
    let expand = |app: &mut Display<History>| {
        let ctrl = Held {
            control: true,
            ..Held::default()
        };
        app.dispatch(Input::Stroke("e", ctrl, false), |f, _| Ok(f))
            .unwrap();
    };
    expand(&mut app);
    assert!(app.host.find("timeline").is_none());
    assert!(area(&app) > small * 3 / 2);
    assert_eq!(app.host.focus(), app.host.find("selection"));
    key(&mut app, "ArrowRight");
    assert!(app.host.find("image-error").is_some());
    assert!(app.host.find("timeline").is_none());
    assert!(!painted(&app));
    key(&mut app, "ArrowLeft");
    assert!(area(&app) > small);
    key(&mut app, "Escape");
    assert_eq!(area(&app), small);
    visible(&app, 0);
    assert_eq!(
        app.host.text("image-index").as_deref(),
        Some("Image 1 of 3")
    );
    key(&mut app, "ArrowLeft");
    assert_eq!(app.host.focus(), app.host.find("detail"));
    key(&mut app, "ArrowRight");
    key(&mut app, "Escape");
    assert_eq!(app.host.focus(), app.host.find("detail"));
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
fn seeded_long_replies_scroll_independently_of_each_other_and_the_timeline() {
    let messages = (1..=80)
        .map(|n| serde_json::json!({"role":"assistant","content":format!("Message {n}\n{}", "Read another line.\n".repeat(30))}))
        .collect::<Vec<_>>();
    let mut app = open(&serde_json::json!({"messages":messages}).to_string());
    let scroll = |app: &Display<History>, name| {
        let node = app.host.find(name).unwrap();
        *app.host
            .presented()
            .unwrap()
            .scrollers
            .iter()
            .find(|s| s.node == node)
            .unwrap()
    };
    let key = |app: &mut Display<History>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), |f, _| Ok(f))
            .unwrap();
    };
    let start = scroll(&app, "detail");
    app.dispatch(Input::Wheel(460, 250, 96.), |f, _| Ok(f))
        .unwrap();
    assert_eq!(scroll(&app, "detail").offset, 96.);
    key(&mut app, "ArrowDown");
    assert_eq!(
        scroll(&app, "detail").offset,
        0.,
        "new message inherited the previous scroll"
    );
    key(&mut app, "PageDown");
    let moved = scroll(&app, "detail").offset;
    assert!(moved > start.port.h as f32 * 0.5 && moved < start.port.h as f32);
    assert_eq!(scroll(&app, "timeline").offset, 0.);
    key(&mut app, "PageUp");
    assert_eq!(scroll(&app, "detail").offset, 0.);
    key(&mut app, "PageDown");
    let latest = app.host.find("latest").unwrap();
    app.host.press(latest).unwrap();
    app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    visible(&app, 79);
    assert_eq!(app.host.text("position").as_deref(), Some("80 of 80"));
    assert_eq!(scroll(&app, "detail").offset, 0.);
    let bottom = scroll(&app, "timeline").offset;
    assert!(bottom > 0.);
    key(&mut app, "PageDown");
    assert_eq!(scroll(&app, "detail").offset, moved);
    assert_eq!(scroll(&app, "timeline").offset, bottom);
}

#[test]
fn seeded_retry_restores_the_open_conversation() {
    let input = r#"{"messages":[{"role":"user","content":"Tea"}]}"#;
    let app = retry::run(input.to_owned(), 1, |_| {});
    assert_eq!(app.host.text("body").as_deref(), Some("Tea"));
}

#[test]
fn seeded_held_commands_cannot_follow_a_change_of_message() {
    let mut app = open(
        r#"{"messages":[{"role":"user","content":"Question"},{"role":"assistant","content":"Answer"}]}"#,
    );
    let show = |frame, _| Ok(frame);
    let (copy, copied) = mpsc::channel();
    app.host
        .on_copy(move |body| copy.send(body.to_owned()).unwrap());
    let (save, saved) = mpsc::channel();
    app.host.on_text_export(move |name, body| {
        save.send((name.to_owned(), body.to_owned())).unwrap();
    });
    for (id, key, expected) in [
        ("copy", "ArrowDown", "Answer"),
        ("note", "Home", "Question"),
        ("star", "ArrowDown", "Answer"),
    ] {
        let node = app.host.find(id).unwrap();
        let rect = app
            .host
            .presented()
            .unwrap()
            .controls
            .iter()
            .find(|c| c.node == node)
            .unwrap()
            .rect;
        let (x, y) = (rect.x + 8, rect.y + 8);
        app.dispatch(Input::Down(x, y), show).unwrap();
        app.dispatch(Input::Stroke(key, Held::default(), false), show)
            .unwrap();
        assert_eq!(app.host.text("body").as_deref(), Some(expected));
        app.dispatch(Input::Up(x, y), show).unwrap();
        assert!(copied.try_recv().is_err());
        assert!(saved.try_recv().is_err());
        app.dispatch(Input::Down(x, y), show).unwrap();
        app.dispatch(Input::Up(x, y), show).unwrap();
        if id == "copy" {
            assert_eq!(copied.try_recv().unwrap(), expected);
        } else if id == "star" {
            app.host.press(app.host.find("stars").unwrap()).unwrap();
            app.dispatch(Input::Tick, show).unwrap();
            assert_eq!(app.host.text("matches").as_deref(), Some("1 message"));
            assert_eq!(app.host.text("body").as_deref(), Some(expected));
        } else {
            assert_eq!(
                saved.try_recv().unwrap(),
                ("Message 1.md".into(), expected.into())
            );
        }
    }
}

#[test]
fn seeded_chat_buttons_follow_the_preview_and_expire_on_filter() {
    let messages = serde_json::json!({"messages":[
        {"role":"user","content":"First"},
        {"role":"assistant","content":"The\n  茶","images":["cmVk"]},
        {"role":"user","content":"Last"},
        {"role":"assistant","content":"","images":["cmVk"]},
        {"role":"user","content":"  "}
    ]});
    let mut app = open(&messages.to_string());
    let show = |frame, _| Ok(frame);
    let watch = app.targets().watch_buttons();
    app.dispatch(Input::Expose, show).unwrap();
    let row = |name: &str| {
        watch
            .current()
            .iter()
            .find(|button| button.name == name)
            .map(|button| button.id)
            .expect(name)
    };
    row("Assistant, message 4, Image");
    row("You, message 5, Empty message");
    let last = row("You, message 3, Last");
    let photo = row("Assistant, message 2, Image · The 茶");
    app.deliver(watch.invoke(photo).unwrap(), show).unwrap();
    assert_eq!(app.host.text("body").as_deref(), Some("The\n  茶"));
    row("Assistant, message 2, Image · The 茶, selected");

    let queued = watch.invoke(last).unwrap();
    let (face, shown) = app.input_face().unwrap();
    let mut field = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = field.replace(0..0, "First").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), show).unwrap();
    app.deliver(queued, show).unwrap();
    assert!(watch.invoke(last).is_none());
    assert!(watch.focus(photo).is_none());
    row("You, message 1, First, selected");
    assert_eq!(app.host.text("body").as_deref(), Some("First"));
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
    assert_eq!(app.host.text("matches").as_deref(), Some("4096 messages"));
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
fn seeded_read_at_a_match_follows_the_original_lines_and_keeps_the_source() {
    let source = format!(
        "{}By the BENCH 🥭\r\n{}Bench at dusk\r{}",
        "İ\n".repeat(90),
        "水\r".repeat(80),
        "Sea\n".repeat(40)
    );
    let input = serde_json::json!({"messages":[{"role":"assistant","content":source}]});
    let mut app = open(&input.to_string());
    let (copy, copied) = mpsc::channel();
    app.host
        .on_copy(move |body| copy.send(body.to_owned()).unwrap());
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let show = |f, _| Ok(f);
    let edit = draft.replace(0..0, "bench").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), show).unwrap();
    let press = |app: &mut Display<History>, id| {
        app.host
            .press(app.host.find(id).unwrap_or_else(|| panic!("missing {id}")))
            .unwrap();
        app.dispatch(Input::Tick, show).unwrap();
    };
    let reveal = |app: &mut Display<History>| {
        let deadline = app.host.deadline().expect("schedule the new line");
        app.host.wake(deadline).unwrap();
        app.dispatch(Input::Tick, show).unwrap();
        assert!(app.host.deadline().is_none());
    };
    let position = |app: &Display<History>| {
        let pane = app.host.find("detail").unwrap();
        app.host
            .presented()
            .unwrap()
            .scrollers
            .iter()
            .find(|s| s.node == pane)
            .unwrap()
            .offset
    };
    assert_eq!(position(&app), 0.);
    press(&mut app, "read-here");
    reveal(&mut app);
    assert_eq!(app.host.focus(), app.host.find("detail"));
    assert_eq!(
        app.host.text("matched-line").as_deref(),
        Some("By the BENCH 🥭")
    );
    assert_eq!(app.host.text("match-place").as_deref(), Some("Line 91"));
    let first = position(&app);
    assert!(first > 0.);
    app.dispatch(Input::Stroke("F3", Held::default(), false), show)
        .unwrap();
    reveal(&mut app);
    assert_eq!(
        app.host.text("matched-line").as_deref(),
        Some("Bench at dusk")
    );
    assert_eq!(app.host.text("match-place").as_deref(), Some("Line 172"));
    assert!(position(&app) > first);
    press(&mut app, "next-hit");
    reveal(&mut app);
    assert_eq!(position(&app), first);
    press(&mut app, "copy");
    assert_eq!(copied.try_recv().unwrap(), source);
    press(&mut app, "read-here");
    assert_eq!(position(&app), 0.);
    assert_eq!(app.host.text("body").as_ref(), Some(&source));
    assert!(app.host.find("matched-line").is_none());

    press(&mut app, "read-here");
    let edit = draft.replace(0..draft.units(), "sea").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), show).unwrap();
    assert!(app.host.deadline().is_none());
    assert_eq!(app.host.text("body"), Some(source));
    assert_eq!(position(&app), 0.);
}

#[test]
fn seeded_passages_reveal_late_hits_and_stay_with_the_selected_message() {
    let body = format!(
        "{}\nMango by the sea 🥭\n{}\nSecond MANGO at dusk",
        "x".repeat(9000),
        "z".repeat(5000)
    );
    let messages = serde_json::json!({"messages":[
        {"role":"user","content":body},
        {"role":"assistant","content":"Leave space for the brightest mango"},
        {"role":"user","content":"x".repeat(16384)}
    ]});
    let mut app = open(&messages.to_string());
    let (face, revision) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, revision, "").unwrap();
    let targets = app.targets();
    let mut search = |app: &mut Display<History>, text| {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(targets.edit(edit), |f, _| Ok(f)).unwrap();
    };
    let next = |app: &mut Display<History>| {
        app.host.press(app.host.find("next-hit").unwrap()).unwrap();
        app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    };
    search(&mut app, "mAngo");
    assert_eq!(
        app.host.text("passage").as_deref(),
        Some("Mango by the sea 🥭")
    );
    next(&mut app);
    assert_eq!(
        app.host.text("passage").as_deref(),
        Some("Second MANGO at dusk")
    );
    assert_eq!(app.host.text("hit-count").as_deref(), Some("2 of 2"));
    assert_eq!(app.host.text("body"), Some(body));
    next(&mut app);
    assert_eq!(app.host.text("hit-count").as_deref(), Some("1 of 2"));
    next(&mut app);
    app.dispatch(
        Input::Stroke("ArrowDown", Held::default(), false),
        |f, _| Ok(f),
    )
    .unwrap();
    assert_eq!(
        app.host.text("passage").as_deref(),
        Some("… brightest mango")
    );
    assert!(app.host.find("next-hit").is_none());
    search(&mut app, "x");
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    next(&mut app);
    assert_eq!(app.host.text("hit-count").as_deref(), Some("2 of 16384"));
    search(&mut app, "");
    assert!(app.host.find("passage").is_none());
}

#[test]
fn seeded_find_uses_only_the_focused_search_draft() {
    let mut app = open(
        r#"{"messages":[{"role":"user","content":"Tea now"},{"role":"assistant","content":"Tea later"}]}"#,
    );
    let (face, shown) = app.input_face().unwrap();
    let field = face.field;
    let targets = app.targets();
    let show = |f, _| Ok(f);
    app.deliver(targets.field_focus(field, true), show).unwrap();
    let mut draft = exact_windows_editor::Document::new(field, shown, "").unwrap();
    let edit = draft.replace(0..0, "tea").unwrap().unwrap();
    let revision = edit.revision;
    let early = targets.find_again(field, shown, revision, false);
    app.deliver(targets.edit(edit), show).unwrap();
    app.deliver(early, show).unwrap();
    assert_eq!(app.host.text("passage").as_deref(), Some("Tea later"));
    assert_eq!(app.host.focus(), Some(field.node));
    let stale = targets.find_again(field, shown, revision, false);
    for value in ["Te", "tea"] {
        let edit = draft.replace(0..draft.units(), value).unwrap().unwrap();
        app.deliver(targets.edit(edit), show).unwrap();
    }
    let rev = revision + 2;
    let mut replaced = field;
    replaced.generation += 1;
    for event in [
        stale,
        targets.find_again(field, shown, rev + 1, false),
        targets.find_again(field, 0, rev, false),
        targets.find_again(field, u64::MAX, rev, false),
        targets.find_again(replaced, shown, rev, false),
        exact_windows::Targets::default().find_again(field, shown, rev, false),
    ] {
        app.deliver(event, show).unwrap();
        assert_eq!(app.host.text("passage").as_deref(), Some("Tea now"));
    }
    let back = targets.find_again(field, shown, rev, true);
    app.deliver(targets.field_focus(field, false), show)
        .unwrap();
    app.deliver(back, show).unwrap();
    assert_eq!(app.host.text("passage").as_deref(), Some("Tea now"));
    app.deliver(targets.field_focus(field, true), show).unwrap();
    app.deliver(targets.find_again(field, shown, rev, true), show)
        .unwrap();
    assert_eq!(app.host.text("passage").as_deref(), Some("Tea later"));
    assert_eq!(app.host.field_text(field.node), "tea");
    assert_eq!(app.host.focus(), Some(field.node));
}

#[test]
fn seeded_find_crosses_messages_and_wraps_in_both_directions() {
    let mut messages = vec![serde_json::json!({"role":"user","content":"Tea"}); 84];
    messages[0] = serde_json::json!({"role":"assistant","content":"Tea at noon\nTEA at six"});
    messages[83] =
        serde_json::json!({"role":"assistant","content":"Tea at dusk\nTea by moonlight"});
    let mut app = open(&serde_json::json!({"messages":messages}).to_string());
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "tea").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    let stroke = |app: &mut Display<History>, key, held| {
        app.dispatch(Input::Stroke(key, held, false), |f, _| Ok(f))
            .unwrap();
    };
    let plain = Held::default();
    let back = Held {
        shift: true,
        ..plain
    };
    let check = |app: &Display<History>, text: &str, row| {
        assert_eq!(app.host.text("passage").as_deref(), Some(text));
        visible(app, row);
    };
    stroke(&mut app, "F3", back);
    check(&app, "Tea by moonlight", 83);
    stroke(&mut app, "F3", plain);
    check(&app, "Tea at noon", 0);
    stroke(&mut app, "F3", plain);
    check(&app, "TEA at six", 0);
    stroke(&mut app, "F3", plain);
    check(&app, "Tea", 1);
    stroke(&mut app, "F5", plain);
    stroke(&mut app, "F3", back);
    check(&app, "Tea by moonlight", 1);
    assert_eq!(app.host.text("position").as_deref(), Some("84 of 84"));
    let ctrl = Held {
        control: true,
        ..plain
    };
    stroke(&mut app, "Enter", ctrl);
    stroke(&mut app, "F3", plain);
    assert!(app.host.find("passage").is_none());
    stroke(&mut app, "Enter", ctrl);
    check(&app, "Tea by moonlight", 1);
    for held in [
        ctrl,
        Held { alt: true, ..plain },
        Held {
            meta: true,
            ..plain
        },
    ] {
        stroke(&mut app, "F3", held);
        check(&app, "Tea by moonlight", 1);
    }
    stroke(&mut app, "F3", back);
    check(&app, "Tea at dusk", 1);
    stroke(&mut app, "F3", back);
    check(&app, "TEA at six", 0);
}

#[test]
fn seeded_image_filter_intersects_search_and_replies_without_decoding() {
    let mut rows = vec![serde_json::json!({"role":"assistant","content":"Tea"}); 96];
    for (i, role, content) in [
        (2, "user", ""),
        (41, "assistant", "Coffee"),
        (89, "assistant", "Tea"),
    ] {
        rows[i] = serde_json::json!({"role":role,"content":content,"images":["bm90IGFuIGltYWdl"]});
    }
    let mut app = open(&serde_json::json!({"messages":rows}).to_string());
    let press = |app: &mut Display<History>, name| {
        app.host.press(app.host.find(name).unwrap()).unwrap();
        app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        assert_eq!(app.host.unanswered(), 0);
    };
    press(&mut app, "latest");
    press(&mut app, "images");
    assert_eq!(app.host.text("matches").as_deref(), Some("3 messages"));
    assert_eq!(app.host.text("position").as_deref(), Some("3 of 96"));
    assert!(app.host.find("view-image").is_some());
    assert!(app.host.find("read").is_none());
    visible(&app, 0);
    press(&mut app, "toggle");
    assert_eq!(app.host.text("position").as_deref(), Some("42 of 96"));
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let mut find = |app: &mut Display<History>, query: &str| {
        let edit = draft.replace(0..draft.units(), query).unwrap().unwrap();
        app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    };
    find(&mut app, "tea");
    assert_eq!(app.host.text("matches").as_deref(), Some("1 message"));
    assert_eq!(app.host.text("position").as_deref(), Some("90 of 96"));
    press(&mut app, "context");
    assert_eq!(app.input_face().unwrap().0.area, face.area);
    visible(&app, 89);
    press(&mut app, "context");
    visible(&app, 0);
    find(&mut app, "water");
    assert!(app.host.find("empty-search").is_some());
    assert!(app.host.find("copy").is_none());
    press(&mut app, "images");
    find(&mut app, "");
    assert_eq!(app.host.text("position").as_deref(), Some("1 of 96"));
    press(&mut app, "toggle");
    assert!(app.host.find("read").is_some());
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
    assert!(app.host.find("latest").is_none());
    assert_eq!(app.host.text("position").as_deref(), Some("1 of 96"));
    assert_eq!(app.host.text("matches").as_deref(), Some("95 messages"));
    visible(&app, 0);
    search(&mut app, "");
    assert!(app.host.find("latest").is_some());
    assert_eq!(app.host.text("position").as_deref(), Some("1 of 96"));
    visible(&app, 0);
    search(&mut app, "mAnGo");
    key(&mut app, "F5");
    assert_eq!(app.host.text("position").as_deref(), Some("5 of 96"));
    assert_eq!(app.host.text("matches").as_deref(), Some("1 message"));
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
        messages[i] = serde_json::json!({"role":"assistant","content":"Tea\nTry green tea"});
    }
    let mut app = open(&serde_json::json!({"messages": messages}).to_string());
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "tea").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    let key = |app: &mut Display<History>, name| {
        let held = Held {
            control: matches!(name, "Enter" | "r"),
            ..Held::default()
        };
        app.dispatch(Input::Stroke(name, held, false), |f, _| Ok(f))
            .unwrap();
    };
    key(&mut app, "F5");
    key(&mut app, "End");
    assert_eq!(app.host.text("position").as_deref(), Some("1188 of 1200"));
    app.host.press(app.host.find("next-hit").unwrap()).unwrap();
    app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    assert_eq!(app.host.text("passage").as_deref(), Some("Try green tea"));
    key(&mut app, "Enter");
    assert!(app.host.find("passage").is_none());
    visible(&app, 1187);
    key(&mut app, "r");
    assert!(app.host.find("thread").is_some());
    assert_eq!(app.host.focus(), app.host.find("thread"));
    assert!(app.host.find("details-1188").is_some());
    assert!(app.host.find("details-1189").is_some());
    key(&mut app, "Escape");
    assert_eq!(app.host.text("position").as_deref(), Some("1188 of 1200"));
    key(&mut app, "ArrowUp");
    assert_eq!(app.host.text("position").as_deref(), Some("1187 of 1200"));
    assert_eq!(app.host.text("author").as_deref(), Some("You"));
    key(&mut app, "r");
    assert!(app.host.find("details-1187").is_some());
    key(&mut app, "Enter");
    assert!(app.host.find("thread").is_none());
    assert_eq!(app.host.field_text(face.field.node), "tea");
    assert_eq!(app.host.text("position").as_deref(), Some("1188 of 1200"));
    assert_eq!(app.host.text("matches").as_deref(), Some("2 messages"));
    assert_eq!(app.host.text("passage").as_deref(), Some("Try green tea"));
    visible(&app, 1);
    key(&mut app, "Enter");
    key(&mut app, "r");
    let edit = draft.replace(0..3, "coffee").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("thread").is_none());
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
    for (text, label) in [
        ("ee", "1 message"),
        ("x", "0 messages"),
        ("e", "2 messages"),
    ] {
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

#[test]
fn seeded_thread_pages_through_long_messages_and_opens_details_by_number() {
    let mut messages = vec![serde_json::json!({"role":"user","content":"One"}); 4096];
    let long = "海 🥭\n".repeat(100);
    messages[4094] = serde_json::json!({"role":"assistant","content":long});
    messages[4095] = serde_json::json!({"role":"user","content":"Last","images":["AAAA"]});
    let mut app = open(&serde_json::json!({"messages":messages}).to_string());
    let key = |app: &mut Display<History>, name| {
        let held = Held {
            control: matches!(name, "r" | "f"),
            ..Held::default()
        };
        app.dispatch(Input::Stroke(name, held, false), |f, _| Ok(f))
            .unwrap();
    };
    let page = |app: &Display<History>| {
        let node = app.host.find("thread").expect("thread not open");
        *app.host
            .presented()
            .unwrap()
            .scrollers
            .iter()
            .find(|s| s.node == node)
            .unwrap()
    };
    key(&mut app, "End");
    key(&mut app, "ArrowUp");
    key(&mut app, "r");
    let start = page(&app);
    assert_eq!(app.host.focus(), app.host.find("thread"));
    assert_eq!(app.host.text("text-4095"), Some(long.clone()));
    assert!(app.host.presented().unwrap().controls.len() < 40);
    let top = message_header(&app, 4095).unwrap();
    assert!((start.port.y..start.port.y + 32).contains(&top));
    key(&mut app, "PageDown");
    let step = page(&app).offset - start.offset;
    assert!(step > start.port.h as f32 * 0.5 && step < start.port.h as f32);
    key(&mut app, "PageUp");
    assert_eq!(message_header(&app, 4095), Some(top));
    key(&mut app, "End");
    let end = page(&app);
    assert!((end.content - end.port.h as f32 - end.offset).abs() < 1.);
    assert_eq!(app.host.text("text-4096").as_deref(), Some("Last"));
    assert!(app.host.find("image-error").is_none());
    assert_eq!(app.host.unanswered(), 0);
    key(&mut app, "Escape");
    assert_eq!(app.host.text("body"), Some(long));
    visible(&app, 4094);
    key(&mut app, "r");
    key(&mut app, "End");
    app.dispatch(Input::Resize((960, 720), 96), |f, _| Ok(f))
        .unwrap();
    let button = app.host.find("details-4096").unwrap();
    app.host.press(button).unwrap();
    app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    visible(&app, 4095);
    assert_eq!(app.host.text("body").as_deref(), Some("Last"));
    assert!(app.host.find("view-image").is_some());
    assert_eq!(app.host.focus(), app.host.find("detail"));
    key(&mut app, "r");
    let last = page(&app);
    let button = app.host.find("details-4096").expect("last reply offscreen");
    assert!(app
        .host
        .presented()
        .unwrap()
        .controls
        .iter()
        .any(|c| c.node == button
            && c.rect.y >= last.port.y
            && c.rect.y + c.rect.h <= last.port.y + last.port.h));
    key(&mut app, "f");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "Last").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert_eq!(app.host.text("matches").as_deref(), Some("1 message"));
    key(&mut app, "r");
    assert!(app.host.find("thread").is_none());
    assert!(app.host.find("read").is_none());
    visible(&app, 0);
}

#[test]
fn seeded_paging_back_over_measured_rows_restores_the_reading_line() {
    let mut messages = vec![serde_json::json!({"role":"user","content":"Survey"}); 4096];
    messages[4095] = serde_json::json!({"role":"assistant","content":"Observation\n".repeat(50)});
    let mut app = open(&serde_json::json!({"messages":messages}).to_string());
    let key = |app: &mut Display<History>, name| {
        app.dispatch(Input::Stroke(name, Held::default(), false), |f, _| Ok(f))
            .unwrap();
    };
    key(&mut app, "End");
    app.host.press(app.host.find("read").unwrap()).unwrap();
    app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    let before = message_header(&app, 4096).unwrap();
    for _ in 0..2 {
        key(&mut app, "PageDown");
        assert_eq!(message_header(&app, 4096), None);
        key(&mut app, "PageUp");
        assert_eq!(message_header(&app, 4096), Some(before));
    }
}

fn message_header(app: &Display<History>, number: usize) -> Option<i32> {
    let node = app.host.find(&format!("details-{number}"))?;
    app.host
        .presented()?
        .controls
        .iter()
        .find(|c| {
            c.node == node && c.rect.y + c.rect.h > c.clip.y && c.rect.y < c.clip.y + c.clip.h
        })
        .map(|c| c.rect.y)
}

#[test]
fn seeded_saved_reply_formats_offline_but_copies_and_saves_source() {
    let source = "お**茶**! [Map](https://example.org)";
    let data = serde_json::json!({"messages":[
        {"role":"user","content":"What is tea?"},
        {"role":"assistant","content":source},
        {"role":"assistant","content":"x".repeat(4097)}
    ]});
    let mut app = open(&data.to_string());
    let show = |frame, _| Ok(frame);
    let (copy, copied) = mpsc::channel();
    app.host
        .on_copy(move |body| copy.send(body.to_owned()).unwrap());
    let (save, saved) = mpsc::channel();
    app.host.on_text_export(move |name, body| {
        save.send((name.to_owned(), body.to_owned())).unwrap();
    });
    let watch = app.targets().watch_buttons();
    app.dispatch(Input::Expose, show).unwrap();
    let button = |name: &str| {
        watch
            .current()
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.id)
            .expect(name)
    };
    let press = |app: &mut Display<History>, name| {
        app.deliver(watch.invoke(button(name)).unwrap(), show)
            .unwrap();
    };
    let key = |app: &mut Display<History>, key| {
        app.dispatch(Input::Stroke(key, Held::default(), false), show)
            .unwrap();
    };
    assert!(app.host.find("format-reply").is_none());
    key(&mut app, "ArrowDown");
    assert_eq!(app.host.text("body").as_deref(), Some(source));
    let stale = watch.invoke(button("Save note")).unwrap();
    press(&mut app, "Format reply as Markdown");
    app.deliver(stale, show).unwrap();
    assert!(saved.try_recv().is_err());
    assert_eq!(app.host.text("body").as_deref(), Some("お茶! Map"));
    assert_eq!(app.host.focus(), app.host.find("detail"));
    press(&mut app, "Copy source");
    assert_eq!(copied.try_recv().unwrap(), source);
    press(&mut app, "Save note");
    assert_eq!(
        saved.try_recv().unwrap(),
        ("Message 2.md".to_owned(), source.to_owned())
    );
    press(&mut app, "Show reply source");
    assert_eq!(app.host.text("body").as_deref(), Some(source));
    press(&mut app, "Format reply as Markdown");
    key(&mut app, "ArrowDown");
    assert!(app.host.find("format-reply").is_none());
    key(&mut app, "ArrowUp");
    assert_eq!(app.host.text("body").as_deref(), Some(source));
    press(&mut app, "Format reply as Markdown");
    let (face, shown) = app.input_face().unwrap();
    let mut field = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = field.replace(0..0, "example").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), show).unwrap();
    assert!(app.host.find("format-reply").is_none());
    assert_eq!(app.host.text("body").as_deref(), Some(source));
}

#[test]
fn seeded_wide_thread_keeps_lines_short_and_search_in_place() {
    let mut app = open(
        r#"{"messages":[{"role":"user","content":"What should I bring?"},{"role":"assistant","content":"A sketchbook."}]}"#,
    );
    let show = |f, _| Ok(f);
    let original = app.input_face().unwrap().0.area;
    app.dispatch(Input::Resize((1920, 900), 96), show).unwrap();
    let wide = app.input_face().unwrap().0.area;
    assert_eq!(wide.x, 400);
    app.host.press(app.host.find("read").unwrap()).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    let thread = app.host.find("thread").unwrap();
    let frame = app.host.presented().unwrap();
    let port = frame
        .scrollers
        .iter()
        .find(|s| s.node == thread)
        .unwrap()
        .port;
    assert_eq!(port.w, 768);
    assert_eq!(port.x * 2 + port.w, 1920);
    assert_eq!(app.input_face().unwrap().0.area, wide);
    let second = app.host.find("details-2").unwrap();
    app.host.press(second).unwrap();
    app.dispatch(Input::Tick, show).unwrap();
    assert_eq!(app.input_face().unwrap().0.area, wide);
    assert_eq!(app.host.text("body").as_deref(), Some("A sketchbook."));
    app.dispatch(Input::Resize((640, 480), 96), show).unwrap();
    assert_eq!(app.input_face().unwrap().0.area, original);
    visible(&app, 1);
}

#[test]
fn seeded_stars_follow_original_messages_across_search_and_context() {
    let mut rows = vec![serde_json::json!({"role":"user","content":"Tea"}); 512];
    rows[511] = serde_json::json!({"role":"assistant","content":"Tea and tea","images":[RED]});
    let mut app = open(&serde_json::json!({"messages":rows}).to_string());
    let show = |f, _| Ok(f);
    let (face, frame) = app.input_face().unwrap();
    let key = |app: &mut Display<History>, key| {
        let held = Held {
            control: key == "d",
            ..Held::default()
        };
        app.dispatch(Input::Stroke(key, held, false), show).unwrap();
    };
    key(&mut app, "End");
    key(&mut app, "d");
    key(&mut app, "Home");
    press(&mut app, "star");
    press(&mut app, "stars");
    assert_eq!(app.host.text("matches").as_deref(), Some("2 messages"));
    assert_eq!(app.host.text("position").as_deref(), Some("1 of 512"));
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let edit = draft.replace(0..0, "tea").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), show).unwrap();
    press(&mut app, "images");
    assert_eq!(app.host.text("matches").as_deref(), Some("1 message"));
    assert_eq!(app.host.text("position").as_deref(), Some("512 of 512"));
    press(&mut app, "images");
    key(&mut app, "End");
    press(&mut app, "next-hit");
    press(&mut app, "context");
    key(&mut app, "ArrowUp");
    key(&mut app, "d");
    press(&mut app, "context");
    assert_eq!(app.host.text("matches").as_deref(), Some("3 messages"));
    assert_eq!(app.host.text("hit-count").as_deref(), Some("2 of 2"));
    visible(&app, 2);
    press(&mut app, "star");
    assert_eq!(app.host.text("position").as_deref(), Some("511 of 512"));
    visible(&app, 1);
    press(&mut app, "toggle");
    assert!(app.host.find("empty-search").is_some());
    press(&mut app, "stars");
    assert_eq!(app.host.text("position").as_deref(), Some("512 of 512"));
    press(&mut app, "star");
    press(&mut app, "stars");
    press(&mut app, "context");
    press(&mut app, "star");
    press(&mut app, "context");
    assert!(app.host.find("empty-search").is_some());
    assert_eq!(app.host.focus(), Some(app.host.find("stars").unwrap()));
    assert_eq!(app.input_face().unwrap().0.area, face.area);
}

fn press(app: &mut Display<History>, name: &str) {
    app.host.press(app.host.find(name).expect(name)).unwrap();
    app.dispatch(Input::Tick, |frame, _| Ok(frame)).unwrap();
    assert_eq!(app.host.unanswered(), 0);
}

#[test]
fn seeded_starred_note_uses_only_the_displayed_results_in_conversation_order() {
    let input = serde_json::json!({"messages":[
        {"role":"user","content":"Where?"},
        {"role":"assistant","content":"Not marked"},
        {"role":"assistant","content":"**茶**\r\nby the river","images":[RED]}
    ]});
    let mut app = open(&input.to_string());
    let (save, saved) = mpsc::channel();
    app.host.on_text_export(move |name, body| {
        save.send((name.to_owned(), body.to_owned())).unwrap();
    });
    let watch = app.targets().watch_buttons();
    for id in ["choose-2", "star", "choose-0", "star"] {
        press(&mut app, id);
    }
    assert!(app.host.find("save-stars").is_none());
    press(&mut app, "stars");
    assert_eq!(
        app.host.text("text-only").as_deref(),
        Some("Images omitted")
    );
    let reply = "## Assistant (#3, 1 image omitted)\n\n**茶**\r\nby the river\n";
    press(&mut app, "save-stars");
    assert_eq!(
        saved.try_recv().unwrap(),
        (
            "Starred.md".into(),
            format!("## You (#1)\n\nWhere?\n\n{reply}")
        )
    );
    let button = watch
        .current()
        .iter()
        .find(|b| b.name == "Save text of 2 starred messages as a note")
        .unwrap()
        .id;
    let stale = watch.invoke(button).unwrap();
    press(&mut app, "images");
    app.deliver(stale, |f, _| Ok(f)).unwrap();
    assert!(saved.try_recv().is_err());
    press(&mut app, "save-stars");
    assert_eq!(
        saved.try_recv().unwrap(),
        ("Starred.md".into(), reply.into())
    );
    press(&mut app, "context");
    assert!(app.host.find("save-stars").is_none());
}

#[test]
fn seeded_starred_note_counts_utf8_and_headers_without_truncating() {
    let body = "茶".repeat(16_384);
    let room = 65_536 - body.len() - "## You (#1)\n\n\n\n## You (#2)\n\n\n".len();
    for (ending, extra) in [("bird", 0), ("bird", 1), ("🐦", 0), ("🐦", 1)] {
        let last = "a".repeat(room + extra - ending.len()) + ending;
        let input = serde_json::json!({"messages":[
            {"role":"user","content":body}, {"role":"user","content":last}
        ]});
        let mut app = open(&input.to_string());
        for id in ["star", "choose-1", "star", "stars"] {
            press(&mut app, id);
        }
        if extra == 0 {
            let (tx, rx) = mpsc::channel();
            app.host
                .on_text_export(move |_, text| tx.send(text.to_owned()).unwrap());
            press(&mut app, "save-stars");
            let text = rx.try_recv().unwrap();
            assert_eq!(text.len(), 65_536);
            assert!(text.ends_with(&format!("{ending}\n")));
        } else {
            assert!(app.host.find("save-stars").is_none());
            assert!(app.host.text("stars-limit").unwrap().contains("64 KiB"));
        }
    }
}
