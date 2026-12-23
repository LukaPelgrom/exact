use super::*;
use exact_windows_editor::Document;

fn key(app: &mut Display<Table>, key: &'static str, shift: bool) {
    let held = Held {
        control: key == "f",
        shift,
        ..Held::default()
    };
    app.dispatch(Input::Stroke(key, held, false), |f, _| Ok(f))
        .unwrap();
}

#[test]
fn seeded_apply_chord_uses_the_focused_draft_once() {
    let (mut app, wake) = open_with_wake("4\t=A1*2");
    let targets = app.targets();
    let (face, shown) = app.input_face().unwrap();
    assert!(
        face.multiline && face.submit,
        "draft must accept Ctrl+Enter"
    );
    let field = face.field;
    let mut doc = Document::new(field, shown, "").unwrap();
    let show = |f, _| Ok(f);
    let apply = |app: &mut Display<Table>, revision| {
        app.deliver(targets.submit(field, shown, revision), show)
            .unwrap();
    };
    app.deliver(targets.field_focus(field, true), show).unwrap();
    assert_eq!(app.host.focus(), Some(field.node));
    apply(&mut app, 0);
    assert_eq!(
        app.host.text("value-B1").as_deref(),
        Some("8"),
        "do not clear A1"
    );
    for (at, text) in [(0, "=2"), (2, "+5")] {
        let edit = doc.replace(at..at, text).unwrap().unwrap();
        app.deliver(targets.edit(edit), show).unwrap();
    }
    apply(&mut app, 1);
    assert_eq!(app.host.field_text(field.node), "=2+5");
    assert_eq!(app.host.find("commit"), app.host.find("apply"));
    assert_eq!(
        app.host.text("value-B1").as_deref(),
        Some("8"),
        "stale draft"
    );
    let find = app.input_face_at(1).unwrap().0.field;
    app.deliver(targets.field_focus(find, true), show).unwrap();
    assert_eq!(app.host.focus(), Some(find.node));
    apply(&mut app, 2);
    assert_eq!(
        app.host.text("value-B1").as_deref(),
        Some("8"),
        "focus moved to Find"
    );
    app.deliver(targets.field_focus(field, true), show).unwrap();
    assert_eq!(app.host.focus(), Some(field.node));
    apply(&mut app, 2);
    apply(&mut app, 2);
    settle(&mut app, &wake);
    assert_eq!(app.host.text("value-B1").as_deref(), Some("14"));
    assert_eq!(app.host.focus(), app.host.find("selection"));
    click(&mut app, "undo");
    settle(&mut app, &wake);
    assert_eq!(app.host.text("value-B1").as_deref(), Some("8"));
    let ctrl = Held {
        control: true,
        ..Default::default()
    };
    app.dispatch(Input::Stroke("Enter", ctrl, false), show)
        .unwrap();
    settle(&mut app, &wake);
    assert_eq!(
        app.host.text("value-B1").as_deref(),
        Some("8"),
        "grid must not reapply"
    );
}

#[test]
fn seeded_apply_chord_leaves_clear_and_expansion_explicit() {
    for value in ["\n", "\t", "1\t2\n3", "7\t8\t9", "7\t\n3\t4\n"] {
        let (mut app, wake) = open_with_wake("1\t2\n3\t4");
        let (face, shown) = app.input_face().unwrap();
        let targets = app.targets();
        let mut doc = Document::new(face.field, shown, "").unwrap();
        let edit = doc.replace(0..0, value).unwrap().unwrap();
        let show = |f, _| Ok(f);
        app.deliver(targets.field_focus(face.field, true), show)
            .unwrap();
        app.deliver(targets.edit(edit), show).unwrap();
        app.deliver(targets.submit(face.field, shown, 1), show)
            .unwrap();
        settle(&mut app, &wake);
        assert_eq!(app.host.field_text(face.field.node), value);
        if value == "7\t\n3\t4\n" {
            assert_eq!(app.host.text("value-A1").as_deref(), Some("7"));
            assert!(app.host.find("B1").is_some());
            assert!(app.host.text("value-B1").is_none());
            click(&mut app, "undo");
            settle(&mut app, &wake);
        } else {
            assert_eq!(app.host.focus(), Some(face.field.node), "{value:?}");
        }
        assert_eq!(app.host.text("value-A1").as_deref(), Some("1"), "{value:?}");
        assert_eq!(app.host.text("value-B1").as_deref(), Some("2"));
    }
}

