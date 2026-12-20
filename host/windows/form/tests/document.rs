#![cfg(feature = "documents")]

use exact_windows_editor::Document;
use exact_windows_form::{Form, FormPlan};
use std::{fs, path::Path};

const NOTE: &str = include_str!("../../../../apps/notes/document/app.contract");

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
}
