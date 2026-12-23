use super::*;
use exact_windows::{Display, Held, Input};
use std::{fs, time::Duration};

#[cfg(not(windows))]
pub(super) fn folder_files(
    path: &Path,
) -> io::Result<(Vec<String>, impl Fn(&str) -> io::Result<fs::File>)> {
    let mut names = fs::read_dir(path)?
        .map(|entry| {
            entry?
                .file_name()
                .into_string()
                .map_err(|_| io::Error::other("invalid name"))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let path = path.to_owned();
    names.sort();
    Ok((names, move |name: &str| {
        let file = path.join(name);
        if !fs::symlink_metadata(&file)?.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        fs::File::open(file)
    }))
}

fn scope(paths: Vec<PathBuf>, folder: bool) -> (Display<Selection>, Picked) {
    from_source(if folder {
        Source::Folder(paths[0].clone())
    } else {
        Source::Files(paths)
    })
}

fn from_source(source: Source) -> (Display<Selection>, Picked) {
    let (mut view, picked, rx) = begin(source);
    while view.host.unanswered() > 0 {
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        view.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    }
    (view, picked.try_recv().unwrap())
}

fn begin(
    source: Source,
) -> (
    Display<Selection>,
    mpsc::Receiver<Picked>,
    mpsc::Receiver<()>,
) {
    let (tx, picked) = mpsc::channel();
    let (wake, rx) = mpsc::channel();
    let plan = contract::compile(include_str!(
        "../../../../../apps/notes/document/search.contract"
    ))
    .unwrap();
    let mut view = Display::with_calls(
        plan,
        Selection {
            source: Some(source),
            picked: Arc::new(tx),
        },
        (640, 480),
        96,
        move || {
            let _ = wake.send(());
        },
    )
    .unwrap();
    view.dispatch(Input::Expose, |f, _| Ok(f)).unwrap();
    (view, picked, rx)
}

fn search(paths: Vec<PathBuf>) -> (Display<Selection>, Vec<SelectedNote>) {
    let (view, picked) = scope(paths, false);
    let notes = picked.notes;
    assert!(
        view.host.find("row-0").is_some(),
        "show a result for each of {} notes, count {:?}, skipped {:?}, failure {:?}",
        notes.len(),
        view.host.text("count"),
        view.host.text("skipped"),
        view.host.text("failure")
    );
    (view, notes)
}

#[test]
fn seeded_only_current_picker_invocations_return_the_matched_line() {
    let folder = tempfile::tempdir().unwrap();
    let first = folder.path().join("Map.md");
    let second = folder.path().join("Sea.md");
    fs::write(&first, "Port").unwrap();
    fs::write(&second, "# 🌊\r\nFerry").unwrap();
    let (mut view, notes) = search(vec![first, second.clone()]);
    let show = |frame, _| Ok(frame);
    let watch = view.targets().watch_buttons();
    view.dispatch(Input::Expose, show).unwrap();
    let button = |name: &str| {
        watch
            .current()
            .iter()
            .find(|b| b.name == name)
            .map(|b| b.id)
            .expect(name)
    };
    let original = button("Open Map.md for editing");
    let queued = watch.invoke(original).unwrap();
    let row = button("Select Sea.md, # 🌊");
    assert!(view.deliver(watch.invoke(row).unwrap(), show).unwrap());
    let preview = button("Open Sea.md for editing");
    let other = watch.invoke(preview).unwrap();
    search_field(&view)(&mut view, "Ferry");
    assert!(view.deliver(queued, show).unwrap());
    assert!(view.deliver(other, show).unwrap());
    assert!(watch.invoke(preview).is_none());
    assert_eq!(view.host.root_string("accepted"), Some(""));

    let open = button("Open Sea.md at line 2");
    let focus = watch.focus(open).unwrap();
    assert!(!focus.picker_acceptance()("1:2"));
    assert!(view.deliver(focus, show).unwrap());
    assert!(!view.targets().capture(Input::Tick).picker_acceptance()(
        "1:2"
    ));
    let press = watch.invoke(open).unwrap();
    let accepts = press.picker_acceptance();
    assert!(!view.deliver(press, show).unwrap());
    let key = view.host.root_string("accepted").unwrap();
    assert!(accepts(key) && !accepts(""));
    let (note, caret) = resolve(notes, key).unwrap();
    assert_eq!(note.path(), second);
    assert_eq!(caret, "# 🌊\r\n".encode_utf16().count());
}

#[test]
fn seeded_notebook_counts_candidates_before_reading_only_direct_markdown_notes() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let open = || {
        let (view, picked) = scope(vec![root.to_owned()], true);
        (view, picked.notes)
    };
    fs::create_dir(root.join("Archive")).unwrap();
    fs::write(root.join("Archive/Other.md"), "Nested").unwrap();
    fs::write(root.join("Other.txt"), "Unrelated").unwrap();
    let (mut empty, notes) = open();
    assert!(notes.is_empty());
    assert_eq!(empty.host.text("scope").as_deref(), Some("Notes folder"));
    assert_eq!(empty.host.text("count").as_deref(), Some("0 notes on disk"));
    assert!(empty.host.find("skipped").is_none());
    let [down, up] = pointer(&empty, "choose-files");
    let show = |f, _| Ok(f);
    assert!(empty.dispatch(down, show).unwrap());
    assert!(!empty.dispatch(up, show).unwrap());
    assert_eq!(empty.host.root_string("accepted"), Some("files"));

    let (mut first, _) = open();
    let [down, up] = pointer(&first, "new-note");
    assert!(first.dispatch(down, show).unwrap());
    assert!(!first.dispatch(up, show).unwrap());
    assert_eq!(first.host.root_string("accepted"), Some("new"));

    for i in (1..=30).rev() {
        fs::write(
            root.join(format!("Río {i:02}.Md")),
            format!("\u{feff}# River {i:02}\r\nFerry"),
        )
        .unwrap();
    }
    let (mut another, _) = open();
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    let targets = another.targets();
    let field = another.input_face().unwrap().0.field;
    assert_eq!(another.host.focus(), Some(field.node));
    let stale = targets.field_shortcut(field, "n", ctrl, false).unwrap();
    another
        .deliver(targets.field_tab(field, false), show)
        .unwrap();
    assert_ne!(another.host.focus(), Some(field.node));
    assert!(another.deliver(stale, show).unwrap());
    assert_eq!(another.host.root_string("accepted"), Some(""));
    let new = targets.capture(Input::Stroke("n", ctrl, false));
    let accepts = new.picker_acceptance();
    assert!(!another.deliver(new, show).unwrap());
    assert_eq!(another.host.root_string("accepted"), Some("new"));
    assert!(accepts("new"));
    assert!(!accepts("files") && !accepts("0:1"));
    for input in [
        Input::Stroke("n", ctrl, true),
        Input::Stroke("n", Held { alt: true, ..ctrl }, false),
        Input::Stroke(
            "n",
            Held {
                shift: true,
                ..ctrl
            },
            false,
        ),
        Input::Stroke("n", Held { meta: true, ..ctrl }, false),
        Input::Stroke("n", Held::default(), false),
        Input::Stroke("m", ctrl, false),
        Input::Stroke("Escape", Held::default(), false),
        Input::Close,
    ] {
        assert!(!targets.capture(input).picker_acceptance()("new"));
    }
    let (mut focused, _) = open();
    let field = focused.input_face().unwrap().0.field;
    let targets = focused.targets();
    let shortcut = || targets.field_shortcut(field, "n", ctrl, false).unwrap();
    assert_eq!(focused.host.focus(), Some(field.node));
    assert!(targets.field_shortcut(field, "n", ctrl, true).is_none());
    assert!(targets.field_shortcut(field, "c", ctrl, false).is_none());
    focused
        .deliver(targets.field_focus(field, true), show)
        .unwrap();
    let new = shortcut();
    let accepts = new.picker_acceptance();
    assert!(!focused.deliver(new, show).unwrap());
    assert_eq!(focused.host.root_string("accepted"), Some("new"));
    assert!(accepts("new") && !accepts("0:1"));
    fs::write(root.join("Draft-early.md.pending"), "Partial").unwrap();
    fs::write(root.join("Draft-early.md.previous"), "Displaced").unwrap();
    fs::File::create(root.join("Large.md"))
        .unwrap()
        .set_len(exact_windows_form::DOCUMENT_BYTES + 1)
        .unwrap();
    fs::write(root.join("Invalid.MD"), [0xff]).unwrap();
    let (mut view, notes) = open();
    assert_eq!(notes.len(), 30);
    assert!(view.host.find("choose-files").is_none());
    assert!(view.host.find("new-note").is_none());
    assert_eq!(view.host.text("skipped").as_deref(), Some("2 skipped"));
    assert_eq!(view.host.text("name-0").as_deref(), Some("Río 01.Md"));
    enter_results(&mut view, 0);
    key(&mut view, "End");
    assert_eq!(view.host.text("name-29").as_deref(), Some("Río 30.Md"));
    let (note, caret) = resolve(notes, "29:12").unwrap();
    assert_eq!(note.text(), "# River 30\r\nFerry");
    assert_eq!(caret, 12);
    assert_eq!(note.path(), root.join("Río 30.Md"));

    fs::write(root.join("Another.md"), "Oversubscribed").unwrap();
    let (mut full, notes) = open();
    assert!(notes.is_empty());
    assert_eq!(full.host.text("name-0").as_deref(), Some("Another.md"));
    assert!(full.host.find("preview").is_none());
    let mut query = search_field(&full);
    query(&mut full, "Oversubscribed");
    assert!(full.host.find("open").is_none());
    assert!(full.host.find("row-0").is_none());
    query(&mut full, "RÍO 30");
    assert_eq!(full.host.text("name-0").as_deref(), Some("Río 30.Md"));
    assert!(full.host.find("preview").is_none());
    assert!(full.host.find("new-note").is_none());
    let choose = full.host.find("choose-files").unwrap();
    let field = full.input_face().unwrap().0.field;
    full.deliver(full.targets().field_tab(field, true), show)
        .unwrap();
    assert_eq!(full.host.focus(), full.host.find("cancel"));
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    assert!(full
        .dispatch(Input::Stroke("Tab", shift, false), show)
        .unwrap());
    assert_eq!(full.host.focus(), Some(choose));
    assert!(!full
        .dispatch(Input::Stroke("Enter", Held::default(), false), show)
        .unwrap());
    assert_eq!(full.host.root_string("accepted"), Some("files"));
    let (batch, notes) = search(vec![root.join("Río 30.Md")]);
    assert_eq!(batch.host.text("scope").as_deref(), Some("Find in notes"));
    assert!(batch.host.find("choose-files").is_none());
    assert!(batch.host.find("new-note").is_none());
    assert_eq!(notes.len(), 1);
}

fn note_editor() -> exact_windows_form::Form {
    let source = include_str!("../../../../../apps/notes/document/app.contract");
    let plan = contract::compile(source).unwrap();
    exact_windows_form::FormPlan::decode(&plan.encode())
        .unwrap()
        .open((420, 446))
        .unwrap()
}

fn assert_start_aligned(view: &Display<Selection>, ids: &[&str]) {
    for id in ids {
        let label = view.host.find(id).unwrap();
        let style = view
            .host
            .snapshot()
            .row::<exact_scene::TextStyle>(label)
            .unwrap()
            .0;
        assert!(
            matches!(style.alignment, 1 | 5),
            "{id} should align at the start of the row, got {}",
            style.alignment
        );
    }
}

#[test]
fn seeded_mixed_folder_keeps_journals_by_name_and_searches_short_notes() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let journal = root.join("B.md");
    let boundary = format!("\u{feff}River{}", "x".repeat(16376));
    fs::write(root.join("A.md"), &boundary).unwrap();
    fs::write(&journal, format!("{boundary}!")).unwrap();
    fs::write(root.join("C.md"), "River").unwrap();
    let (mut view, picked) = scope(vec![root.to_owned()], true);
    assert_eq!(view.host.text("name-1").as_deref(), Some("B.md"));
    assert_start_aligned(&view, &["name-0", "snippet-0", "name-1", "snippet-1"]);
    assert!(view.host.text("snippet-1").unwrap().contains("Name only"));
    assert!(view.host.find("skipped").is_none());
    assert_eq!(picked.notes.len(), 2);
    assert_eq!(resolve(picked.notes, "1:0").unwrap().0.text(), "River");
    let mut query = search_field(&view);
    query(&mut view, "river");
    assert_eq!(view.host.text("name-1").as_deref(), Some("C.md"));
    assert!(view.host.find("name-2").is_none());
    let show = |f, _| Ok(f);
    let [down, up] = pointer(&view, "open");
    view.dispatch(down, show).unwrap();
    query(&mut view, "b.md");
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert!(view.host.find("preview").is_none());
    assert!(view
        .host
        .text("open-current")
        .unwrap()
        .contains("current file"));
    fs::write(&journal, "New text").unwrap();
    let [down, up] = pointer(&view, "open");
    view.dispatch(down, show).unwrap();
    assert!(!view.dispatch(up, show).unwrap());
    let names = picked.names.unwrap();
    assert!(names.choose("name:1").is_err());
    let note = names
        .choose(view.host.root_string("accepted").unwrap())
        .unwrap();
    assert_eq!(note.path(), journal);
    assert_eq!(note.text(), "New text");
}

