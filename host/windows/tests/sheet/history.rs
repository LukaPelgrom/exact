use super::*;

#[test]
fn seeded_blank_starts_without_a_path_and_round_trips_all_cells() {
    let args = std::iter::empty;
    assert!(table(args(), || Ok(DocumentChoice::Cancel))
        .unwrap()
        .is_none());
    assert!(table(args(), || Err("Unavailable".into())).is_err());
    let source = table(args(), || Ok(DocumentChoice::New)).unwrap().unwrap();
    assert!(!source.csv);
    let (mut app, wake) = open_snapshot(source);
    assert_eq!(app.host.title(), Some("Sheet"));
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
    let empty = export(&mut app);
    assert_eq!(empty.lines().count(), 20);
    assert!(empty.lines().all(|row| row == "\t\t\t\t\t"));
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "Price\t4\t=B1*3").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &wake);
    assert_eq!(app.host.text("value-C1").as_deref(), Some("12"));
    assert_eq!(app.host.title(), Some("Sheet — Unsaved changes"));
    click(&mut app, "undo");
    settle(&mut app, &wake);
    assert_eq!(export(&mut app), empty);
    assert_eq!(app.host.title(), Some("Sheet"));
    click(&mut app, "redo");
    settle(&mut app, &wake);
    let saved = export(&mut app);
    let mut reopened = open(&saved);
    assert_eq!(reopened.host.text("value-C1").as_deref(), Some("12"));
    assert_eq!(export(&mut reopened), saved);
}

#[test]
fn seeded_blank_preserves_explicit_files_and_checks_the_picked_path_too() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("Trip.CSV");
    std::fs::write(&path, "Day,Cost").unwrap();
    let no_picker = || panic!("unexpected picker");
    let opened = table([path.clone()].into_iter(), no_picker)
        .unwrap()
        .unwrap();
    assert!(opened.csv);
    assert_eq!(opened.text, "Day,Cost");
    assert!(table([path.clone(), path.clone()].into_iter(), no_picker).is_err());
    let pick = || Ok(DocumentChoice::Open(path.clone()));
    assert_eq!(
        table(std::iter::empty(), pick).unwrap().unwrap().text,
        opened.text
    );
    std::fs::remove_file(&path).unwrap();
    assert!(table(std::iter::empty(), pick).is_err());
}

#[test]
fn seeded_hold_copy_during_navigation_or_save_during_an_edit() {
    let (mut app, wake) = open_with_wake("2\t=A1*3");
    let show = |frame, _| Ok(frame);
    let (copy, copied) = mpsc::channel();
    app.host
        .on_copy(move |body| copy.send(body.to_owned()).unwrap());
    for (key, expected) in [("ArrowRight", "6"), ("F5", "=A1*3")] {
        let [down, up] = pointer(&app, "copy");
        app.dispatch(down, show).unwrap();
        app.dispatch(Input::Stroke(key, Held::default(), false), show)
            .unwrap();
        app.dispatch(up, show).unwrap();
        assert!(copied.try_recv().is_err(), "{key}");
        click(&mut app, "copy");
        assert_eq!(copied.try_recv().unwrap(), expected);
    }
    let (save, saved) = mpsc::channel();
    app.host
        .on_text_export(move |_, body| save.send(body.to_owned()).unwrap());
    let [down, up] = pointer(&app, "export");
    app.dispatch(down, show).unwrap();
    app.dispatch(Input::Stroke("Delete", Held::default(), false), show)
        .unwrap();
    settle(&mut app, &wake);
    app.dispatch(up, show).unwrap();
    assert!(saved.try_recv().is_err());
    click(&mut app, "export");
    assert_eq!(saved.try_recv().unwrap(), "2\t");
}