fn extend_to(app: &mut Display<Table>, address: &str) {
    let [down, Input::Up(x, y)] = pointer(app, address) else {
        unreachable!()
    };
    let held = Held {
        shift: true,
        ..Held::default()
    };
    for input in [down, Input::MouseUp(x, y, held)] {
        app.dispatch(input, |frame, _| Ok(frame)).unwrap();
    }
}

#[test]
fn seeded_selection_summarizes_values_without_writing_a_formula() {
    let mut app = open("Price\tItem\n0.1\tTea\n=A2*2\t\n0\tCake\n\t=1/0");
    let summary = |app: &Display<Table>| app.host.text("selection-summary");
    assert_eq!(summary(&app), None);
    click(&mut app, "column-A");
    assert_eq!(
        summary(&app).as_deref(),
        Some("Sum 0.3 · Avg 0.1 · 3 numbers")
    );
    click(&mut app, "toggle");
    assert_eq!(
        summary(&app).as_deref(),
        Some("Sum 0.3 · Avg 0.1 · 3 numbers")
    );
    click(&mut app, "all");
    assert_eq!(
        summary(&app).as_deref(),
        Some("10 cells selected · 1 error")
    );
    click(&mut app, "B3");
    extend_to(&mut app, "B1");
    assert_eq!(summary(&app).as_deref(), Some("3 cells selected"));
    key(&mut app, "Escape", false);
    assert_eq!(summary(&app), None);
    assert_eq!(app.host.title(), Some("Sheet"));
    assert_eq!(app.host.unanswered(), 0);

    let mut fractions = open("=1/3\t1\t2");
    click(&mut fractions, "C1");
    extend_to(&mut fractions, "A1");
    assert_eq!(
        summary(&fractions).as_deref(),
        Some("Sum 3.3333 · Avg 1.1111 · 3 numbers")
    );
    let mut large = open(&format!(
        "1{}\t1{}\t=A1*B1\t=C1",
        "0".repeat(200),
        "0".repeat(108)
    ));
    click(&mut large, "C1");
    extend_to(&mut large, "D1");
    assert_eq!(
        summary(&large).as_deref(),
        Some("2 cells selected · Sum out of range")
    );

    let mut tall = open(&"2\n".repeat(1024));
    click(&mut tall, "column-A");
    assert_eq!(
        summary(&tall).as_deref(),
        Some("Sum 2048 · Avg 2 · 1024 numbers")
    );
}

#[test]
fn seeded_shift_click_and_arrows_keep_the_same_corner_and_copy_in_reading_order() {
    let mut app = open("Tea\t3\t=B1*2\nCoffee\t\t=C1+1\nSum\t2\t=SUM(C1:C2)");
    let (copy, out) = mpsc::channel();
    app.host
        .on_copy(move |text| copy.send(text.to_owned()).unwrap());
    click(&mut app, "C2");
    extend_to(&mut app, "B1");
    assert_eq!(app.host.text("range").as_deref(), Some("B1:C2"));
    assert_eq!(app.host.text("address").as_deref(), Some("B1"));
    assert_eq!(app.host.focus(), app.host.find("selection"));
    click(&mut app, "copy");
    assert_eq!(out.try_recv().unwrap(), "3\t6\n\t7");
    extend_to(&mut app, "A3");
    assert_eq!(app.host.text("range").as_deref(), Some("A2:C3"));
    key(&mut app, "ArrowUp", true);
    assert_eq!(app.host.text("range").as_deref(), Some("A2:C2"));
    extend_to(&mut app, "C2");
    assert!(app.host.find("range").is_none());
    click(&mut app, "A1");
    extend_to(&mut app, "B3");
    assert_eq!(app.host.text("range").as_deref(), Some("A1:B3"));
    key(&mut app, "Escape", false);
    assert!(app.host.find("range").is_none());
    assert_eq!(app.host.text("address").as_deref(), Some("B3"));
}