#[cfg(windows)]
#[test]
fn seeded_numbered_journals_keep_their_display_index_when_opened() {
    let folder = tempfile::tempdir().unwrap();
    for i in 1..=33 {
        fs::write(folder.path().join(format!("Day {i}.md")), i.to_string()).unwrap();
    }
    let (_, picked) = scope(vec![folder.path().to_owned()], true);
    let names = picked.names.unwrap();
    let note = names.choose("name:1").unwrap();
    assert_eq!(note.path(), folder.path().join("Day 2.md"));
    assert_eq!(note.text(), "2");
}

#[test]
fn seeded_names_only_open_the_current_child_after_a_fresh_choice() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    for i in 0..33 {
        fs::write(root.join(format!("Note {i:02}.md")), "Hidden").unwrap();
    }
    let (mut view, picked) = scope(vec![root.to_owned()], true);
    assert!(!picked.can_create && picked.notes.is_empty());
    let names = picked.names.unwrap();
    assert!(view
        .host
        .text("names-only")
        .unwrap()
        .contains("current file"));
    assert!(view.host.find("snippet-0").is_none());
    assert_start_aligned(&view, &["name-0"]);
    let (mut mouse, _) = scope(vec![root.to_owned()], true);
    click(&mut mouse, "row-5");
    let [down, up] = pointer(&mouse, "open");
    let show = |f, _| Ok(f);
    assert!(mouse.dispatch(down, show).unwrap());
    assert!(!mouse.dispatch(up, show).unwrap());
    assert_eq!(mouse.host.root_string("accepted"), Some("name:5"));
    for choice in [
        "0:1",
        "new",
        "name:33",
        "name:-1",
        "name:00",
        "name:+1",
        "name:../Other.md",
    ] {
        assert!(names.choose(choice).is_err(), "{choice}");
    }
    let [down, up] = pointer(&view, "open");
    view.dispatch(down, show).unwrap();
    key(&mut view, "End");
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert_eq!(view.host.text("name-32").as_deref(), Some("Note 32.md"));
    let last = root.join("Note 32.md");
    let journal = "New text\n".repeat(2048);
    fs::write(&last, format!("\u{feff}{journal}")).unwrap();
    assert!(SelectedNote::read(&last).is_err());
    assert!(!view
        .dispatch(Input::Stroke("Enter", Held::default(), false), show)
        .unwrap());
    let choice = view.host.root_string("accepted").unwrap();
    assert_eq!(choice, "name:32");
    let selected = names.choose(choice).unwrap();
    assert_eq!(selected.path(), last);
    assert_eq!(selected.text(), journal);
    let mut app = note_editor();
    app.bind_selected(&selected).unwrap();
    assert_eq!(&*app.stage().unwrap().fields[0].initial, journal);
    fs::remove_file(root.join("Note 00.md")).unwrap();
    assert!(names.choose("name:0").is_err());
    assert!(!root.join("Note 00.md.exact-lock").exists());
}

