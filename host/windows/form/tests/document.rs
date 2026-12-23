#![cfg(feature = "documents")]

use exact_windows_editor::Document;
use exact_windows_form::{Form, FormPlan};
use std::{fs, path::Path};

const NOTE: &str = include_str!("../../../../apps/notes/document/app.contract");

#[cfg(all(feature = "note-search", feature = "format-bar"))]
#[test]
fn seeded_notes_packages_the_editor_for_this_host() {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/notes.plan"));
    let mut editor = contract::compile(NOTE).unwrap();
    assert!(bytes.as_slice() == editor.encode());
    assert!(FormPlan::decode(bytes).unwrap().uses_markdown());

    editor.kernel_schema_digest ^= 1;
    assert!(FormPlan::decode(&editor.encode()).is_err_and(|e| e.contains("kernel schema")));
}

#[test]
fn seeded_document_menu_requires_markdown_markup() {
    let markdown = |source| {
        let plan = contract::compile(source).unwrap();
        FormPlan::decode(&plan.encode()).unwrap().uses_markdown()
    };
    assert!(markdown(NOTE));
    assert!(!markdown(&NOTE.replace(r#"markup="markdown""#, "")));
}

fn form(source: &str) -> Form {
    let plan = contract::compile(source).unwrap();
    FormPlan::decode(&plan.encode())
        .unwrap()
        .open((420, 446))
        .unwrap()
}

fn open(path: &Path) -> Result<(Form, Document), String> {
    let mut form = form(NOTE);
    form.bind_document(path)?;
    let page = form.stage()?;
    let field = &page.fields[0];
    assert!(field.markdown && field.multiline);
    let input = Document::new(field.field, page.revision, &field.initial).unwrap();
    form.present(page.painted)?;
    Ok((form, input))
}

#[cfg(feature = "note-search")]
#[test]
fn seeded_selected_note_rejects_changed_replaced_or_missing_files() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Budget.md");
    let source = "\u{feff}# 春\r\nTrain fare";
    fs::write(&path, source).unwrap();
    let snapshot = exact_windows_form::SelectedNote::read(&path).unwrap();
    assert_eq!(snapshot.text(), "# 春\r\nTrain fare");
    let bind = || {
        let mut app = form(NOTE);
        app.bind_selected(&snapshot)?;
        Ok::<_, String>(app)
    };
    let active = bind().unwrap();
    assert!(bind().is_err(), "a second editor cannot take the lease");
    drop(active);
    fs::write(&path, "# A newer note").unwrap();
    assert!(bind().is_err(), "do not substitute a different version");
    fs::rename(&path, folder.path().join("Old.md")).unwrap();
    fs::write(&path, source).unwrap();
    assert!(
        bind().is_err(),
        "the same text in a new file is a different note"
    );
    fs::write(&path, [0xff]).unwrap();
    let error = bind().err().unwrap();
    assert!(
        error.contains("note changed"),
        "decoded a replacement: {error}"
    );
    fs::remove_file(&path).unwrap();
    assert!(bind().is_err(), "a search result cannot create a note");
    assert!(!path.exists());
}

#[test]
fn seeded_saved_note_shares_initial_text_until_the_first_write() {
    use std::sync::Arc;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Menu.md");
    fs::write(&path, "\u{feff}# Tea\r\n🍵").unwrap();
    let (mut app, mut input) = open(&path).unwrap();
    let initial = app.stage().unwrap().fields[0].initial.clone();
    app.edit(input.replace(2..5, "茶").unwrap().unwrap())
        .unwrap();
    let before = Arc::strong_count(&initial);
    app.save_document().unwrap();
    assert_eq!(Arc::strong_count(&initial) + 1, before);
    assert_eq!(&*initial, "# Tea\r\n🍵");
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}# 茶\r\n🍵");
}

#[test]
fn seeded_new_note_publishes_an_empty_file_and_never_adopts_an_existing_one() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("昼食.md");
    let taken = folder.path().join("Plans.md");
    fs::write(&taken, "Keep me").unwrap();
    let mut new = form(NOTE);
    assert!(new.create_document(&taken).is_err());
    assert_eq!(fs::read_to_string(&taken).unwrap(), "Keep me");
    assert!(new
        .create_document(&folder.path().join("Wrong.txt"))
        .is_err());
    assert!(!folder.path().join("Wrong.txt").exists());
    new.create_document(&path).unwrap();
    assert!(fs::read(&path).unwrap().is_empty());
    assert!(open(&path).is_err());
    let page = new.stage().unwrap();
    let field = &page.fields[0];
    let mut input = Document::new(field.field, page.revision, &field.initial).unwrap();
    new.present(page.painted).unwrap();
    new.edit(input.replace(0..0, "# Lunch").unwrap().unwrap())
        .unwrap();
    new.save_document().unwrap();
    drop(new);
    assert_eq!(fs::read_to_string(&path).unwrap(), "# Lunch");
}

