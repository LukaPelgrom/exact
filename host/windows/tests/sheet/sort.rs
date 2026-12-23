use super::*;

fn extend(app: &mut Display<Table>, key: &'static str) {
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke(key, shift, false), |f, _| Ok(f))
        .unwrap();
}

#[test]
fn seeded_sort_keeps_sum_in_place_when_both_commands_are_available() {
    let position = |table: &str| {
        let mut app = open(table);
        extend(&mut app, "ArrowDown");
        let [Input::Down(x, y), _] = pointer(&app, "sum") else {
            unreachable!()
        };
        (x, y)
    };
    assert_eq!(position("8\t2\n1\t3\n\t4"), position("8\t2\n1\t3\n\t=4"));
}

#[test]
fn seeded_sort_moves_whole_records_and_preserves_ties_and_spelling() {
    let heading = "Name\tPrice\tC\tD\tE\tF\tCode";
    let records = [
        "Oak\t9007199254740993\t\t\t\t\t01",
        "Ash\t02.0\t\t\t\t\t02",
        "Elm\t\t\t\t\t\t03",
        "Pine\t+2\t\t\t\t\t04",
        "Palm\t9007199254740992\t\t\t\t\t05",
    ];
    let table = |order: [usize; 5]| format!("{heading}\n{}", order.map(|i| records[i]).join("\n"));
    let original = table([0, 1, 2, 3, 4]);
    let (mut app, rx) = open_with_wake(&original);
    click(&mut app, "B2");
    for _ in 0..4 {
        app.dispatch(
            Input::Stroke("ArrowDown", Held::default(), false),
            |f, _| Ok(f),
        )
        .unwrap();
    }
    for _ in 0..4 {
        extend(&mut app, "ArrowUp");
    }
    assert_eq!(app.host.text("range").as_deref(), Some("B2:B6"));
    assert!(app.host.find("sort").is_some(), "offer whole-row sort");
    click(&mut app, "sort");
    settle(&mut app, &rx);
    assert_eq!(
        app.host.text("sort-target").as_deref(),
        Some("Sort A2:G6 by B")
    );
    assert_eq!(app.host.title(), Some("Sheet"));
    click(&mut app, "ascending");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), table([1, 3, 4, 0, 2]));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), original);
    click(&mut app, "redo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), table([1, 3, 4, 0, 2]));
    click(&mut app, "sort");
    settle(&mut app, &rx);
    assert_eq!(
        app.host.text("sort-last").as_deref(),
        Some("Last · (blank)")
    );
    click(&mut app, "descending");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), table([0, 4, 1, 3, 2]));
}

#[test]
fn seeded_sort_materializes_fills_and_checks_formulas_outside_the_selection() {
    let (mut app, rx) = open_with_wake("3\tBlue\n1\tOld\n2\tRed");
    click(&mut app, "B1");
    extend(&mut app, "ArrowDown");
    click(&mut app, "fill-down");
    settle(&mut app, &rx);
    click(&mut app, "column-A");
    click(&mut app, "sort");
    settle(&mut app, &rx);
    click(&mut app, "ascending");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), "1\tBlue\n2\tRed\n3\tBlue");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), "3\tBlue\n1\tBlue\n2\tRed");
    let mut other = open("3\tBlue\n1\tOld\n2\t=A1");
    extend(&mut other, "ArrowDown");
    assert!(other.host.find("sort").is_none());
}

#[test]
fn seeded_sort_cancels_on_movement_or_typing_and_never_applies_a_draft() {
    let (mut app, rx) = open_with_wake("z\nA\na\n-10.01\n-10.1\n0\n-.5");
    click(&mut app, "column-A");
    click(&mut app, "sort");
    settle(&mut app, &rx);
    let [down, up] = pointer(&app, "ascending");
    let show = |frame, _| Ok(frame);
    app.dispatch(down, show).unwrap();
    extend(&mut app, "ArrowDown");
    app.dispatch(up, show).unwrap();
    assert!(app.host.find("ascending").is_none());
    assert_eq!(app.host.title(), Some("Sheet"));
    click(&mut app, "column-A");
    click(&mut app, "sort");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let edit = draft.replace(0..0, "keep").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), show).unwrap();
    settle(&mut app, &rx);
    assert!(app.host.find("ascending").is_none());
    click(&mut app, "sort");
    settle(&mut app, &rx);
    click(&mut app, "descending");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), "0\n-.5\n-10.01\n-10.1\nz\nA\na");
    assert_eq!(app.host.field_text(face.field.node), "keep");
}