#[test]
fn seeded_name_open_counts_the_signature_against_the_document_limit() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Journal.md");
    let limit = exact_windows_form::DOCUMENT_BYTES as usize;
    let mut text = String::from("\u{feff}");
    text.push_str(&"x".repeat(limit - text.len()));
    fs::write(&path, &text).unwrap();
    let names = notebook(folder.path()).unwrap();
    assert_eq!(names.choose("name:0").unwrap().text().len(), limit - 3);
    text.push('!');
    fs::write(&path, text).unwrap();
    assert!(names.choose("name:0").is_err());
}

#[cfg(windows)]
#[test]
fn seeded_name_open_stays_with_the_folder_that_was_listed() {
    let parent = tempfile::tempdir().unwrap();
    let dir = parent.path().join("Local");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("Note.md"), "Selected").unwrap();
    for i in 0..32 {
        fs::write(dir.join(format!("Z{i}.md")), "Other").unwrap();
    }
    let (_, picked) = scope(vec![dir.clone()], true);
    let names = picked.names.unwrap().filter("inside:name:0").unwrap();
    let (_, single) = scope(vec![dir.clone()], true);
    fs::rename(&dir, parent.path().join("Archive")).unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("Note.md"), "Replacement").unwrap();

    let (_, picked) = from_source(Source::Filtered(names));
    let selected = &picked.notes[0];
    assert_eq!(selected.text(), "Selected");
    assert!(note_editor().bind_selected(selected).is_err());
    let (_, again) = from_source(picked.names.unwrap().restore().unwrap());
    let second = again.names.unwrap().filter("inside:name:0").unwrap();
    let (_, next) = from_source(Source::Filtered(second));
    assert_eq!(next.notes[0].text(), "Selected");
    assert!(note_editor().bind_selected(&next.notes[0]).is_err());
    let note = single.names.unwrap().choose("name:0").unwrap();
    assert_eq!(note.text(), "Selected");
    let mut app = note_editor();
    assert!(app.bind_selected(&note).is_err());
    assert!(!dir.join("Note.md.exact-lock").exists());
}

#[test]
fn seeded_search_inside_uses_the_exact_filtered_names_on_a_fresh_click() {
    let folder = tempfile::tempdir().unwrap();
    for i in 0..33 {
        let name = if i == 32 {
            "Last.md".into()
        } else {
            format!("Day {i:02}.md")
        };
        fs::write(folder.path().join(name), "Hidden").unwrap();
    }
    let (mut view, picked) = scope(vec![folder.path().to_owned()], true);
    assert!(picked.notes.is_empty());
    let mut filter = search_field(&view);
    assert!(view.host.find("inside").is_none());
    filter(&mut view, "Hidden");
    assert!(view.host.find("inside").is_none());
    filter(&mut view, "Last");
    assert!(view.host.find("inside").is_some());
    filter(&mut view, "Day 0");
    let [down, up] = pointer(&view, "inside");
    let show = |frame, _| Ok(frame);
    view.dispatch(down, show).unwrap();
    filter(&mut view, "Day 1");
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    filter(&mut view, "Day");
    let [down, up] = pointer(&view, "inside");
    view.dispatch(down, show).unwrap();
    assert!(!view.dispatch(up, show).unwrap());
    let ids = (0..32).map(|i| format!("name:{i}")).collect::<Vec<_>>();
    assert_eq!(
        view.host.root_string("accepted").unwrap(),
        format!("inside:{}", ids.join(","))
    );
}