#[test]
fn seeded_go_to_reveals_an_offscreen_range_without_redirecting_the_draft() {
    let mut app = open(&"1\t2\t3\t4\t5\t6\n".repeat(1024));
    let (draft, frame) = app.input_face().unwrap();
    let mut doc = Document::new(draft.field, frame, "").unwrap();
    let edit = doc.replace(0..0, "For A1").unwrap().unwrap();
    let show = |f, _| Ok(f);
    app.deliver(app.targets().edit(edit), show).unwrap();
    key(&mut app, "f", false);
    let (find, frame) = app.input_face_at(1).unwrap();
    let mut query = Document::new(find.field, frame, "").unwrap();
    let mut type_address = |app: &mut Display<Table>, value| {
        let edit = query.replace(0..query.units(), value).unwrap().unwrap();
        app.deliver(app.targets().edit(edit), show).unwrap();
    };
    for value in ["F0", "A01", "A1.5", "F1025", "A2:G2", ":F1", "A1:B2:C3"] {
        type_address(&mut app, value);
        click(&mut app, "go-to");
        assert_eq!(app.host.text("address").as_deref(), Some("A1"), "{value}");
    }
    type_address(&mut app, "B2");
    let [down, up] = pointer(&app, "go-to");
    app.dispatch(down, show).unwrap();
    type_address(&mut app, "f1022:F1023");
    app.dispatch(up, show).unwrap();
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    key(&mut app, "f", false);
    app.deliver(app.targets().field_tab(find.field, false), show)
        .unwrap();
    assert_eq!(app.host.focus(), app.host.find("go-to"));
    key(&mut app, "Enter", false);
    assert_eq!(app.host.text("range").as_deref(), Some("F1022:F1023"));
    assert!(app.host.find("F1023").is_some());
    assert!(app.host.find("apply").is_none());
    extend_to(&mut app, "E1021");
    assert_eq!(app.host.text("range").as_deref(), Some("E1021:F1022"));
    key(&mut app, "ArrowRight", true);
    key(&mut app, "ArrowDown", true);
    assert!(app.host.find("range").is_none());
    assert!(app.host.find("apply").is_none());
    key(&mut app, "Escape", false);
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    assert_eq!(app.host.field_text(draft.field.node), "For A1");
}

#[test]
fn seeded_go_to_keeps_cell_names_searchable_as_text() {
    let mut app =
        open("L2\t2\t3\t4\t5\t6\t7\t8\t9\t10\t11\t12\n1\t2\t3\t4\t5\t6\t7\t8\t9\t10\t11\t12");
    search(&mut app, "L2");
    at(&app, "A1", "1 of 1");
    click(&mut app, "go-to");
    at(&app, "L2", "Values");
    key(&mut app, "Escape", false);
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
}

fn search(app: &mut Display<Table>, text: &str) {
    key(app, "f", false);
    let (find, frame) = app.input_face_at(1).expect("independent Find input");
    assert_eq!(app.host.focus(), Some(find.field.node));
    let mut query = Document::new(find.field, frame, "").unwrap();
    let edit = query.replace(0..0, text).unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    assert_eq!(app.host.unanswered(), 0);
    app.deliver(app.targets().submit(find.field, frame, 1), |f, _| Ok(f))
        .unwrap();
}

fn at(app: &Display<Table>, cell: &str, count: &str) {
    assert_eq!(app.host.text("address").as_deref(), Some(cell));
    assert_eq!(app.host.text("matches").as_deref(), Some(count));
    let shown = app.host.presented().unwrap();
    let node = app.host.find(cell).unwrap();
    let rect = shown.controls.iter().find(|c| c.node == node).unwrap();
    assert_eq!(rect.rect.intersect(rect.clip), rect.rect);
    assert_eq!(app.host.focus(), app.host.find("selection"));
}

#[test]
fn seeded_sum_requires_a_new_press_to_grow_the_table() {
    let (mut app, rx) = open_with_wake("1\n2\n\n");
    click(&mut app, "A1");
    key(&mut app, "ArrowDown", true);
    let [down, up] = pointer(&app, "sum");
    app.dispatch(down, |f, _| Ok(f)).unwrap();
    key(&mut app, "ArrowDown", true);
    assert_eq!(app.host.text("range").as_deref(), Some("A1:A3"));
    app.dispatch(up, |f, _| Ok(f)).unwrap();
    settle(&mut app, &rx);
    assert_eq!(app.host.title(), Some("Sheet"));
}

#[test]
fn seeded_append_extends_the_table_once_and_reopens_with_the_new_dimensions() {
    for (button, target, edge, saved) in [
        ("add-row", "B3", "B2", "2\t=A1+1\n4\t\n\t"),
        ("add-column", "C2", "B2", "2\t=A1+1\t\n4\t\t"),
    ] {
        let source = "2\t=A1+1\n4\t";
        let (mut app, rx) = open_with_wake(source);
        click(&mut app, "B2");
        key(&mut app, "Tab", false);
        key(&mut app, "Tab", false);
        if button == "add-column" {
            key(&mut app, "Tab", false);
        }
        assert_eq!(app.host.focus(), Some(app.host.find(button).unwrap()));
        key(&mut app, "Enter", false);
        settle(&mut app, &rx);
        at(&app, target, "Values");
        assert_eq!(app.host.title(), Some("Sheet — Unsaved changes"));
        assert_eq!(export(&mut app), saved);
        click(&mut app, "undo");
        settle(&mut app, &rx);
        at(&app, edge, "Values");
        assert_eq!(export(&mut app), source);
        click(&mut app, "redo");
        settle(&mut app, &rx);
        assert_eq!(export(&mut app), saved);
        let mut reopened = open(saved);
        assert!(reopened.host.find(target).is_some());
        assert_eq!(reopened.host.text("value-B1").as_deref(), Some("3"));
        assert_eq!(export(&mut reopened), saved);
    }
}