#[test]
fn seeded_fill_translates_four_digit_references_on_both_axes() {
    let mut rows = vec!["\t\t\t"; 1024];
    rows[0] = "=b1000+$B1000+C$1024+$B$1024\t\t\t";
    rows[999] = "\t1\t2\t";
    rows[1000] = "\t4\t8\t";
    rows[1023] = "\t16\t32\t64";
    let (mut app, rx) = open_with_wake(&rows.join("\n"));
    click(&mut app, "B2");
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    for key in ["ArrowUp", "ArrowLeft"] {
        app.dispatch(Input::Stroke(key, shift, false), |f, _| Ok(f))
            .unwrap();
    }
    for command in ["fill-right", "fill-down"] {
        click(&mut app, command);
        settle(&mut app, &rx);
    }
    assert_eq!(app.host.text("value-B2").as_deref(), Some("92"));
    assert_eq!(
        export(&mut app).lines().nth(1),
        Some("=b1001+$B1001+C$1024+$B$1024\t=c1001+$B1001+D$1024+$B$1024\t\t")
    );
}

#[test]
fn seeded_copy_keeps_the_last_blank_when_pasting_a_column() {
    let table = "4\t1\n\t2\n\t3";
    let (mut app, rx) = open_with_wake(table);
    let (send, copied) = mpsc::channel();
    app.host
        .on_copy(move |text| send.send(text.to_owned()).unwrap());
    click(&mut app, "column-A");
    click(&mut app, "copy");
    let text = copied.try_recv().unwrap();
    assert_eq!(text, "4\n\n\n");
    click(&mut app, "column-B");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let change = draft.replace(0..0, &text).unwrap().unwrap();
    app.deliver(app.targets().edit(change), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), "4\t4\n\t\n\t");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), table);
}

#[test]
fn seeded_copy_counts_the_last_blank_at_the_byte_limit() {
    let rows = format!("{}x\n", "茶".repeat(85)).repeat(254);
    for length in [241, 242] {
        let input = format!("{rows}{}\n=1/3\n\n", "x".repeat(length));
        let mut app = open(&input);
        let (send, copied) = mpsc::channel();
        app.host
            .on_copy(move |text| send.send(text.to_owned()).unwrap());
        click(&mut app, "all");
        assert_eq!(app.host.find("copy-limit").is_some(), length == 242);
        click(&mut app, "copy");
        if length == 241 {
            let text = copied.try_recv().unwrap();
            assert_eq!(text.len(), 65536);
            assert!(text.ends_with("\n\n"));
        } else {
            assert!(copied.try_recv().is_err());
        }
        click(&mut app, "toggle");
        click(&mut app, "copy");
        assert_eq!(copied.try_recv().unwrap(), input);
    }
}

#[test]
fn seeded_expand_to_four_digit_rows_checks_the_draft_and_preserves_undo() {
    for data in ["1\n".repeat(1025), "100\n".repeat(1024), "\n".repeat(4096)] {
        let (mut app, rx) = open_with_wake("start\nend");
        let (face, frame) = app.input_face().unwrap();
        let mut field = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
        let change = field.replace(0..0, &data).unwrap().unwrap();
        app.deliver(app.targets().edit(change), |f, _| Ok(f))
            .unwrap();
        if data.starts_with('\n') {
            click(&mut app, "A2");
            assert!(app.host.find("expand").is_none(), "4,097 rows");
            click(&mut app, "A1");
        }
        click(&mut app, "expand");
        settle(&mut app, &rx);
        let expected = if data.ends_with("\n\n") {
            &data
        } else {
            data.trim_end()
        };
        assert_eq!(export(&mut app), expected);
        click(&mut app, "undo");
        settle(&mut app, &rx);
        assert_eq!(export(&mut app), "start\nend");
        assert_eq!(app.host.field_text(face.field.node), data);
    }
}

#[test]
fn seeded_column_paste_keeps_the_last_row_and_one_undo_step() {
    let source = format!("0\t=SUM(A1:A512)\n{}", "0\t\n".repeat(511));
    let (mut app, rx) = open_with_wake(&source);
    click(&mut app, "column-A");
    let (face, shown) = app.input_face().unwrap();
    let mut field = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let values = format!("{}0000002\n", "0000001\n".repeat(511));
    let change = field.replace(0..0, &values).unwrap().unwrap();
    app.deliver(app.targets().edit(change), |f, _| Ok(f))
        .unwrap();
    assert_eq!(app.host.unanswered(), 0);
    assert_eq!(app.host.text("range").as_deref(), Some("A1:A512"));
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-B1").as_deref(), Some("513"));
    click(&mut app, "apply");
    assert_eq!(app.host.unanswered(), 0, "duplicate column paste");
    assert!(export(&mut app).ends_with("0000002\t"));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), source.trim_end_matches('\n'));
    assert_eq!(app.host.field_text(face.field.node), values);
    click(&mut app, "redo");
    settle(&mut app, &rx);
    click(&mut app, "B1");
    click(&mut app, "edit-cell");
    let (_, request) = app.take_replacement().unwrap();
    assert_eq!(request.range, Some([0, 4096]));
    assert_eq!(request.text, "=SUM(A1:A512)");
}