#[test]
fn seeded_search_inside_validates_the_whole_group_before_reading() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let names = || Names {
        all: None,
        entries: (0..33).map(|i| format!("Day {i}.md")).collect(),
        path: root.to_owned(),
        open: Box::new(|_| panic!("opened during validation")),
    };
    let all = (0..33)
        .map(|i| format!("name:{i}"))
        .collect::<Vec<_>>()
        .join(",");
    for group in [
        "",
        "name:2,",
        "+1",
        "name:01",
        "name:3,name:3",
        "name:9,name:7",
        "name:2,name:33",
        "Day 1.md",
        "../Day 2.md",
        &all,
    ] {
        assert!(
            names().filter(&format!("inside:{group}")).is_none(),
            "{group}"
        );
    }
    let mut selected = names().filter("inside:name:1,name:17,name:32").unwrap();
    let directory = root.to_owned();
    let (opened, attempts) = mpsc::channel();
    selected.open = Box::new(move |name| {
        opened.send(name.to_owned()).unwrap();
        fs::File::open(directory.join(name))
    });
    fs::write(root.join("Day 1.md"), "First\r\nFerry").unwrap();
    fs::write(root.join("Day 17.md"), "Closed".repeat(3000)).unwrap();
    let (mut view, picked) = from_source(Source::Filtered(selected));
    assert_eq!(
        attempts.try_iter().collect::<Vec<_>>(),
        ["Day 1.md", "Day 17.md", "Day 32.md"]
    );
    assert_eq!(view.host.text("scope").as_deref(), Some("Selected notes"));
    assert_eq!(
        view.host.focus(),
        Some(view.input_face().unwrap().0.field.node)
    );
    assert_eq!(view.host.text("skipped").as_deref(), Some("1 skipped"));
    assert!(view.host.text("snippet-1").unwrap().contains("Name only"));
    assert!(!picked.can_create);
    assert!(view.host.find("new-note").is_none());
    assert!(view.host.find("inside").is_none());
    assert!(picked.names.unwrap().filter("inside:name:0").is_none());
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    let show = |frame, _| Ok(frame);
    assert!(view
        .dispatch(Input::Stroke("n", ctrl, false), show)
        .unwrap());
    let mut filter = search_field(&view);
    filter(&mut view, "Ferry");
    assert_eq!(view.host.text("line-0").as_deref(), Some("Line 2"));
    let [down, up] = pointer(&view, "open");
    view.dispatch(down, show).unwrap();
    assert!(!view.dispatch(up, show).unwrap());
    let (note, caret) = resolve(picked.notes, view.host.root_string("accepted").unwrap()).unwrap();
    assert_eq!(caret, 7);
    assert_eq!(note.text(), "First\r\nFerry");

    let mut missing = names().filter("inside:name:32").unwrap();
    let (tried, opened) = mpsc::channel();
    missing.open = Box::new(move |name| {
        tried.send(name.to_owned()).unwrap();
        Err(io::ErrorKind::NotFound.into())
    });
    let (mut view, picked) = from_source(Source::Filtered(missing));
    assert!(picked.notes.is_empty() && !picked.can_create);
    assert_eq!(view.host.text("skipped").as_deref(), Some("1 skipped"));
    assert!(view.host.find("choose-files").is_none());
    assert!(view.host.find("open").is_none());
    assert!(
        view.host.find("all-names").is_some(),
        "no way back after a skipped note"
    );
    let [down, up] = pointer(&view, "all-names");
    view.dispatch(down, show).unwrap();
    assert!(!view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some("all"));
    let (again, picked) = from_source(picked.names.unwrap().restore().unwrap());
    assert_eq!(again.host.text("scope").as_deref(), Some("Notes folder"));
    assert!(again.host.find("all-names").is_none());
    assert!(again.host.find("choose-files").is_some());
    let restored = picked.names.unwrap();
    assert_eq!(restored.entries, names().entries);
    assert_eq!(opened.try_iter().collect::<Vec<_>>(), ["Day 32.md"]);
    assert!(restored.restore().is_none());
}

#[test]
fn seeded_escape_from_the_focused_search_cannot_choose_a_note() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("Plan.md"), "Saturday").unwrap();
    let (mut view, _) = scope(vec![folder.path().to_owned()], true);
    let field = view.input_face().unwrap().0.field;
    let targets = view.targets();
    let escape = |held, repeat| targets.field_shortcut(field, "Escape", held, repeat);
    let plain = Held::default();
    assert!(escape(plain, true).is_none());
    assert!(escape(
        Held {
            control: true,
            ..plain
        },
        false
    )
    .is_none());
    let cancel = escape(plain, false).unwrap();
    let accepts = cancel.picker_acceptance();
    assert!(!accepts("new") && !accepts("0:1"));
    assert!(!view.deliver(cancel, |f, _| Ok(f)).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
}

#[test]
fn seeded_search_keeps_typing_and_traversal_while_the_file_opens() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Plan.md");
    fs::write(&path, "Pier\nFerry").unwrap();
    let (finish, blocked) = mpsc::channel();
    let names = Names {
        all: None,
        path: folder.path().to_owned(),
        entries: vec!["Plan.md".into()],
        open: Box::new(move |_| {
            blocked.recv_timeout(Duration::from_secs(10)).unwrap();
            fs::File::open(&path)
        }),
    };
    let (mut view, picked, wake) = begin(Source::Filtered(names));
    let field = view.input_face().unwrap().0.field;
    assert_eq!(view.host.focus(), Some(field.node));
    search_field(&view)(&mut view, "ferry");
    let show = |f, _| Ok(f);
    view.deliver(view.targets().field_tab(field, true), show)
        .unwrap();
    let cancel = view.host.find("cancel").unwrap();
    assert_eq!(view.host.focus(), Some(cancel));
    finish.send(()).unwrap();
    while view.host.unanswered() > 0 {
        wake.recv_timeout(Duration::from_secs(10)).unwrap();
        view.dispatch(Input::Tick, show).unwrap();
    }
    assert_eq!(picked.try_recv().unwrap().notes.len(), 1);
    assert_eq!(view.host.field_text(field.node), "ferry");
    assert_eq!(view.host.text("line-0").as_deref(), Some("Line 2"));
    assert_eq!(view.host.focus(), Some(cancel));
    assert!(!view
        .dispatch(Input::Stroke("Escape", Held::default(), false), show)
        .unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
}

#[test]
fn seeded_closing_the_search_stops_before_the_next_open() {
    close_after_first_open(Source::Filtered);
    close_after_first_open(|list| {
        Source::Search(Search {
            list,
            phrase: "ferry".into(),
            next: 0,
        })
    });
}