#[test]
fn seeded_append_reveals_the_far_edge_and_stops_at_each_limit() {
    for (source, button, cell) in [
        ("7\n".repeat(4095), "add-row", "A4096"),
        ("7\t".repeat(24) + "7", "add-column", "Z1"),
    ] {
        let (mut app, rx) = open_with_wake(&source);
        click(&mut app, button);
        settle(&mut app, &rx);
        if let Some(deadline) = app.host.deadline() {
            app.host.wake(deadline).unwrap();
            app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        }
        at(&app, cell, "Values");
        assert!(app.host.find(button).is_none());
        let saved = export(&mut app);
        assert_eq!(saved, source + if cell == "A4096" { "\n" } else { "\t" });
        assert!(open(&saved).host.find(button).is_none());
    }
    let full = open(&("7\t".repeat(11) + "7\n").repeat(512));
    assert!(full.host.find("add-row").is_none());
    assert!(full.host.find("add-column").is_none());
}

#[test]
fn seeded_append_never_redirects_a_press_or_a_draft() {
    let (mut app, rx) = open_with_wake("1\t2");
    click(&mut app, "A1");
    let [down, up] = pointer(&app, "add-row");
    app.dispatch(down, |f, _| Ok(f)).unwrap();
    key(&mut app, "ArrowRight", false);
    app.dispatch(up, |f, _| Ok(f)).unwrap();
    settle(&mut app, &rx);
    assert_eq!(app.host.text("address").as_deref(), Some("B1"));
    assert_eq!(app.host.title(), Some("Sheet"));
    let (face, shown) = app.input_face().unwrap();
    let mut doc = Document::new(face.field, shown, "").unwrap();
    let edit = doc.replace(0..0, "2").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("add-column").is_none());
    assert!(app.host.find("add-row").is_none());
}

#[test]
fn seeded_total_reveals_an_added_edge_and_respects_all_three_limits() {
    for (data, header, target, sum) in [
        ("2\n".repeat(4095), "column-A", "A4096", "8190"),
        ("2\t".repeat(24) + "2", "row-1", "Z1", "50"),
    ] {
        let (mut app, rx) = open_with_wake(&data);
        click(&mut app, header);
        click(&mut app, "sum");
        settle(&mut app, &rx);
        if let Some(deadline) = app.host.deadline() {
            app.host.wake(deadline).unwrap();
            app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        }
        assert!(app.host.deadline().is_none());
        at(&app, target, "Values");
        assert_eq!(app.host.text("result").as_deref(), Some(sum));
    }

    for (data, header) in [
        ("2\n".repeat(4096), "column-A"),
        ("2\t".repeat(25) + "2", "row-1"),
        (("2\t".repeat(11) + "2\n").repeat(512), "column-A"),
    ] {
        let mut app = open(&data);
        click(&mut app, header);
        assert!(app.host.find("sum").is_none());
    }
}

#[test]
fn seeded_tall_table_finds_a_total_beyond_three_digit_rows() {
    let mut text = "1\t2\t3\t4\t5\t6\n".repeat(1023);
    text.push_str("1\t2\t3\t4\t5\t=SUM(A1:A1024)");
    let mut app = open(&text);
    assert!(
        app.host.find("grid").is_some(),
        "{:?}",
        app.host.text("error")
    );
    search(&mut app, "1024");
    at(&app, "F1024", "1 of 1");
    assert_eq!(app.host.text("value-F1024").as_deref(), Some("1024"));
    assert!(app.host.find("row-1024").is_some());
    assert!(app.host.find("row-1").is_none());
    assert_eq!(export(&mut app), text);
}