#[test]
fn seeded_large_drafts_check_cells_and_the_applied_prefix_before_recording() {
    let (mut app, rx) = open_with_wake(&"1\n".repeat(16));
    let (face, frame) = app.input_face().unwrap();
    let mut field = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let mut replace = |app: &mut Display<Table>, text: &str| {
        let change = field.replace(0..field.units(), text).unwrap().unwrap();
        app.deliver(app.targets().edit(change), |f, _| Ok(f))
            .unwrap();
        assert_eq!(app.host.unanswered(), 0);
    };
    let full = "🦊".repeat(128);
    for text in [
        format!("1\t{full}x"),
        format!("1\n{full}x"),
        "\t".repeat(4096),
    ] {
        replace(&mut app, &text);
        assert!(app.host.find("paste-limit").is_some());
        assert!(app.host.find("expand").is_none());
        click(&mut app, "apply");
        assert_eq!(app.host.unanswered(), 0);
    }
    for n in 1..=8 {
        let block = format!(
            "{full}\n{}{n}{}",
            "x".repeat(254),
            format!("\n{}", "z".repeat(255)).repeat(14)
        );
        assert_eq!(block.encode_utf16().count(), 4096);
        replace(&mut app, &block);
        click(&mut app, "apply");
        settle(&mut app, &rx);
        assert_eq!(export(&mut app), block);
    }
    let large = vec![full.as_str(); 13].join("\n");
    replace(&mut app, &large);
    assert!(app.host.find("paste-limit").is_some());
    click(&mut app, "apply");
    assert_eq!(app.host.unanswered(), 0);
    replace(&mut app, "2");
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert!(export(&mut app).starts_with("2\n"));
    replace(&mut app, &large);
    click(&mut app, "undo");
    settle(&mut app, &rx);
    click(&mut app, "undo");
    settle(&mut app, &rx);
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert!(export(&mut app).starts_with(&large));
}

#[test]
fn seeded_overlapping_fills_keep_the_last_source_at_the_edit_limit() {
    let mut edits = Vec::new();
    for n in 1..=64 {
        edits.push(format!(
            r#"Edit(row=0, column=0, text="{n}", fill="", height=1, width=1)"#
        ));
        edits.push(
            r#"Edit(row=0, column=0, text="", fill="down", height=512, width=12)"#.to_owned(),
        );
    }
    let app = include_str!("../../../../apps/sheet/app.contract")
        .replace(
            "state revisions: Edit[] = []",
            &format!("state revisions: Edit[] = [{}]", edits.join(",")),
        )
        .replace("state applied = 0", "state applied = 128");
    let input = Source {
        text: format!("0\t=A1*2{}\n{}", "\t".repeat(10), "1\n".repeat(511)),
        csv: false,
    };
    let (mut app, rx) = start(contract::compile(&app).unwrap(), input);
    assert_eq!(app.host.text("value-B2").as_deref(), Some("128"));
    assert!(export(&mut app).ends_with(&format!("64\t=A512*2{}", "\t".repeat(10))));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-B2").as_deref(), Some("126"));
}

#[test]
fn seeded_a_covering_fill_in_the_other_direction_needs_the_previous_edge() {
    let (mut app, rx) = open_with_wake("1\t2\t3\n4\t5\t6");
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    app.dispatch(Input::Stroke("a", ctrl, false), |f, _| Ok(f))
        .unwrap();
    for id in ["fill-down", "fill-right"] {
        click(&mut app, id);
        settle(&mut app, &rx);
    }
    assert_eq!(export(&mut app), "1\t1\t1\n1\t1\t1");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), "1\t2\t3\n1\t2\t3");
}