fn close_after_first_open(source: impl FnOnce(Names) -> Source) {
    let (opened, attempts) = mpsc::channel();
    let (finish, blocked) = mpsc::channel();
    let timeout = Duration::from_secs(10);
    let names = Names {
        all: None,
        path: PathBuf::new(),
        entries: vec!["First.md".into(), "Second.md".into()],
        open: Box::new(move |name| {
            opened.send(name.to_owned()).unwrap();
            blocked.recv_timeout(timeout).unwrap();
            Err(io::ErrorKind::NotFound.into())
        }),
    };
    let (view, picked, _) = begin(source(names));
    assert_eq!(attempts.recv_timeout(timeout).unwrap(), "First.md");
    drop(view);
    finish.send(()).unwrap();
    assert_eq!(
        attempts.recv_timeout(timeout),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert!(matches!(
        picked.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn seeded_name_limit_counts_each_row_and_never_accepts_a_prefix() {
    let mut names = vec!["x".repeat(124); 8192];
    assert!(fits(&names));
    names[0].push('a');
    assert!(!fits(&names));
    names[0].clear();
    names.push("Final.md".into());
    assert!(!fits(&names));
}

fn search_field(view: &Display<Selection>) -> impl FnMut(&mut Display<Selection>, &str) {
    let (face, shown) = view.input_face().unwrap();
    let mut field = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    move |view, text| {
        let edit = field.replace(0..field.units(), text).unwrap().unwrap();
        view.deliver(view.targets().edit(edit), |f, _| Ok(f))
            .unwrap();
    }
}

fn pointer(view: &Display<Selection>, name: &str) -> [Input; 2] {
    let node = view
        .host
        .find(name)
        .unwrap_or_else(|| panic!("missing {name}"));
    let rect = view
        .host
        .presented()
        .unwrap()
        .controls
        .iter()
        .find(|b| b.node == node)
        .unwrap()
        .rect;
    let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
    [Input::Down(x, y), Input::Up(x, y)]
}

fn enter_results(view: &mut Display<Selection>, revision: u64) {
    let (face, shown) = view.input_face().unwrap();
    assert_eq!(view.host.focus(), Some(face.field.node));
    let submit = view.targets().submit(face.field, shown, revision);
    assert!(view.deliver(submit, |frame, _| Ok(frame)).unwrap());
    assert_eq!(view.host.focus(), view.host.find("open"));
}

fn key(view: &mut Display<Selection>, key: &'static str) {
    assert!(
        view.dispatch(Input::Stroke(key, Held::default(), false), |f, _| Ok(f))
            .unwrap(),
        "{key} closed the search"
    );
}

fn click(view: &mut Display<Selection>, name: &str) {
    for event in pointer(view, name) {
        assert!(view.dispatch(event, |f, _| Ok(f)).unwrap());
    }
}

#[test]
fn seeded_reader_keeps_the_last_marker_at_the_search_limit() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Boarding.md");
    fs::write(&path, "- x\n".repeat(4095) + "Last").unwrap();
    let (mut view, _) = search(vec![path]);
    click(&mut view, "preview");
    click(&mut view, "read");
    let shown = view.host.text("reading-text").unwrap();
    assert_eq!(shown.matches('•').count(), 4095);
    assert!(shown.trim_end().ends_with("Last"));
    for (size, dpi) in [((640, 480), 96), ((1280, 960), 192)] {
        view.dispatch(Input::Resize(size, dpi), |f, _| Ok(f))
            .unwrap();
        key(&mut view, "End");
        let displayed = view.host.presented().unwrap();
        let scroller = displayed.scrollers.first().unwrap();
        assert!(scroller.offset > 40000., "{}", scroller.offset);
        key(&mut view, "Home");
        assert_eq!(view.host.presented().unwrap().scrollers[0].offset, 0.);
    }
    key(&mut view, "Escape");
    assert!(view.host.find("reading-page").is_none());
    assert_eq!(view.host.focus(), Some(view.host.find("open").unwrap()));
    let [Input::Down(x, y), _] = pointer(&view, "preview") else {
        unreachable!()
    };
    for input in [Input::Down(2 * x, 2 * y), Input::Up(2 * x, 2 * y)] {
        assert!(view.dispatch(input, |f, _| Ok(f)).unwrap());
    }
    assert_eq!(view.host.text("source-0").as_deref(), Some("- x"));
}

#[test]
fn seeded_preview_visits_only_readable_hits_and_opens_the_last_choice() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let last = root.join("Trip.md");
    let before = format!("{}🌊 İ ", "Boarding\r\n".repeat(100));
    fs::write(root.join("Ferry.md"), "").unwrap();
    fs::write(root.join("Ferry2.md"), "x".repeat(16385)).unwrap();
    fs::write(root.join("Map.md"), "Port").unwrap();
    fs::write(&last, format!("{before}Ferry and ferry")).unwrap();
    let (mut view, picked) = scope(vec![root.to_owned()], true);
    search_field(&view)(&mut view, "ferry");
    click(&mut view, "preview");
    let jump = |view: &mut Display<Selection>, key| {
        let held = Held {
            control: true,
            ..Held::default()
        };
        assert!(view
            .dispatch(Input::Stroke(key, held, false), |f, _| Ok(f))
            .unwrap());
    };
    jump(&mut view, "ArrowUp");
    assert_eq!(view.host.text("filename").as_deref(), Some("Ferry.md"));
    let [down, up] = pointer(&view, "open");
    let show = |f, _| Ok(f);
    view.dispatch(down, show).unwrap();
    jump(&mut view, "ArrowDown");
    assert_eq!(view.host.text("filename").as_deref(), Some("Trip.md"));
    assert_eq!(
        view.host.text("note-position").as_deref(),
        Some("2 of 2 · Ctrl+↑ ↓")
    );
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert_eq!(view.host.focus(), Some(view.host.find("reader").unwrap()));
    assert_eq!(
        view.host.text("source-100").as_deref(),
        Some("🌊 İ Ferry and ferry")
    );
    key(&mut view, "ArrowRight");
    click(&mut view, "read");
    click(&mut view, "previous-note");
    assert_eq!(view.host.text("filename").as_deref(), Some("Ferry.md"));
    assert!(view.host.find("position").is_none());
    assert_eq!(view.host.presented().unwrap().scrollers[0].offset, 0.);
    click(&mut view, "next-note");
    jump(&mut view, "ArrowDown");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("1 of 2 · Line 101")
    );
    key(&mut view, "Escape");
    assert_eq!(view.host.text("line-2").as_deref(), Some("Line 101"));
    assert_eq!(view.host.focus(), Some(view.host.find("open").unwrap()));
    assert!(!view
        .dispatch(Input::Stroke("Enter", Held::default(), false), show)
        .unwrap());
    let choice = view.host.root_string("accepted").unwrap();
    let (note, caret) = resolve(picked.notes, choice).unwrap();
    assert_eq!(note.path(), last);
    assert_eq!(caret, before.encode_utf16().count());
}

#[test]
fn seeded_reader_displays_markdown_but_opens_the_matching_source_line() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Trip.md");
    let source = format!(
        "# 🌊 **Trip**\r\n[First](ferry)\r\n{}```\r\n**deck**\r\n```\r\nLast *ferry*",
        "Boarding\r\n\r\n".repeat(60)
    );
    fs::write(&path, &source).unwrap();
    let (mut view, notes) = search(vec![path.clone()]);
    search_field(&view)(&mut view, "ferry");
    click(&mut view, "preview");
    assert_eq!(
        view.host.text("source-1").as_deref(),
        Some("[First](ferry)")
    );
    let [down, up] = pointer(&view, "open");
    let show = |f, _| Ok(f);
    view.dispatch(down, show).unwrap();
    let toggle = Input::Stroke(
        "r",
        Held {
            control: true,
            ..Held::default()
        },
        false,
    );
    view.dispatch(toggle, show).unwrap();
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert_eq!(
        view.host.focus(),
        Some(view.host.find("reading-page").unwrap())
    );
    let shown = view.host.text("reading-text").unwrap();
    assert!(
        shown.contains("🌊 Trip") && shown.contains("First"),
        "{shown}"
    );
    assert!(!shown.contains("**Trip**") && !shown.contains("(ferry)"));
    assert!(
        shown.contains("**deck**") && shown.contains("Last ferry"),
        "{shown}"
    );
    assert!(view.host.find("source-1").is_none());
    key(&mut view, "PageDown");
    assert!(view
        .host
        .presented()
        .unwrap()
        .scrollers
        .iter()
        .any(|s| s.offset > 0.));
    key(&mut view, "ArrowRight");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("2 of 2 · Line 126")
    );
    assert_eq!(
        view.host.text("source-125").as_deref(),
        Some("Last *ferry*")
    );
    click(&mut view, "read");
    click(&mut view, "source");
    assert_eq!(
        view.host.text("source-125").as_deref(),
        Some("Last *ferry*")
    );
    click(&mut view, "read");
    assert!(!folder.path().join("Trip.md.exact-lock").exists());
    assert_eq!(fs::read_to_string(path).unwrap(), source);
    for event in pointer(&view, "open") {
        if !view.dispatch(event, show).unwrap() {
            break;
        }
    }
    let choice = view.host.root_string("accepted").unwrap();
    let (_, caret) = resolve(notes, choice).unwrap();
    assert_eq!(
        caret,
        source[..source.rfind("ferry").unwrap()]
            .encode_utf16()
            .count()
    );
}