#[test]
fn seeded_reopen_preserves_unicode_and_edited_ranges() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Lunch 計画.md");
    {
        let (mut form, mut input) = open(&path).unwrap();
        form.edit(input.replace(0..0, "# Soup 🥕\r\n*salt*").unwrap().unwrap())
            .unwrap();
        form.save_document().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Soup 🥕\r\n*salt*");
        assert!(open(&path).is_err(), "allowed two writers");
    }
    let (mut form, mut input) = open(&path).unwrap();
    form.edit(input.replace(7..9, "葱").unwrap().unwrap())
        .unwrap();
    form.save_document().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "# Soup 葱\r\n*salt*");
    drop(form);
    let (form, _) = open(&path).unwrap();
    assert_eq!(
        &*form.stage().unwrap().fields[0].initial,
        "# Soup 葱\r\n*salt*"
    );
}

#[test]
fn seeded_utf8_signature_stays_on_disk_through_save_and_recovery() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("First.md");
    let copy = folder.path().join("Copy.md");
    fs::write(&path, "\u{feff}# Tea\r\n🍵").unwrap();
    let (mut form, input) = open(&path).unwrap();
    let mut input = input.with_markdown();
    let layout = input.markdown().unwrap();
    assert_eq!(layout.heading_from(input.units(), true), Some(2));
    form.edit(input.replace(2..5, "茶").unwrap().unwrap())
        .unwrap();
    form.save_document().unwrap();
    let saved = "# 茶\r\n🍵";
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("\u{feff}{saved}")
    );
    fs::write(&path, saved).unwrap();
    form.edit(input.replace(0..0, "新\n").unwrap().unwrap())
        .unwrap();
    assert!(form.save_document().is_err());
    form.save_document_as(&copy).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    assert_eq!(
        fs::read_to_string(&copy).unwrap(),
        format!("\u{feff}新\n{saved}")
    );
}

#[test]
fn seeded_a_leading_text_character_survives_reopening() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Prefix.md");
    let (mut form, mut input) = open(&path).unwrap();
    let text = "\u{feff}A\u{feff}B";
    form.edit(input.replace(0..0, text).unwrap().unwrap())
        .unwrap();
    form.save_document().unwrap();
    let copy = folder.path().join("Copy.md");
    form.save_document_as(&copy).unwrap();
    form.edit(input.replace(0..1, "").unwrap().unwrap())
        .unwrap();
    form.save_document().unwrap();
    assert_eq!(fs::read_to_string(&copy).unwrap(), "A\u{feff}B");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("\u{feff}{text}")
    );
    let (form, _) = open(&path).unwrap();
    assert_eq!(&*form.stage().unwrap().fields[0].initial, text);
}

#[test]
fn seeded_other_writer_keeps_its_version_and_the_draft() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Notes.md");
    fs::write(&path, "A").unwrap();
    let (mut form, mut input) = open(&path).unwrap();
    form.edit(input.replace(0..1, "B").unwrap().unwrap())
        .unwrap();
    fs::write(&path, "C").unwrap();
    assert!(form.save_document().is_err(), "overwrote another editor");
    assert_eq!(fs::read_to_string(&path).unwrap(), "C");
    fs::write(&path, "A").unwrap();
    form.save_document().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "B");
}