#[test]
fn seeded_find_errors_skips_literal_labels_and_returns_to_the_draft() {
    let mut rows = vec![vec![""; 12]; 512];
    rows[0][1] = "#DIV/0!";
    rows[1][0] = "=IF(0,1/0,7)";
    rows[510][11] = "=1/0";
    rows[511][1] = "=L511";
    let text = rows
        .iter()
        .map(|row| row.join("\t"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut app = open(&text);
    assert_eq!(app.host.text("matches").as_deref(), Some("2 errors"));
    let (draft, frame) = app.input_face().unwrap();
    let mut doc = Document::new(draft.field, frame, "").unwrap();
    let edit = doc.replace(0..0, "Keep me").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    key(&mut app, "F3", false);
    at(&app, "L511", "Error 1 of 2");
    assert!(app.host.find("apply").is_none());
    key(&mut app, "F5", false);
    key(&mut app, "F3", true);
    at(&app, "B512", "Error 2 of 2");
    click(&mut app, "next-match");
    at(&app, "L511", "Error 1 of 2");
    key(&mut app, "Escape", false);
    at(&app, "A1", "2 errors");
    assert_eq!(app.host.field_text(draft.field.node), "Keep me");
    search(&mut app, "#DIV/0!");
    at(&app, "B1", "1 of 1");
}

#[test]
fn seeded_find_errors_refreshes_after_recalculation_and_undo() {
    let (mut app, wake) = open_with_wake("=Z1\n2\n3\n=1/0\n=A4");
    click(&mut app, "previous-match");
    at(&app, "A5", "Error 3 of 3");
    key(&mut app, "ArrowUp", false);
    click(&mut app, "clear-cells");
    settle(&mut app, &wake);
    assert_eq!(app.host.text("matches").as_deref(), Some("1 error"));
    key(&mut app, "F3", false);
    at(&app, "A1", "Error 1 of 1");
    click(&mut app, "undo");
    settle(&mut app, &wake);
    key(&mut app, "F3", true);
    at(&app, "A5", "Error 3 of 3");
}

#[test]
fn seeded_find_reveals_both_axes_wraps_and_returns_to_the_draft() {
    let mut rows = vec![vec![""; 12]; 512];
    rows[510][11] = "Joanna";
    rows[511][1] = "ANN";
    rows[511][5] = "Annette";
    let text = rows
        .iter()
        .map(|r| r.join("\t"))
        .collect::<Vec<_>>()
        .join("\n");
    let (mut app, wake) = open_with_wake(&text);
    let (draft, frame) = app.input_face().unwrap();
    let mut doc = Document::new(draft.field, frame, "").unwrap();
    let edit = doc.replace(0..0, "Keep 🦊").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    search(&mut app, "aNn");
    at(&app, "L511", "1 of 3");
    key(&mut app, "F3", true);
    at(&app, "F512", "3 of 3");
    click(&mut app, "next-match");
    at(&app, "L511", "1 of 3");
    key(&mut app, "F3", false);
    at(&app, "B512", "2 of 3");
    click(&mut app, "previous-match");
    at(&app, "L511", "1 of 3");
    assert!(app.host.find("apply").is_none());
    key(&mut app, "Escape", false);
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    assert_eq!(app.host.field_text(draft.field.node), "Keep 🦊");
    click(&mut app, "apply");
    settle(&mut app, &wake);
    assert_eq!(app.host.text("value-A1").as_deref(), Some("Keep 🦊"));
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    assert!(app.dispatch(Input::Close, |f, _| Ok(f)).unwrap());
    assert!(app.host.find("keep").is_some());
}

#[test]
fn seeded_miss_keeps_focus_and_does_not_dirty_the_sheet() {
    let mut app = open("Tea\tCoffee");
    search(&mut app, "juice");
    assert_eq!(app.host.text("matches").as_deref(), Some("No matches"));
    assert_eq!(app.host.focus(), app.host.find("find"));
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    assert!(!app.dispatch(Input::Close, |f, _| Ok(f)).unwrap());
}

#[test]
fn seeded_search_refreshes_after_recalculation_and_formula_view_changes() {
    let (mut app, wake) = open_with_wake("2\t=A1*3");
    search(&mut app, "6");
    at(&app, "B1", "1 of 1");
    key(&mut app, "Escape", false);
    key(&mut app, "F5", false);
    assert_eq!(app.host.text("matches").as_deref(), Some("Formulas"));
    key(&mut app, "F3", false);
    assert_eq!(app.host.text("matches").as_deref(), Some("No matches"));
    click(&mut app, "toggle");
    click(&mut app, "next-match");
    at(&app, "B1", "1 of 1");
    click(&mut app, "return-cell");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = Document::new(face.field, frame, "").unwrap();
    let edit = draft.replace(0..0, "4").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    assert_eq!(app.host.text("matches").as_deref(), Some("Values"));
    settle(&mut app, &wake);
    key(&mut app, "F3", false);
    assert_eq!(app.host.text("matches").as_deref(), Some("No matches"));
    click(&mut app, "undo");
    settle(&mut app, &wake);
    click(&mut app, "next-match");
    at(&app, "B1", "1 of 1");
    key(&mut app, "ArrowLeft", false);
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    assert_eq!(app.host.text("matches").as_deref(), Some("1 match"));
}

#[test]
fn seeded_find_from_the_draft_and_escape_from_a_miss() {
    let mut app = open("Tea\tCake");
    let targets = app.targets();
    let (draft, shown) = app.input_face().unwrap();
    let find = app.input_face_at(1).unwrap().0;
    let show = |f, _| Ok(f);
    let mut doc = Document::new(draft.field, shown, "").unwrap();
    app.deliver(targets.field_focus(draft.field, true), show)
        .unwrap();
    let edit = doc.replace(0..0, "Keep me").unwrap().unwrap();
    app.deliver(targets.edit(edit), show).unwrap();
    let ctrl = Held {
        control: true,
        ..Default::default()
    };
    let plain = Held::default();
    for (key, held) in [
        ("f", plain),
        ("c", ctrl),
        ("Escape", ctrl),
        ("F3", ctrl),
        ("f", Held { alt: true, ..ctrl }),
        ("f", Held { meta: true, ..ctrl }),
        (
            "f",
            Held {
                shift: true,
                ..ctrl
            },
        ),
    ] {
        assert!(targets
            .field_shortcut(draft.field, key, held, false)
            .is_none());
    }
    assert!(targets
        .field_shortcut(draft.field, "f", ctrl, true)
        .is_none());
    let delayed = targets
        .field_shortcut(draft.field, "Escape", plain, false)
        .unwrap();
    app.deliver(
        targets
            .field_shortcut(draft.field, "f", ctrl, false)
            .unwrap(),
        show,
    )
    .unwrap();
    app.deliver(delayed, show).unwrap();
    assert_eq!(app.host.focus(), Some(find.field.node));
    let mut query = Document::new(find.field, shown, "").unwrap();
    let edit = query.replace(0..0, "cup").unwrap().unwrap();
    app.deliver(targets.edit(edit), show).unwrap();
    app.deliver(targets.submit(find.field, shown, 1), show)
        .unwrap();
    assert_eq!(app.host.focus(), Some(find.field.node));
    app.deliver(
        targets
            .field_shortcut(find.field, "Escape", plain, false)
            .unwrap(),
        show,
    )
    .unwrap();
    assert_eq!(app.host.focus(), app.host.find("selection"));
    assert_eq!(app.host.field_text(draft.field.node), "Keep me");
    assert_eq!(app.host.field_text(find.field.node), "cup");
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));

    app.deliver(targets.field_focus(find.field, true), show)
        .unwrap();
    let edit = query.replace(0..3, "a").unwrap().unwrap();
    app.deliver(targets.edit(edit), show).unwrap();
    let shift = Held {
        shift: true,
        ..plain
    };
    app.deliver(targets.find_again(find.field, shown, 2, true), show)
        .unwrap();
    assert_eq!(app.host.focus(), Some(find.field.node));
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    let previous = targets
        .field_shortcut(find.field, "F3", shift, false)
        .unwrap();
    app.deliver(previous, show).unwrap();
    at(&app, "B1", "2 of 2");
    app.deliver(targets.field_focus(draft.field, true), show)
        .unwrap();
    let next = targets
        .field_shortcut(draft.field, "F3", plain, false)
        .unwrap();
    app.deliver(next, show).unwrap();
    at(&app, "A1", "1 of 2");
}