#[test]
fn seeded_preview_needs_a_fresh_press_to_open_a_later_match() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Journey.md");
    let start = "# İstanbul 🌊\r\nFerry and FERRY\r\n";
    let before = format!(
        "{start}{}{}\r\n",
        "On the water\r\n".repeat(79),
        "Long paragraph ".repeat(200)
    );
    fs::write(&path, format!("\u{feff}{before}Last ferry")).unwrap();
    let (mut view, notes) = search(vec![path.clone()]);
    let show = |f, _| Ok(f);
    search_field(&view)(&mut view, "ferry");
    click(&mut view, "preview");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("1 of 3 · Line 2")
    );
    assert_eq!(view.host.text("source-0").as_deref(), Some("# İstanbul 🌊"));
    assert!(view.host.text("context").is_none());
    click(&mut view, "next");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("2 of 3 · Line 2")
    );
    let [down, up] = pointer(&view, "open");
    view.dispatch(down, show).unwrap();
    key(&mut view, "ArrowRight");
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("3 of 3 · Line 83")
    );
    assert_eq!(view.host.text("source-82").as_deref(), Some("Last ferry"));
    let frame = |name| {
        view.host
            .snapshot()
            .window_frame(view.host.find(name).unwrap())
            .unwrap()
    };
    let (_, top, _, height) = frame("reader");
    let (_, y, _, h) = frame("source-82");
    let offset = view.host.presented().unwrap().scrollers[0].offset;
    assert!(
        y >= top + offset && y + h <= top + offset + height,
        "line at {y} with height {h}, list at {top} with height {height}, scrolled {offset}"
    );
    key(&mut view, "ArrowRight");
    key(&mut view, "ArrowLeft");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("2 of 3 · Line 2")
    );
    key(&mut view, "ArrowRight");
    key(&mut view, "Escape");
    assert_eq!(view.host.focus(), view.host.find("open"));
    assert_eq!(view.host.text("line-0").as_deref(), Some("Line 83"));
    assert!(!folder.path().join("Journey.md.exact-lock").exists());
    assert!(!view
        .dispatch(Input::Stroke("Enter", Held::default(), false), show)
        .unwrap());
    let (note, caret) = resolve(notes, view.host.root_string("accepted").unwrap()).unwrap();
    assert_eq!(note.path(), path);
    assert_eq!(caret, before.encode_utf16().count() + "Last ".len());
}