#[test]
fn seeded_total_can_append_one_row_or_column_and_undo_the_growth() {
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    for (key, target, formula, total, after) in [
        (
            "ArrowDown",
            "A3",
            "=SUM(A1:A2)",
            "7",
            "2\t4\n5\t8\n=SUM(A1:A2)\t",
        ),
        (
            "ArrowRight",
            "C1",
            "=SUM(A1:B1)",
            "6",
            "2\t4\t=SUM(A1:B1)\n5\t8\t",
        ),
    ] {
        let source = "2\t4\n5\t8";
        let (mut app, rx) = open_with_wake(source);
        click(&mut app, "A1");
        app.dispatch(Input::Stroke(key, shift, false), |f, _| Ok(f))
            .unwrap();
        assert!(app.host.find("sum").is_some(), "{target}");
        click(&mut app, "sum");
        settle(&mut app, &rx);
        assert_eq!(app.host.text("address").as_deref(), Some(target));
        assert_eq!(app.host.text("expression").as_deref(), Some(formula));
        assert_eq!(app.host.text("result").as_deref(), Some(total));
        assert_eq!(export(&mut app), after);
        click(&mut app, "undo");
        settle(&mut app, &rx);
        assert_eq!(export(&mut app), source);
        assert!(app.host.find(target).is_none());
        assert_eq!(
            app.host.text("address").as_deref(),
            Some(if key == "ArrowDown" { "A2" } else { "B1" })
        );
        click(&mut app, "redo");
        settle(&mut app, &rx);
        assert_eq!(export(&mut app), after);
        assert_eq!(
            open(after).host.text(&format!("value-{target}")).as_deref(),
            Some(total)
        );
    }
}

#[test]
fn seeded_sum_writes_one_live_formula_only_after_an_explicit_range() {
    let source = "2\t=A1*3\t\n8\t1\t4\n\t5\t=C4\n0\t0\t";
    let (mut app, rx) = open_with_wake(source);
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    let select = |app: &mut Display<Table>, cell, key| {
        click(app, cell);
        app.dispatch(Input::Stroke(key, shift, false), |f, _| Ok(f))
            .unwrap();
    };
    select(&mut app, "A2", "ArrowUp");
    click(&mut app, "sum");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("address").as_deref(), Some("A3"));
    assert_eq!(app.host.text("result").as_deref(), Some("10"));
    assert_eq!(app.host.focus(), app.host.find("selection"));
    assert!(export(&mut app).contains("\n=SUM(A1:A2)\t"));
    select(&mut app, "A1", "ArrowDown");
    assert!(app.host.find("sum").is_none());
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), source);
    select(&mut app, "A1", "ArrowRight");
    click(&mut app, "sum");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("expression").as_deref(), Some("=SUM(A1:B1)"));
    assert_eq!(app.host.text("result").as_deref(), Some("8"));
    click(&mut app, "A1");
    click(&mut app, "clear-cells");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-C1").as_deref(), Some("0"));
    select(&mut app, "C2", "ArrowDown");
    click(&mut app, "sum");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("result").as_deref(), Some("#CYCLE!"));
}