#[test]
fn seeded_column_totals_share_one_edit_and_require_every_destination() {
    let data = "Day\tSales\tCosts\nMon\t12\t5\nTue\t9\t4";
    for last in ["", "\nTotal\t\t", "\nTotal\t\t0", "\nTotal\t=1-1\t"] {
        let source = format!("{data}{last}");
        let (mut app, rx) = open_with_wake(&source);
        click(&mut app, "C3");
        key(&mut app, "ArrowUp", true);
        key(&mut app, "ArrowLeft", true);
        assert_eq!(app.host.text("range").as_deref(), Some("B2:C3"));
        if last.ends_with('0') || last.contains('=') {
            assert!(app.host.find("sum").is_none());
            assert_eq!(export(&mut app), source);
            continue;
        }
        click(&mut app, "sum");
        settle(&mut app, &rx);
        at(&app, "B4", "Values");
        assert_eq!(app.host.text("value-B4").as_deref(), Some("21"));
        assert_eq!(app.host.text("value-C4").as_deref(), Some("9"));
        let label = if last.is_empty() { "" } else { "Total" };
        let expected = format!("{data}\n{label}\t=SUM(B2:B3)\t=SUM(C2:C3)");
        assert_eq!(export(&mut app), expected);
        click(&mut app, "undo");
        settle(&mut app, &rx);
        assert_eq!(export(&mut app), source);
        click(&mut app, "redo");
        settle(&mut app, &rx);
        assert_eq!(export(&mut app), expected);
    }
}