#[test]
fn seeded_note_search_reaches_the_last_line_at_the_selection_limit() {
    let folder = tempfile::tempdir().unwrap();
    let paths = (0..32)
        .map(|i| {
            let path = folder.path().join(format!("Day {i}.md"));
            let text = format!("{}Meet {i:02}", "x\n".repeat(8188));
            fs::write(&path, text).unwrap();
            path
        })
        .collect();
    let (mut view, notes) = search(paths);
    assert_eq!(notes.len(), 32);
    let show = |f, _| Ok(f);
    search_field(&view)(&mut view, "meet");
    key(&mut view, "End");
    assert_eq!(view.host.text("name-0").as_deref(), Some("Day 0.md"));
    enter_results(&mut view, 1);
    key(&mut view, "End");
    assert_eq!(view.host.text("name-31").as_deref(), Some("Day 31.md"));
    assert_eq!(view.host.text("line-31").as_deref(), Some("Line 8189"));
    view.dispatch(Input::Resize((1280, 960), 192), show)
        .unwrap();
    view.dispatch(
        Input::Stroke(
            "r",
            Held {
                control: true,
                ..Held::default()
            },
            false,
        ),
        show,
    )
    .unwrap();
    assert_eq!(view.host.text("source-8188").as_deref(), Some("Meet 31"));
    key(&mut view, "Home");
    assert_eq!(view.host.text("source-0").as_deref(), Some("x"));
    key(&mut view, "PageDown");
    assert!(view
        .host
        .presented()
        .unwrap()
        .scrollers
        .iter()
        .any(|s| s.offset > 0.));
    key(&mut view, "Escape");
    assert!(view.host.find("reader").is_none());
    assert_eq!(view.host.focus(), view.host.find("open"));
    assert_eq!(view.host.text("name-31").as_deref(), Some("Day 31.md"));
    assert!(!view
        .dispatch(Input::Stroke("Escape", Held::default(), false), show)
        .unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
}

#[test]
fn seeded_second_match_opens_at_its_source_position_on_the_same_line() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Journal.md");
    let before = "# İstanbul\r\n🌊 Ferry from İzmir, then ";
    fs::write(&path, format!("\u{feff}{before}FERRY")).unwrap();
    let (mut view, notes) = search(vec![path]);
    let watch = view.targets().watch_buttons();
    search_field(&view)(&mut view, "ferry");
    click(&mut view, "preview");
    key(&mut view, "ArrowRight");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("2 of 2 · Line 2")
    );
    key(&mut view, "Escape");
    assert!(watch
        .current()
        .iter()
        .any(|b| b.name == "Open Journal.md at line 2, match 2 of 2"));
    assert!(!view
        .dispatch(Input::Stroke("Enter", Held::default(), false), |f, _| Ok(f))
        .unwrap());
    let (_, caret) = resolve(notes, view.host.root_string("accepted").unwrap()).unwrap();
    assert_eq!(caret, before.encode_utf16().count());
}

#[test]
fn seeded_source_positions_require_a_boundary_in_the_search_text() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Map.md");
    fs::write(&path, "🌊İ").unwrap();
    let caret = |choice| {
        let note = SelectedNote::for_edit(&path, fs::File::open(&path).unwrap()).unwrap();
        resolve(vec![note], choice).map(|(_, at)| at)
    };
    assert_eq!(caret("0:1"), None);
    assert_eq!(caret("0:3"), Some(2));
    assert_eq!(caret("0:5"), None);
}

#[test]
fn seeded_preview_search_resets_when_the_query_changes() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Journal.md");
    fs::write(&path, "x".repeat(16384)).unwrap();
    let (mut view, _) = search(vec![path]);
    let mut type_in = search_field(&view);
    type_in(&mut view, "x");
    click(&mut view, "preview");
    key(&mut view, "ArrowRight");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("2 of 16384 · Line 1")
    );
    type_in(&mut view, "journal");
    assert!(view.host.find("reader").is_none());
    assert_eq!(view.host.text("line-0").as_deref(), Some("File name"));
    click(&mut view, "preview");
    assert!(view.host.find("next").is_none());
    assert!(view.host.find("position").is_none());
    type_in(&mut view, "xxx");
    click(&mut view, "preview");
    assert_eq!(
        view.host.text("position").as_deref(),
        Some("1 of 5461 · Line 1")
    );
    type_in(&mut view, &"x".repeat(80));
    click(&mut view, "preview");
    key(&mut view, "ArrowRight");
    assert!(view.host.text("context").unwrap().starts_with("…xxx"));
}

#[test]
fn seeded_note_search_matches_the_disk_snapshot_and_returns_only_an_explicit_choice() {
    let folder = tempfile::tempdir().unwrap();
    let files = [
        "Other.md",
        "Sea.md",
        "Map.MD",
        "Large.md",
        "Report.txt",
        "Null.md",
    ];
    let paths = files.map(|name| folder.path().join(name));
    for (p, data) in paths.iter().zip([
        "Café",
        "\u{feff}# Travel 🌊\r\nFerry at 9",
        "東京",
        &"x".repeat(16385),
        "Ferry",
        "a\0b",
    ]) {
        fs::write(p, data).unwrap();
    }
    let (mut view, notes) = search(paths.to_vec());
    assert_eq!(notes.len(), 3);
    assert_eq!(view.host.text("skipped").as_deref(), Some("3 skipped"));
    fs::write(&paths[1], "Later").unwrap();
    let mut type_in = search_field(&view);
    type_in(&mut view, "fErrY");
    assert_eq!(view.host.text("name-0").as_deref(), Some("Sea.md"));
    assert_eq!(view.host.text("line-0").as_deref(), Some("Line 2"));
    assert_eq!(view.host.text("snippet-0").as_deref(), Some("Ferry at 9"));
    assert!(view.host.find("row-1").is_none());
    let [down, up] = pointer(&view, "open");
    let show = |f, _| Ok(f);
    view.dispatch(down, show).unwrap();
    type_in(&mut view, "東京");
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert_eq!(view.host.text("name-0").as_deref(), Some("Map.MD"));
    type_in(&mut view, "missing");
    assert!(view.host.find("open").is_none());
    type_in(&mut view, "sea");
    assert_eq!(view.host.text("line-0").as_deref(), Some("File name"));
    let [down, up] = pointer(&view, "open");
    view.dispatch(down, show).unwrap();
    type_in(&mut view, "Ferry");
    assert!(
        view.dispatch(up, show).unwrap(),
        "recheck changed targets in the same document"
    );
    for event in pointer(&view, "row-0") {
        assert!(view.dispatch(event, show).unwrap());
    }
    assert!(!view
        .dispatch(Input::Stroke("Enter", Held::default(), false), show)
        .unwrap());
    let (chosen, caret) = resolve(notes, view.host.root_string("accepted").unwrap()).unwrap();
    assert_eq!(chosen.path(), paths[1]);
    assert_eq!(caret, "# Travel 🌊\r\n".encode_utf16().count());
    assert!(!folder.path().join("Sea.md.exact-lock").exists());
}