#[test]
fn seeded_sum_does_not_redirect_a_pending_paste() {
    let (mut app, _) = open_with_wake("2\t3\t");
    app.dispatch(
        Input::Stroke(
            "ArrowRight",
            Held {
                shift: true,
                ..Held::default()
            },
            false,
        ),
        |f, _| Ok(f),
    )
    .unwrap();
    let stale = pointer(&app, "sum").map(|input| app.targets().capture(input));
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "4\t5").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("sum").is_none());
    for message in stale {
        app.deliver(message, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(app.host.text("range").as_deref(), Some("A1:B1"));
    assert_eq!(app.host.field_text(face.field.node), "4\t5");
    assert_eq!(app.host.title(), Some("Sheet"));
}

fn counted_rows(text: &str, csv: bool) -> (Display<Table>, mpsc::Receiver<()>) {
    // Show the actual worker row count without changing the shipping UI.
    let plan = include_str!("../../../../apps/sheet/app.contract").replace(
        "text active.address color=",
        "text `${sheet.rows.length}:${active.address}` color=",
    );
    start(
        contract::compile(&plan).unwrap(),
        Source {
            text: text.into(),
            csv,
        },
    )
}

#[test]
fn seeded_unrelated_forward_references_do_not_rebuild_the_table() {
    let source = "1\t=A2\n2\t\n3\t=A4\n=A5*2\t=A5\n5\t6\n7\t=B3+B4";
    let (mut app, rx) = counted_rows(source, false);
    let check = |app: &Display<Table>, reply: &str, sum: &str| {
        assert_eq!(app.host.text("address").as_deref(), Some(reply));
        assert_eq!(app.host.text("value-B1").as_deref(), Some("2"));
        assert_eq!(app.host.text("value-B6").as_deref(), Some(sum));
    };
    click(&mut app, "A6");
    click(&mut app, "clear-cells");
    settle(&mut app, &rx);
    check(&app, "1:A6", "15");
    click(&mut app, "A5");
    for (action, sum) in [("clear-cells", "0"), ("undo", "15"), ("redo", "0")] {
        click(&mut app, action);
        settle(&mut app, &rx);
        check(&app, "4:A5", sum);
    }
    assert_eq!(export(&mut app), source.replace("5\t6\n7", "\t6\n"));
}

#[test]
fn seeded_separate_pairs_keep_the_last_reply_to_two_rows() {
    let source = (1..=2048)
        .map(|i| format!("=A{}\n{i}\n", 2 * i))
        .collect::<String>();
    let (mut app, rx) = counted_rows(&source, false);
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    assert_eq!(app.host.text("value-A4095").as_deref(), Some("2048"));
    click(&mut app, "clear-cells");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("address").as_deref(), Some("2:A4096"));
    assert_eq!(app.host.text("value-A4095").as_deref(), Some("0"));
    assert_eq!(app.host.text("value-A4093").as_deref(), Some("2047"));
}

#[test]
fn seeded_sheet_returns_rows_from_the_first_change_or_forward_reference() {
    let source = "Item,Price,Qty\n\"朝,茶\",4,7\n🦊,6,2\nSum,3,=B2*B3\nEnd,8,9";
    let (mut app, rx) = counted_rows(source, true);
    let check = |app: &Display<Table>, expected: &str| {
        assert_eq!(app.host.text("address").as_deref(), Some(expected));
    };
    check(&app, "5:A1");
    click(&mut app, "B3");
    click(&mut app, "clear-cells");
    settle(&mut app, &rx);
    check(&app, "3:B3");
    assert_eq!(app.host.text("value-C4").as_deref(), Some("0"));
    let cleared = export(&mut app);
    assert_eq!(
        cleared,
        "Item\tPrice\tQty\n朝,茶\t4\t7\n🦊\t\t2\nSum\t3\t=B2*B3\nEnd\t8\t9"
    );
    click(&mut app, "B5");
    click(&mut app, "clear-cells");
    settle(&mut app, &rx);
    check(&app, "1:B5");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    check(&app, "1:B5");
    assert!(app.host.text("count").unwrap().contains("1 formula "));
    assert_eq!(export(&mut app), cleared);
    click(&mut app, "redo");
    settle(&mut app, &rx);
    check(&app, "1:B5");
    assert!(export(&mut app).ends_with("End\t\t9"));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    click(&mut app, "B2");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let change = draft.replace(0..0, "=B5*2").unwrap().unwrap();
    app.deliver(app.targets().edit(change), |f, _| Ok(f))
        .unwrap();
    app.host.press(app.host.find("apply").unwrap()).unwrap();
    if app.host.unanswered() != 0 {
        assert_eq!(app.host.text("value-B2").as_deref(), Some("4"));
    }
    app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    settle(&mut app, &rx);
    check(&app, "5:B2");
    assert_eq!(app.host.text("value-B2").as_deref(), Some("16"));
    click(&mut app, "B5");
    click(&mut app, "clear-cells");
    settle(&mut app, &rx);
    check(&app, "5:B5");
    assert_eq!(app.host.text("value-B2").as_deref(), Some("0"));

    // The first two formulas never read ahead. The third reads a
    // failing cell in row five through a range in the selected IF branch.
    let (mut app, rx) = counted_rows(
        "1\t=A1\n2\t=SUM(A1:A2)\n3\t=IF(B2>2,SUM(A1:A5),0)\n4\t\n=1/0\t=B2*2",
        false,
    );
    assert_eq!(app.host.text("value-B3").as_deref(), Some("#DIV/0!"));
    click(&mut app, "A5");
    for (action, value) in [("clear-cells", "10"), ("undo", "#DIV/0!"), ("redo", "10")] {
        click(&mut app, action);
        settle(&mut app, &rx);
        check(&app, "3:A5");
        assert_eq!(app.host.text("value-B3").as_deref(), Some(value));
        assert_eq!(app.host.text("value-B5").as_deref(), Some("6"));
    }
}