#[test]
fn seeded_column_totals_reach_offscreen_columns_but_skip_single_cells() {
    let mut single = open("2");
    click(&mut single, "column-A");
    assert!(single.host.find("sum").is_none());

    let row = "2\t".repeat(25) + "2";
    let (mut app, rx) = open_with_wake(&format!("{row}\n{row}"));
    click(&mut app, "all");
    assert!(app.host.find("Z2").is_none());
    click(&mut app, "sum");
    settle(&mut app, &rx);
    at(&app, "A3", "Values");
    let formulas = ('A'..='Z')
        .map(|c| format!("=SUM({c}1:{c}2)"))
        .collect::<Vec<_>>();
    assert_eq!(
        export(&mut app).lines().last().unwrap(),
        formulas.join("\t")
    );
}

#[test]
fn seeded_headings_follow_the_first_row_past_the_viewport() {
    let text = "Date\tSite\tLights\tHeat\t\t=A2+2\t売上\n".to_owned()
        + &"3\tSouth\t12\t18\t23\t53\t67\n".repeat(119);
    let (mut app, wake) = open_with_wake(text.trim_end());
    let (face, frame) = app.input_face().unwrap();
    let mut draft = Document::new(face.field, frame, "").unwrap();
    let edit = draft.replace(0..0, "Day").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &wake);
    key(&mut app, "End", true);
    assert!(app.host.find("F1").is_none());
    assert!(app.host.find("headings").is_some(), "no titles offscreen");
    click(&mut app, "headings");
    assert_eq!(app.host.text("label-E").as_deref(), Some("E"));
    assert_eq!(app.host.text("label-F").as_deref(), Some("F · 5"));
    assert_eq!(app.host.text("label-G").as_deref(), Some("G · 売上"));
    click(&mut app, "width");
    click(&mut app, "toggle");
    assert_eq!(app.host.text("label-F").as_deref(), Some("F · 5"));
    assert_eq!(app.host.text("range").as_deref(), Some("A1:G120"));
    assert!(app.host.find("G120").is_some());
    assert_eq!(app.host.field_text(face.field.node), "Day");
    assert_eq!(app.host.unanswered(), 0);
    key(&mut app, "Home", false);
    assert_eq!(app.host.text("label-A").as_deref(), Some("A · Day"));
    click(&mut app, "undo");
    settle(&mut app, &wake);
    assert_eq!(app.host.text("label-A").as_deref(), Some("A · Date"));
    click(&mut app, "headings");
    assert_eq!(app.host.text("label-A").as_deref(), Some("A"));
}

#[test]
fn seeded_six_rows_fit_without_scrolling_or_reducing_hit_targets() {
    let mut app = open(include_str!("../../../../apps/sheet/Expenses.tsv"));
    let show = |f, _| Ok(f);
    for dpi in [96, 120, 144, 192] {
        let scale = |n| n * dpi as i32 / 96;
        app.dispatch(Input::Resize((640 * dpi / 96, 480 * dpi / 96), dpi), show)
            .unwrap();
        let y = |app: &Display<Table>, id| {
            let node = app.host.find(id).expect(id);
            let frame = app.host.presented().unwrap();
            let rect = frame.controls.iter().find(|b| b.node == node).unwrap().rect;
            assert!(rect.h >= 34);
            rect.y
        };
        let top = y(&app, "A1");
        app.dispatch(Input::Stroke("End", Held::default(), false), show)
            .unwrap();
        assert_eq!(app.host.text("address").as_deref(), Some("F6"));
        assert_eq!(y(&app, "A1"), top, "the first row moved at {dpi} DPI");
        let x = scale(80);
        let bottom = scale(y(&app, "A6") + 31);
        for event in [Input::Down(x, bottom), Input::Up(x, bottom)] {
            app.dispatch(event, show).unwrap();
        }
        assert_eq!(app.host.text("address").as_deref(), Some("A6"));
        app.dispatch(Input::Stroke("Home", Held::default(), false), show)
            .unwrap();
    }
}