#[test]
fn seeded_journal_search_needs_a_fresh_confirmation_even_with_no_name_matches() {
    let dir = tempfile::tempdir().unwrap();
    let list = Names {
        all: None,
        entries: (0..730).map(|i| format!("Day {i:03}.md")).collect(),
        path: dir.path().to_owned(),
        open: Box::new(|_| panic!("typing or reviewing opened a child")),
    };
    let (mut view, picked) = from_source(Source::Restored(list));
    let mut filter = search_field(&view);
    assert!(view.host.find("search-folder").is_none());
    filter(&mut view, "Ferry");
    click(&mut view, "search-folder");
    assert_eq!(
        view.host.text("scan-limit").as_deref(),
        Some("Up to 730 names · 16 KiB per note · 32 matches")
    );
    let [down, up] = pointer(&view, "confirm-search");
    let show = |f, _| Ok(f);
    view.dispatch(down, show).unwrap();
    filter(&mut view, "  İ ΟΣ  ");
    assert!(view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert!(view.host.find("confirm-search").is_none());
    click(&mut view, "search-folder");
    assert_eq!(view.host.text("scan-term").as_deref(), Some("İ ΟΣ"));
    let [down, up] = pointer(&view, "confirm-search");
    view.dispatch(down, show).unwrap();
    assert!(!view.dispatch(up, show).unwrap());
    assert_eq!(view.host.root_string("accepted"), Some("scan:İ ΟΣ"));
    assert!(picked.notes.is_empty());
}

fn journal(
    names: usize,
    open: impl Fn(&str) -> io::Result<fs::File> + Send + std::panic::UnwindSafe + 'static,
) -> Picked {
    from_source(Source::Restored(Names {
        entries: (0..names).map(|i| format!("Ferry {i}.md")).collect(),
        all: None,
        path: PathBuf::from("notes"),
        open: Box::new(open),
    }))
    .1
}

#[test]
fn seeded_journal_search_confirms_saved_text_and_resumes_after_the_last_hit() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.md");
    let other = dir.path().join("other.md");
    let large = dir.path().join("large.md");
    fs::write(&first, "\u{feff}🌊 İ\nİ ΟΣ Ferry").unwrap();
    fs::write(&other, "Quiet").unwrap();
    fs::write(&large, "İ ΟΣ Ferry".repeat(2000)).unwrap();
    let (tx, rx) = mpsc::channel();
    let picked = journal(730, move |name| {
        tx.send(name.to_string()).unwrap();
        match name {
            "Ferry 0.md" => fs::File::open(&large),
            "Ferry 1.md" => Err(io::ErrorKind::NotFound.into()),
            "Ferry 2.md" => fs::File::open(&other),
            _ => fs::File::open(&first),
        }
    });
    let (mut view, picked) = from_source(picked.search("scan:İ ΟΣ Ferry").unwrap());
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        (0..35).map(|i| format!("Ferry {i}.md")).collect::<Vec<_>>()
    );
    assert_eq!(
        view.host.text("count").as_deref(),
        Some("32 matches · Names 1–35 of 730")
    );
    assert_eq!(view.host.text("skipped").as_deref(), Some("2 skipped"));
    assert_eq!(view.host.text("line-0").as_deref(), Some("Line 2"));
    assert_eq!(
        view.host.text("scan-phrase").as_deref(),
        Some("Saved text · İ ΟΣ Ferry")
    );
    assert!(picked.names.is_none());
    assert_eq!(picked.notes.len(), 32);
    let [down, up] = pointer(&view, "continue-search");
    view.dispatch(down, |f, _| Ok(f)).unwrap();
    assert!(!view.dispatch(up, |f, _| Ok(f)).unwrap());
    let (mut view, picked) = from_source(
        picked
            .search(view.host.root_string("accepted").unwrap())
            .unwrap(),
    );
    assert_eq!(view.host.text("name-0").as_deref(), Some("Ferry 35.md"));
    assert_eq!(rx.try_iter().count(), 32);
    click(&mut view, "preview");
    assert!(view.host.find("continue-search").is_none());
    let [down, up] = pointer(&view, "open");
    view.dispatch(down, |f, _| Ok(f)).unwrap();
    assert!(!view.dispatch(up, |f, _| Ok(f)).unwrap());
    let (_, caret) = resolve(picked.notes, view.host.root_string("accepted").unwrap()).unwrap();
    assert_eq!(caret, "🌊 İ\n".encode_utf16().count());
}

#[test]
fn seeded_journal_search_bounds_failed_opens_and_restores_names_after_an_empty_page() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("last.md");
    fs::write(&path, "No boat").unwrap();
    let (tx, rx) = mpsc::channel();
    let picked = journal(1025, move |name| {
        tx.send(name.to_string()).unwrap();
        if name == "Ferry 1024.md" {
            return fs::File::open(&path);
        }
        Err(io::ErrorKind::NotFound.into())
    });
    let (view, picked) = from_source(picked.search("scan:Ferry").unwrap());
    assert_eq!(rx.try_iter().count(), 1024);
    assert_eq!(
        view.host.text("count").as_deref(),
        Some("0 matches · Names 1–1024 of 1025")
    );
    assert_eq!(view.host.text("skipped").as_deref(), Some("1024 skipped"));
    assert!(view.host.find("continue-search").is_some());
    let (view, picked) = from_source(picked.search("continue").unwrap());
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["Ferry 1024.md"]);
    assert!(view.host.find("continue-search").is_none());
    assert!(view.host.find("open").is_none());
    assert!(view.host.find("all-names").is_some());
    let (view, _) = from_source(picked.search("all").unwrap());
    assert_eq!(
        view.host.text("count").as_deref(),
        Some("1025 of 1025 file names")
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn seeded_journal_search_discards_a_held_confirmation_before_restarting() {
    let (tx, rx) = mpsc::channel();
    let picked = journal(33, move |name| {
        tx.send(name.to_owned()).unwrap();
        Err(io::ErrorKind::NotFound.into())
    });
    let (mut view, picked) = from_source(picked.search("scan:winter").unwrap());
    assert_eq!(rx.try_iter().count(), 33);
    let watch = view.targets().watch_buttons();
    let mut type_in = search_field(&view);
    type_in(&mut view, "north");
    let id = watch
        .current()
        .iter()
        .find(|b| b.name == "Search folder")
        .unwrap()
        .id;
    let queued = watch.invoke(id).unwrap();
    let [down, up] = pointer(&view, "confirm-search");
    let show = |f, _| Ok(f);
    view.dispatch(down, show).unwrap();
    type_in(&mut view, "south");
    assert!(view.dispatch(up, show).unwrap());
    assert!(view.deliver(queued, show).unwrap());
    assert!(watch.invoke(id).is_none());
    assert_eq!(view.host.root_string("accepted"), Some(""));
    assert!(rx.try_recv().is_err());
    let [down, up] = pointer(&view, "confirm-search");
    view.dispatch(down, show).unwrap();
    assert!(!view.dispatch(up, show).unwrap());
    let (view, _) = from_source(
        picked
            .search(view.host.root_string("accepted").unwrap())
            .unwrap(),
    );
    assert_eq!(
        view.host.text("scan-phrase").as_deref(),
        Some("Saved text · south")
    );
    assert_eq!(rx.try_iter().next().as_deref(), Some("Ferry 0.md"));
}