#[test]
fn seeded_last_row_edit_counts_the_retained_utf8_bytes_for_copy_and_export() {
    let row = format!("{}xy{}\n", "茶".repeat(38), "\t".repeat(11));
    let source = format!("{}{}1", row.repeat(511), "\t".repeat(11));
    let (mut app, rx) = open_with_wake(&source);
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let change = draft.replace(0..0, &"茶".repeat(40)).unwrap().unwrap();
    app.deliver(app.targets().edit(change), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("address").as_deref(), Some("L512"));
    click(&mut app, "all");
    assert!(app.host.find("copy-limit").is_some());
    click(&mut app, "toggle");
    assert!(app.host.find("copy-limit").is_some());
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert!(app.host.find("copy-limit").is_none());
    assert_eq!(export(&mut app), source);
}

fn pair(app: &mut Display<Table>, first: &'static str, second: Input) -> bool {
    let targets = app.targets();
    let mut next = Some(targets.capture(second));
    let mut pending = None;
    let event = app
        .sample(
            targets.capture(Input::Stroke(first, Held::default(), false)),
            &mut pending,
            || next.take(),
        )
        .unwrap();
    app.deliver(event, |f, _| Ok(f)).unwrap();
    if let Some(input) = pending.or(next) {
        app.deliver(input, |f, _| Ok(f)).unwrap();
        return false;
    }
    true
}

