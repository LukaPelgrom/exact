use super::*;
use exact_windows_editor::Document;

#[cfg(feature = "note-search")]
#[test]
fn seeded_save_files_stay_out_of_markdown_search() {
    use std::fs;
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let pending = document::draft(root).unwrap();
    let previous = document::displaced(pending.path());
    fs::write(pending.path(), "In progress").unwrap();
    fs::write(&previous, "Old version").unwrap();
    for path in [pending.path(), previous.as_path()] {
        assert_eq!(path.parent(), Some(root));
        assert!(SelectedNote::read(path).is_err(), "indexed {path:?}");
    }
    let real = root.join("Draft-notes.md");
    fs::write(&real, "Published").unwrap();
    assert_eq!(SelectedNote::read(&real).unwrap().text(), "Published");
}

#[test]
fn seeded_theme_change_keeps_the_mounted_draft_and_recolors_native_text() {
    let src = include_str!("../../letter.contract")
        .replace("-exact-secondary-label", "light-dark(#123456, #fedcba)")
        .replace(
            "text \"Message\"",
            "text \"Message\" color-scheme=\"light\"",
        )
        .replace(
            "text \"Subject\" color=\"-exact-label\"",
            "text \"Subject\" color=\"#00000000\"",
        );
    let plan = contract::compile(&src).unwrap();
    let mut form = FormPlan::decode(&plan.encode())
        .unwrap()
        .open((640, 480))
        .unwrap();
    let light = form.stage().unwrap();
    let field = light.fields[0].field;
    let mut doc = Document::new(field, light.revision, &light.fields[0].initial).unwrap();
    assert_eq!(light.fields[0].colors, None);
    assert_eq!(light.labels[0].color, 0x123456ff);
    form.present(light.painted).unwrap();
    form.edit(doc.replace(0..doc.units(), "New draft").unwrap().unwrap())
        .unwrap();
    form.set_dark(true);
    let dark = form.stage().unwrap();
    assert_eq!(dark.labels[0].color, 0xfedcbaff);
    assert_eq!(dark.labels[1].text, "New draft");
    assert_ne!(dark.labels[1].color, light.labels[1].color);
    assert_eq!(dark.labels[2].color, 0);
    assert_eq!(dark.labels[3].color, light.labels[3].color);
    assert_eq!(dark.fields[0].field, field);
    assert!(dark.fields.iter().all(|face| face.colors.is_some()));
    form.present(dark.painted).unwrap();
    form.set_dark(false);
    let restored = form.stage().unwrap();
    assert_eq!(restored.labels[1].color, light.labels[1].color);
    assert_eq!(restored.fields[0].colors, None);
    assert_eq!(restored.fields[0].field, field);
    assert_eq!(form.host.field_text(field.node), "New draft");
}

#[test]
fn seeded_local_edits_never_rescan_the_prefix() {
    for lines in [2048, 16384] {
        let mut form = Form::open((640, 480)).unwrap();
        let page = form.stage().unwrap();
        form.present(page.painted).unwrap();
        let field = page.fields[2].field;
        let mut doc = Document::new(field, page.revision, "").unwrap();
        let prefix = format!("{}🦊東\n", "a".repeat(56)).repeat(lines);
        form.edit(doc.replace(0..0, &prefix).unwrap().unwrap())
            .unwrap();
        let at = doc.units();
        let local = |scalars| scalars <= 1;
        assert!(!local(prefix.chars().count()));
        for (span, text, expected) in [
            (at..at, "🦊", 0),
            (at..at + 2, "", 1),
            (at - 1..at, "語", 1),
            (at..at, "a", 0),
        ] {
            form.edit(doc.replace(span, text).unwrap().unwrap())
                .unwrap();
            let visited = form.fields[2].visited.get();
            assert!(local(visited), "walked {visited} scalars on {lines} lines");
            assert_eq!(visited, expected);
            let page = form.stage().unwrap();
            form.present(page.painted).unwrap();
        }
        let value = form.host.field_text(field.node);
        assert_eq!(value.strip_suffix("語a"), prefix.strip_suffix('\n'));
    }
}

#[test]
fn seeded_rejected_ranges_leave_the_next_edit_at_the_same_position() {
    let mut form = Form::open((640, 480)).unwrap();
    let page = form.stage().unwrap();
    form.present(page.painted).unwrap();
    let field = page.fields[2].field;
    let mut doc = Document::new(field, page.revision, "").unwrap();
    let mut draft = String::new();
    for (range, text) in [
        (0..0, "🦊XY東é🦊"),
        (4..5, "😀"),
        (0..2, "a"),
        (3..5, "語"),
        (2..3, ""),
        (6..6, "か"),
        (0..7, "🦊"),
    ] {
        let original: Vec<_> = draft.encode_utf16().collect();
        let edit = doc.replace(range.clone(), text).unwrap().unwrap();
        let previous = form.fields[2].cursor;
        // Try every interior surrogate from both directions, including
        // edits that end exactly where the last accepted edit left off.
        for (i, unit) in original.iter().enumerate() {
            if (0xdc00..=0xdfff).contains(unit) {
                for bad in [i..i, 0..i, i..original.len()] {
                    let mut invalid = edit.clone();
                    invalid.replaced = bad;
                    assert!(form.edit(invalid).is_err());
                    assert_eq!(form.host.field_text(field.node), draft);
                    assert_eq!(form.fields[2].cursor, previous);
                }
            }
        }
        let mut expected = original;
        expected.splice(range, text.encode_utf16());
        draft = String::from_utf16(&expected).unwrap();
        form.edit(edit).unwrap();
        assert_eq!(form.host.field_text(field.node), draft);
    }
    if form.present(form.stage().unwrap().painted).unwrap() {
        assert!(!form.present(form.stage().unwrap().painted).unwrap());
    }
    assert_eq!(form.host.field_text(field.node), draft);
}