#[test]
fn seeded_sort_reaches_the_last_row_and_keeps_the_next_edit_with_its_address() {
    let rows = |n| format!("{n}\tRow {n}");
    let original = (1..=3072).rev().map(rows).collect::<Vec<_>>().join("\n");
    let (mut app, rx) = open_with_wake(&original);
    click(&mut app, "column-A");
    click(&mut app, "sort");
    settle(&mut app, &rx);
    click(&mut app, "ascending");
    settle(&mut app, &rx);
    let sorted = (1..=3072).map(rows).collect::<Vec<_>>().join("\n");
    assert_eq!(export(&mut app), sorted);
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "clear-cells");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), sorted.trim_end_matches("Row 3072"));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), sorted);
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), original);
}

#[test]
fn seeded_full_height_order_fits_one_edit_and_reopens_whole() {
    let numbers = |n: u32| n.to_string();
    let original = (1..=4096).rev().map(numbers).collect::<Vec<_>>().join("\n");
    let (mut app, rx) = open_with_wake(&original);
    assert!(
        app.host.find("error").is_none(),
        "one column of 4,096 readings fits"
    );
    click(&mut app, "column-A");
    click(&mut app, "sort");
    settle(&mut app, &rx);
    click(&mut app, "ascending");
    settle(&mut app, &rx);
    let sorted = (1..=4096).map(numbers).collect::<Vec<_>>().join("\n");
    let saved = export(&mut app);
    assert_eq!(saved, sorted);
    let mut copy = open(&saved);
    copy.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(copy.host.text("address").as_deref(), Some("A4096"));
    assert_eq!(copy.host.text("result").as_deref(), Some("4096"));
    assert!(copy.host.find("row-1").is_none());
    let focus = copy.host.find("selection").unwrap();
    let frame = copy.host.snapshot();
    assert!(
        frame.item(focus).unwrap().node.width >= 64.,
        "room for A4096 inside the focus outline"
    );
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), original);
}

fn history(edits: &[&str]) -> Plan {
    let source = include_str!("../../../../apps/sheet/app.contract")
        .replace(
            "state revisions: Edit[] = []",
            &format!("state revisions: Edit[] = [{}]", edits.join(",")),
        )
        .replace(
            "state applied = 0",
            &format!("state applied = {}", edits.len()),
        );
    contract::compile(&source).unwrap()
}

#[test]
fn seeded_incomplete_duplicate_and_out_of_range_sort_keys_never_export() {
    for order in ["\u{e000}", "\u{e000}\u{e000}", "\u{e000}\u{e002}", "01"] {
        let edit =
            format!(r#"Edit(row=0, column=0, text="{order}", fill="sort", height=2, width=1)"#);
        let (app, _) = start(
            history(&[&edit]),
            Source {
                text: "2\n1".into(),
                csv: false,
            },
        );
        assert_eq!(
            app.host.text("error").as_deref(),
            Some("Undo the invalid row order.")
        );
        assert!(app.host.find("export").is_none());
    }
}

#[test]
fn seeded_sort_and_fill_keep_all_records_at_the_edit_limit() {
    let mut edits = Vec::new();
    for _ in 0..64 {
        edits.push(r#"Edit(row=0, column=1, text="", fill="down", height=512, width=11)"#);
        edits.push(
            "Edit(row=0, column=0, text=\"\u{e001}\u{e000}\", fill=\"sort\", height=2, width=1)",
        );
    }
    let input = Source {
        text: format!("1{}\n2\n{}", "\tA".repeat(11), "3\n".repeat(510)),
        csv: false,
    };
    let (mut app, rx) = start(history(&edits), input);
    let table = export(&mut app);
    assert!(table.starts_with(&format!("1{}\n2", "\tA".repeat(11))));
    assert!(table.ends_with(&format!("3{}", "\tA".repeat(11))));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert!(export(&mut app).starts_with(&format!("2{}\n1", "\tA".repeat(11))));
}

#[test]
fn seeded_sheet_prompts_keep_the_draft_and_search_fields_in_place() {
    let (mut app, rx) = open_with_wake("B\nA");
    let bounds = |app: &Display<Table>| [0, 1].map(|i| app.input_face_at(i).unwrap().0.area);
    let start = bounds(&app);
    click(&mut app, "column-A");
    click(&mut app, "sort");
    settle(&mut app, &rx);
    let sorting = bounds(&app);
    click(&mut app, "ascending");
    settle(&mut app, &rx);
    assert!(app.dispatch(Input::Close, |f, _| Ok(f)).unwrap());
    assert!(app.host.find("discard").is_some());
    assert_eq!(bounds(&app), start);
    assert_eq!(sorting, start);
    click(&mut app, "keep");
    assert_eq!(bounds(&app), start);
    assert_eq!(export(&mut app), "A\nB");
}