#[test]
fn seeded_recovery_moves_the_writer_only_after_publishing_a_new_file() {
    let folder = tempfile::tempdir().unwrap();
    let old = folder.path().join("Walk.md");
    let taken = folder.path().join("Taken.md");
    let new = folder.path().join("Walk お茶.md");
    fs::write(&old, "A").unwrap();
    let (mut form, mut input) = open(&old).unwrap();
    let draft = "☕".repeat(32_768);
    form.edit(input.replace(0..1, &draft).unwrap().unwrap())
        .unwrap();
    fs::write(&old, "external").unwrap();
    assert!(form.save_document().is_err());
    fs::write(&taken, &draft).unwrap();
    assert!(
        form.save_document_as(&taken).is_err(),
        "adopted an existing file"
    );
    assert!(!folder.path().join("Taken.md.exact-lock").exists());
    assert!(form.save_document_as(&new.with_extension("txt")).is_err());
    let (other, _) = open(&new).unwrap();
    assert!(form.save_document_as(&new).is_err(), "ignored a live lease");
    assert!(!new.exists());
    assert!(open(&old).is_err(), "lost the original lease");
    assert!(form.save_document().is_err(), "forgot the conflict");
    drop(other);
    form.save_document_as(&new).unwrap();
    assert_eq!(fs::read_to_string(&new).unwrap(), draft);
    assert!(open(&new).is_err(), "no lease on the new note");
    assert!(open(&old).is_ok(), "kept the old lease");
    form.edit(input.replace(0..0, "Now ").unwrap().unwrap())
        .unwrap();
    form.save_document().unwrap();
    assert_eq!(fs::read_to_string(&old).unwrap(), "external");
    assert_eq!(fs::read_to_string(&taken).unwrap(), draft);
    assert_eq!(fs::read_to_string(&new).unwrap(), format!("Now {draft}"));
}

#[test]
fn seeded_new_file_cannot_displace_another_writers_note() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("New.md");
    let (mut form, mut input) = open(&path).unwrap();
    form.edit(input.replace(0..0, "draft").unwrap().unwrap())
        .unwrap();
    fs::write(&path, "other note").unwrap();
    assert!(form.save_document().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "other note");
    fs::remove_file(&path).unwrap();
    form.save_document().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "draft");
}

#[cfg(windows)]
#[test]
fn seeded_sharing_violation_keeps_the_save_pending_until_retry() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Shared.md");
    fs::write(&path, "old").unwrap();
    let (mut form, mut input) = open(&path).unwrap();
    form.edit(input.replace(0..3, "new").unwrap().unwrap())
        .unwrap();
    let reader = fs::File::options()
        .read(true)
        .share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0)
        .open(&path)
        .unwrap();
    assert!(form.save_document().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    drop(reader);
    form.save_document().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
}

#[test]
fn seeded_rejects_invalid_text_and_ambiguous_forms_before_writing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("broken.md");
    fs::write(&path, [0xff]).unwrap();
    assert!(open(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), [0xff]);
    let mut letter = form(include_str!("../letter.contract"));
    assert!(letter
        .bind_document(&folder.path().join("letter.md"))
        .is_err());
    assert!(!folder.path().join("letter.md").exists());

    // A note whose button would replace the document's menus.
    #[cfg(feature = "apps")]
    {
        use exact_windows_form::AppPlan;
        let button = r#"button "Mark" -exact-menu="file" press=mark
      textarea "#;
        let mark = "  state marked = false\n  action mark:\n    marked = true\n  view:";
        let source = NOTE.replace("textarea ", button).replace("  view:", mark);
        let bytes = contract::compile(&source).unwrap().encode();
        assert!(FormPlan::decode(&bytes).is_err_and(|e| e.contains("apps runner")));
        let AppPlan::Form(note) = AppPlan::decode(&bytes, "/").unwrap() else {
            panic!("expected a form")
        };
        let mut note = note.open((420, 446)).unwrap();
        assert!(note.stage().unwrap().menu.is_some());
        let path = folder.path().join("marked.md");
        let error = note.bind_document(&path).unwrap_err();
        assert!(error.starts_with("Open a fixed document"), "{error}");
        assert!(!path.exists());
    }
}

#[cfg(feature = "note-search")]
#[test]
fn seeded_stale_search_result_does_not_create_a_lock_in_a_replacement_folder() {
    let folder = tempfile::tempdir().unwrap();
    let notes = folder.path().join("Notes");
    fs::create_dir(&notes).unwrap();
    let path = notes.join("Budget.md");
    fs::write(&path, "Train fare").unwrap();
    let selected = exact_windows_form::SelectedNote::read(&path).unwrap();
    // Windows keeps the directory in place while it contains an open file.
    fs::rename(&path, folder.path().join("Original.md")).unwrap();
    fs::rename(&notes, folder.path().join("Archive")).unwrap();
    fs::create_dir(&notes).unwrap();
    fs::write(&path, "Train fare").unwrap();
    assert!(form(NOTE).bind_selected(&selected).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "Train fare");
    assert!(!notes.join("Budget.md.exact-lock").exists());
}