fn burst(app: &mut Display<Table>, names: &[&'static str]) -> usize {
    let targets = app.targets();
    let mut queue = names
        .iter()
        .map(|name| targets.capture(Input::Stroke(name, Held::default(), false)))
        .collect::<std::collections::VecDeque<_>>();
    let mut pending = None;
    let event = app
        .sample(queue.pop_front().unwrap(), &mut pending, || {
            queue.pop_front()
        })
        .unwrap();
    let count = names.len() - queue.len() - usize::from(pending.is_some());
    app.deliver(event, |f, _| Ok(f)).unwrap();
    for stale in pending.into_iter().chain(queue) {
        app.deliver(stale, |f, _| Ok(f)).unwrap();
    }
    count
}

#[test]
fn seeded_grid_moves_from_launch_match_separate_presses() {
    let right = "ArrowRight";
    let down = "ArrowDown";
    let data = "1\t2\t3\t4\t5\t6\t7\t8\t9\t10\t4\t=K512*2\n".repeat(512);
    let mut app = open(&data);
    let mut separate = open(&data);
    for (keys, end) in [
        ([right, right, right, down], "D2"),
        ([right, right, right, right], "H2"),
        ([down, down, down, down], "H6"),
        ([down, down, "ArrowUp", right], "I7"),
        ([right, right, right, "ArrowLeft"], "K7"),
        ([down; 4], "K11"),
        ([down; 4], "K15"),
        ([down; 4], "K19"),
        ([down; 4], "K23"),
        ([down; 4], "K27"),
        ([down, "ArrowUp", "ArrowUp", "ArrowUp"], "K25"),
    ] {
        assert_eq!(burst(&mut app, &keys), 4);
        for key in keys {
            separate
                .dispatch(Input::Stroke(key, Held::default(), false), |f, _| Ok(f))
                .unwrap();
        }
        assert_eq!(app.host.text("address").as_deref(), Some(end));
        assert_eq!(app.host.focus(), app.host.find("selection"));
        assert!(
            app.host.presented().unwrap().frame.pixels
                == separate.host.presented().unwrap().frame.pixels,
            "different frame at {end}"
        );
    }
    assert_eq!(burst(&mut app, &[down, down, down, down, "Delete"]), 4);
    assert_eq!(app.host.text("address").as_deref(), Some("K29"));
    assert_eq!(burst(&mut app, &[down; 5]), 4);
    assert_eq!(app.host.text("address").as_deref(), Some("K33"));
    for key in ["Enter", "Delete", "Home"] {
        assert_eq!(burst(&mut app, &[down, down, key, down]), 2);
    }
    assert_eq!(app.host.text("address").as_deref(), Some("K39"));
    assert_eq!(app.host.focus(), app.host.find("selection"));
    assert_eq!(app.host.title(), Some("Sheet"));
}

#[test]
fn seeded_grid_stops_when_the_second_move_changes_the_route() {
    let source = include_str!("../../../../apps/sheet/app.contract");
    let target = source.find(r#"testId="selection""#).unwrap();
    let offset = source[..target].rfind('\n').unwrap() + 1;
    let selection = &source[offset..source.find("              if bottom > top:").unwrap()];
    let remounted = selection
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect::<String>();
    for (reason, plan) in [
        ("focus", source.replace(
            "focus(\"selection\")\n      scrollIntoView",
            "focus(c == 2 ? \"draft\" : \"selection\")\n      scrollIntoView",
        )),
        ("remount", source.replace(selection, &format!("              for scope in [activeColumn] key=(scope == 2 ? 1 : 0):\n{remounted}"))),
        ("request", source.replace(
            "      activeRow = r\n",
            "      if c == 2:\n        refresh sheet\n      activeRow = r\n",
        )),
        ("default", source.replace(
            "scrollIntoView(\"grid\", r, block=\"nearest\")\n      preventDefault()",
            "scrollIntoView(\"grid\", r, block=\"nearest\")\n      if c != 2:\n        preventDefault()",
        )),
        ("shortcut", source.replace(
            "        button (showFormulas ?",
            "        if activeColumn == 2:\n          button \"Toggle\" press=toggle aria-keyshortcuts=\"ArrowDown\"\n        button (showFormulas ?",
        )),
    ] {
        assert_ne!(source, plan, "{reason}");
        let (mut app, _) = start(
            contract::compile(&plan).unwrap_or_else(|error| panic!("{reason}: {error:?}")),
            Source {
                text: "1\t2\t3\n4\t5\t6".into(),
                csv: false,
            },
        );
        assert_eq!(burst(&mut app, &["ArrowRight","ArrowRight","ArrowDown"]), 2, "{reason}");
        assert_eq!(app.host.text("address").as_deref(), Some("C1"), "{reason}");
    }
}

#[test]
fn seeded_grid_takes_end_and_left_from_one_frame() {
    let data = "1\t2\t3\t4\t5\t6\t7\t8\t9\t10\t4\t=K512*2\n".repeat(512);
    let mut app = open(&data);
    click(&mut app, "B2");
    assert_eq!(app.host.focus(), app.host.find("selection"));
    for (first, second, address) in [
        ("End", "ArrowLeft", "K512"),
        ("Home", "ArrowRight", "B1"),
        ("ArrowDown", "ArrowDown", "B3"),
        ("End", "ArrowUp", "L511"),
        ("Home", "ArrowDown", "A2"),
    ] {
        assert!(pair(
            &mut app,
            first,
            Input::Stroke(second, Held::default(), false)
        ));
        assert_eq!(app.host.text("address").as_deref(), Some(address));
    }
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    for other in [
        Input::Stroke("ArrowLeft", shift, false),
        Input::Stroke("ArrowLeft", Held::default(), true),
        Input::Stroke("Delete", Held::default(), false),
        Input::Tick,
    ] {
        click(&mut app, "B2");
        assert!(!pair(&mut app, "End", other));
        assert_eq!(app.host.text("address").as_deref(), Some("L512"));
        assert_eq!(app.host.title(), Some("Sheet"));
        app.dispatch(Input::Stroke("Home", Held::default(), false), |f, _| Ok(f))
            .unwrap();
    }
}

#[test]
fn seeded_grid_respects_the_focused_owner_and_other_shortcuts() {
    let source = include_str!("../../../../apps/sheet/app.contract");
    let left = || Input::Stroke("ArrowLeft", Held::default(), false);
    for plan in [
        source.replace(
            "      activeRow = r\n",
            "      refresh sheet\n      activeRow = r\n",
        ),
        source.replace(
            "aria-keyshortcuts=\"F5\"",
            "aria-keyshortcuts=\"ArrowLeft\"",
        ),
        source.replace(
            "focus(\"selection\")\n      scrollIntoView",
            "focus(\"draft\")\n      scrollIntoView",
        ),
    ] {
        assert_ne!(source, plan);
        let (mut app, _) = start(
            contract::compile(&plan).unwrap(),
            Source {
                text: "1\t2\n3\t4".into(),
                csv: false,
            },
        );
        click(&mut app, "A2");
        assert!(!pair(&mut app, "End", left()));
        assert_eq!(app.host.text("address").as_deref(), Some("B2"));
    }
    let mut app = open("1\t2\n3\t4");
    click(&mut app, "draft");
    assert!(!pair(&mut app, "End", left()));
    assert_eq!(app.host.text("address").as_deref(), Some("A1"));
}

#[test]
fn seeded_set_range_needs_a_fresh_press_and_undo_restores_the_fill() {
    let (mut app, rx) = open_with_wake("2\t3\t=SUM(A1:B2)\n7");
    let shift = Held {
        shift: true,
        ..Held::default()
    };
    click(&mut app, "B2");
    for key in ["ArrowLeft", "ArrowUp"] {
        app.dispatch(Input::Stroke(key, shift, false), |f, _| Ok(f))
            .unwrap();
    }
    click(&mut app, "fill-down");
    settle(&mut app, &rx);
    let filled = export(&mut app);
    assert_eq!(app.host.text("value-C1").as_deref(), Some("10"));
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let mut type_value = |app: &mut Display<Table>, text: &str| {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    };
    for invalid in [" =A2", "9\n10", "a\tb", "   "] {
        type_value(&mut app, invalid);
        assert!(app.host.find("set-range").is_none());
    }
    type_value(&mut app, "8");
    click(&mut app, "apply");
    assert_eq!(app.host.unanswered(), 0);
    let [down, up] = pointer(&app, "set-range");
    app.dispatch(down, |f, _| Ok(f)).unwrap();
    type_value(&mut app, "9");
    app.dispatch(up, |f, _| Ok(f)).unwrap();
    assert_eq!(app.host.unanswered(), 0);
    click(&mut app, "set-range");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("range").as_deref(), Some("A1:B2"));
    assert_eq!(app.host.text("value-C1").as_deref(), Some("36"));
    assert!(app.host.find("set-range").is_none());
    let saved = export(&mut app);
    assert_eq!(saved, "9\t9\t=SUM(A1:B2)\n9\t9\t");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), filled);
    assert_eq!(app.host.field_text(face.field.node), "9");
    click(&mut app, "redo");
    settle(&mut app, &rx);
    assert_eq!(export(&mut app), saved);
}

#[test]
fn seeded_set_column_stores_one_value_and_pads_short_rows() {
    let source = format!("=SUM(C1:C2048)\t\t\n{}", "A\n".repeat(2047));
    let (mut app, rx) = open_with_wake(&source);
    click(&mut app, "column-C");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "125\n").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "set-range");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("range").as_deref(), Some("C1:C2048"));
    assert_eq!(app.host.text("value-A1").as_deref(), Some("256000"));
    assert!(app.host.find("same-value").is_some());
    let saved = export(&mut app);
    assert!(saved.ends_with("A\t\t125"));
    assert_eq!(saved.lines().count(), 2048);
}