#[test]
fn seeded_grid_tracks_logical_width_and_keeps_the_active_column() {
    let row = "1\t2\t3\t4\t5\t6\t7\t8\t9\t10\t11\t=K1+1";
    let mut app = open(&vec![row; 512].join("\n"));
    let resize = |app: &mut Display<Table>, width: u32, dpi: u32| {
        let size = (width * dpi / 96, 480 * dpi / 96);
        app.dispatch(Input::Resize(size, dpi), |f, _| Ok(f))
            .unwrap();
        assert_eq!(app.host.unanswered(), 0);
    };
    key(&mut app, "End", true);
    assert_eq!(app.host.text("columns").as_deref(), Some("G–L"));
    for dpi in [96, 120, 144, 192] {
        resize(&mut app, 1200, dpi);
        assert!(
            app.host.find("columns").is_none(),
            "all 12 fit at {dpi} DPI"
        );
        for id in ["column-A", "column-L", "A512", "L512"] {
            app.host.find(id).expect(id);
        }
        assert_eq!(app.host.text("value-L512").as_deref(), Some("12"));
        assert!(app.host.find("A1").is_none());
        resize(&mut app, 640, dpi);
        assert_eq!(app.host.text("columns").as_deref(), Some("G–L"));
        assert_eq!(app.host.text("range").as_deref(), Some("A1:L512"));
    }
    resize(&mut app, 1200, 96);
    click(&mut app, "width");
    assert_eq!(app.host.text("columns").as_deref(), Some("G–L"));
    resize(&mut app, 640, 96);
    assert_eq!(app.host.text("columns").as_deref(), Some("J–L"));
    click(&mut app, "width");
    resize(&mut app, 1200, 96);
    click(&mut app, "J512");
    resize(&mut app, 640, 96);
    assert!(app.host.find("J512").is_some());
    assert_eq!(app.host.text("address").as_deref(), Some("J512"));
    key(&mut app, "ArrowRight", false);
    assert_eq!(app.host.text("address").as_deref(), Some("K512"));
}

#[test]
fn seeded_paging_keeps_the_column_and_extends_by_the_visible_rows() {
    let mut app = open(&"x\ty\tz\n".repeat(60));
    let address = |app: &Display<Table>, cell: &str| {
        assert_eq!(app.host.text("address").as_deref(), Some(cell));
        let node = app.host.find(cell).expect(cell);
        let frame = app.host.presented().unwrap();
        let rect = frame.controls.iter().find(|b| b.node == node).unwrap().rect;
        assert!(rect.h >= 34, "{cell} clipped");
        let first = app.host.find("column-B").unwrap();
        let header = frame
            .controls
            .iter()
            .find(|b| b.node == first)
            .unwrap()
            .rect;
        assert_eq!(
            (rect.y - header.y - header.h - 1) % 35,
            0,
            "{cell} split a row"
        );
        assert_eq!(app.host.unanswered(), 0);
    };
    for dpi in [96, 120, 144, 192] {
        let resize = |app: &mut Display<Table>, height: u32| {
            let size = (640 * dpi / 96, height * dpi / 96);
            app.dispatch(Input::Resize(size, dpi), |f, _| Ok(f))
                .unwrap();
        };
        resize(&mut app, 480);
        for stroke in ["Home", "ArrowRight", "ArrowDown", "ArrowDown"] {
            key(&mut app, stroke, false);
        }
        address(&app, "B3");
        let ctrl = Held {
            control: true,
            ..Held::default()
        };
        app.dispatch(Input::Stroke("PageDown", ctrl, false), |f, _| Ok(f))
            .unwrap();
        address(&app, "B3");
        key(&mut app, "PageDown", false);
        address(&app, "B8");
        key(&mut app, "PageDown", true);
        address(&app, "B13");
        assert_eq!(app.host.text("range").as_deref(), Some("B8:B13"));
        resize(&mut app, 760);
        key(&mut app, "PageDown", true);
        address(&app, "B26");
        assert_eq!(app.host.text("range").as_deref(), Some("B8:B26"));
        key(&mut app, "PageUp", false);
        address(&app, "B13");
        assert!(app.host.find("range").is_none());
        key(&mut app, "PageUp", false);
        address(&app, "B1");
        key(&mut app, "End", false);
        key(&mut app, "PageDown", false);
        address(&app, "C60");
    }
}
