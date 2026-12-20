use super::*;
use exact_windows::{Display, Held, Input};
use std::{sync::mpsc, time::Duration};

#[path = "../document/retry.rs"]
mod retry;

fn open(text: &str) -> Display<Table> {
    open_with_wake(text).0
}

fn open_with_wake(text: &str) -> (Display<Table>, mpsc::Receiver<()>) {
    open_snapshot(Source {
        text: text.to_owned(),
        csv: false,
    })
}

fn open_snapshot(input: Source) -> (Display<Table>, mpsc::Receiver<()>) {
    let plan = plan().unwrap();
    let calls = Table::new(&plan, input).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut display = Display::with_calls(plan, calls, (640, 480), 96, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let show = |frame, _| Ok(frame);
    display.dispatch(Input::Expose, show).unwrap();
    settle(&mut display, &rx);
    (display, rx)
}

fn settle(display: &mut Display<Table>, rx: &mpsc::Receiver<()>) {
    while display.host.unanswered() != 0 {
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        display.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
    }
    assert!(display.host.find("failed").is_none(), "calculation failed");
}

#[test]
fn seeded_retry_recalculates_the_edit_and_preserves_the_draft() {
    let app = retry::run(
        Source {
            text: "2\t=A1*3".into(),
            csv: false,
        },
        2,
        |app| {
            let (face, shown) = app.input_face().unwrap();
            let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
            let edit = draft.replace(0..0, "5").unwrap().unwrap();
            app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
            app.host.press(app.host.find("apply").unwrap()).unwrap();
            app.dispatch(Input::Tick, |f, _| Ok(f)).unwrap();
        },
    );
    assert_eq!(app.host.text("value-B1").as_deref(), Some("15"));
    let (face, _) = app.input_face().unwrap();
    assert_eq!(app.host.field_text(face.field.node), "5");
    assert_eq!(app.host.title(), Some("Sheet — Unsaved changes"));
}

#[test]
fn seeded_sheet_calculates_a_table_and_navigates_without_editing() {
    let mut display = open("Tea\t3\t2.50\t=B1*C1\nBread\t4\t3\t=B2*C2\nTotal\t\t\t=SUM(D1:D2)");
    let show = |f, _| Ok(f);
    assert_eq!(display.host.text("value-D3").as_deref(), Some("19.5"));
    for name in [
        "ArrowDown",
        "ArrowDown",
        "ArrowRight",
        "ArrowRight",
        "ArrowRight",
    ] {
        display
            .dispatch(Input::Stroke(name, Held::default(), false), show)
            .unwrap();
    }
    assert_eq!(display.host.text("address").as_deref(), Some("D3"));
    assert_eq!(
        display.host.text("expression").as_deref(),
        Some("=SUM(D1:D2)")
    );
    display
        .dispatch(Input::Stroke("F5", Held::default(), false), show)
        .unwrap();
    assert_eq!(
        display.host.text("value-D3").as_deref(),
        Some("=SUM(D1:D2)")
    );
}

#[test]
fn seeded_numeric_columns_align_results_but_keep_formula_sources_readable() {
    let mut app = open("Item\tUnits\tPrice\tRevenue\nTea\t-12\t.75\t=B2*C2\n7kg\t0\t=1/0\t");
    let right = |app: &Display<Table>, address: &str| {
        let node = app.host.find(&format!("value-{address}")).unwrap();
        app.host
            .snapshot()
            .row::<exact_scene::TextStyle>(node)
            .is_some_and(|row| row.0.alignment == 3)
    };
    for address in ["B2", "C2", "D2", "B3"] {
        assert!(right(&app, address), "number in {address}");
    }
    for address in ["B1", "A2", "A3", "C3"] {
        assert!(!right(&app, address), "label or error in {address}");
    }
    click(&mut app, "toggle");
    assert!(!right(&app, "D2"));
    assert!(right(&app, "B2"));
    assert_eq!(app.host.text("value-D2").as_deref(), Some("=B2*C2"));
}

#[test]
fn seeded_range_functions_skip_headings_and_blanks_but_keep_zero_and_errors() {
    let display = open(concat!(
        "Price\tUnits\t=sum(A1:B3)\t=average(A1:B3)\t=MIN(A1:B3)\t=MAX(A1:B3)\n",
        "-2\t0\t=COUNT(A1:B3)\t=AVERAGE(A1:B1)\t=COUNT(A1:B1)\t=MAX(A1:B1)\n",
        "\t=3*4\t=SUM(A1:B3)/COUNT(A1:B3)\t=1/0\t=MIN(D3:D3)\t=MAX(F3:F3)\n",
        "=A1\t=AVERAGE(A2:A3)\t=MIN(B3:B3)\t=MAX(A2:A3)\t=SUM(A1:A5)\t=MIN(B3:A2)"
    ));
    for (address, expected) in [
        ("C1", "10"),
        ("D1", "3.33333333333"),
        ("E1", "-2"),
        ("F1", "12"),
        ("C2", "3"),
        ("D2", "#DIV/0!"),
        ("E2", "0"),
        ("F2", "0"),
        ("C3", "3.33333333333"),
        ("E3", "#DIV/0!"),
        ("F3", "#CYCLE!"),
        ("A4", "#VALUE!"),
        ("B4", "-2"),
        ("C4", "12"),
        ("D4", "-2"),
        ("E4", "#REF!"),
        ("F4", "#REF!"),
    ] {
        assert_eq!(
            display.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
}

#[test]
fn seeded_sheet_retains_error_cells_and_rejects_invalid_tables() {
    let display = open("\u{feff}=B1\t=A1\t=1/0\t=2+3*4\t=(2+3)*4\t=0.1+0.2\r\n=ZZ9\t=2+\t=F2*3\t=SUM(D1:E1)\t  \t茶\r\n");
    for (address, expected) in [
        ("A1", "#CYCLE!"),
        ("B1", "#CYCLE!"),
        ("C1", "#DIV/0!"),
        ("D1", "14"),
        ("E1", "20"),
        ("F1", "0.3"),
        ("A2", "#REF!"),
        ("B2", "#ERROR!"),
        ("C2", "#VALUE!"),
        ("D2", "34"),
        ("F2", "茶"),
    ] {
        assert_eq!(
            display.host.text(&format!("value-{address}")).as_deref(),
            Some(expected),
            "{address}"
        );
    }
    for text in [
        "\t".repeat(26),
        format!("{}\n{}", "\t".repeat(25), "a\n".repeat(118)),
        "a\n".repeat(513),
        "x".repeat(257),
        "hello\0world".into(),
    ] {
        let display = open(&text);
        assert!(display.host.text("error").is_some());
        assert!(display.host.find("grid").is_none());
    }
}

#[test]
fn seeded_wide_sheet_keeps_global_addresses_and_ranges_while_browsing() {
    let row = format!("1\t2\t3\t4\t5\t6\t=SUM(A1:F1){}=G1*2", "\t".repeat(19));
    let (mut app, rx) = open_with_wake(&vec![row; 118].join("\n"));
    let (copy, out) = mpsc::channel();
    app.host
        .on_copy(move |text| copy.send(text.to_owned()).unwrap());
    let send = |app: &mut Display<Table>, key, shift| {
        let held = Held {
            shift,
            ..Default::default()
        };
        app.dispatch(Input::Stroke(key, held, false), |f, _| Ok(f))
            .unwrap();
    };
    assert_eq!(app.host.text("columns").as_deref(), Some("A–F"));
    assert!(app.host.find("G1").is_none());
    let bounds = |name: &str| {
        let node = app.host.find(name).unwrap();
        let frame = app.host.presented().unwrap();
        let rect = frame.controls.iter().find(|c| c.node == node).unwrap().rect;
        (rect.x, rect.w)
    };
    assert_eq!(bounds("all"), bounds("row-1"));
    assert_eq!(bounds("column-A"), bounds("A1"));
    assert_eq!(bounds("column-F"), bounds("F1"));
    for _ in 0..6 {
        send(&mut app, "ArrowRight", true);
    }
    assert_eq!(app.host.text("columns").as_deref(), Some("B–G"));
    assert_eq!(app.host.text("value-G1").as_deref(), Some("21"));
    assert!(app.host.find("A1").is_none());
    for _ in 0..4 {
        click(&mut app, "next-columns");
    }
    assert_eq!(app.host.text("columns").as_deref(), Some("U–Z"));
    assert_eq!(app.host.text("value-Z1").as_deref(), Some("42"));
    assert_eq!(app.host.text("range").as_deref(), Some("A1:G1"));
    click(&mut app, "copy");
    assert_eq!(out.try_recv().unwrap(), "1\t2\t3\t4\t5\t6\t21");
    click(&mut app, "show-active");
    assert_eq!(app.host.text("columns").as_deref(), Some("G–L"));
    click(&mut app, "G1");
    assert_eq!(app.host.text("address").as_deref(), Some("G1"));
    assert_eq!(app.host.unanswered(), 0);
    send(&mut app, "Home", false);
    click(&mut app, "next-columns");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "10").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-A1").as_deref(), Some("10"));
    send(&mut app, "End", false);
    assert_eq!(app.host.text("value-Z118").as_deref(), Some("60"));
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-Z118").as_deref(), Some("42"));
    click(&mut app, "column-Z");
    assert_eq!(app.host.text("range").as_deref(), Some("Z1:Z118"));
    assert_eq!(app.host.text("address").as_deref(), Some("Z118"));
    assert_eq!(app.host.field_text(face.field.node), "10");
    click(&mut app, "copy");
    assert_eq!(out.try_recv().unwrap(), vec!["42"; 118].join("\n"));
    click(&mut app, "row-118");
    assert_eq!(app.host.text("range").as_deref(), Some("A118:Z118"));
    assert_eq!(app.host.text("columns").as_deref(), Some("U–Z"));
    click(&mut app, "copy");
    assert_eq!(
        out.try_recv().unwrap(),
        format!("1\t2\t3\t4\t5\t6\t21{}42", "\t".repeat(19))
    );
    assert_eq!(app.host.unanswered(), 0);
    click(&mut app, "all");
    assert_eq!(app.host.text("range").as_deref(), Some("A1:Z118"));
    assert_eq!(app.host.text("columns").as_deref(), Some("A–F"));
    assert!(app.host.presented().unwrap().controls.len() < 192);
}

#[test]
fn seeded_paste_across_visible_columns_preserves_hidden_sources() {
    let (mut app, rx) = open_with_wake("=SUM(F1:G1)\t2\t3\t4\t5\t6\t7");
    click(&mut app, "F1");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let edit = draft.replace(0..0, "8\t=F1+1").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert_eq!(app.host.text("destination").as_deref(), Some("F1:G1"));
    click(&mut app, "next-columns");
    assert_eq!(app.host.field_text(face.field.node), "8\t=F1+1");
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-G1").as_deref(), Some("9"));
    let (tx, saved) = mpsc::channel();
    app.host
        .on_text_export(move |_, text| tx.send(text.to_owned()).unwrap());
    click(&mut app, "export");
    let text = saved.try_recv().unwrap();
    assert_eq!(text, "=SUM(F1:G1)\t2\t3\t4\t5\t8\t=F1+1");
    let mut reopened = open(&text);
    assert_eq!(reopened.host.text("value-A1").as_deref(), Some("17"));
    click(&mut reopened, "next-columns");
    click(&mut reopened, "G1");
    assert_eq!(reopened.host.text("expression").as_deref(), Some("=F1+1"));
    click(&mut reopened, "prev-columns");
    assert_eq!(reopened.host.text("address").as_deref(), Some("G1"));
}

fn export(app: &mut Display<Table>) -> String {
    let (tx, rx) = mpsc::channel();
    app.host.on_text_export(move |name, text| {
        assert_eq!(name, "Table.tsv");
        tx.send(text.to_owned()).unwrap();
    });
    click(app, "export");
    rx.try_recv().unwrap()
}

#[test]
fn seeded_csv_preserves_decoded_sources_when_saved_as_tsv() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Sales.CsV");
    let csv = "\u{feff}\"Doe, Jane\",\"a\"\"b\",,\"=1+2\",\r\n茶,  two ,+7,,end\r\n";
    std::fs::write(&path, csv).unwrap();
    let (mut app, _) = open_snapshot(read(&path).unwrap());
    assert_eq!(app.host.text("value-A1").as_deref(), Some("Doe, Jane"));
    assert_eq!(app.host.text("value-B1").as_deref(), Some("a\"b"));
    assert_eq!(app.host.text("value-D1").as_deref(), Some("3"));
    assert_eq!(app.host.text("value-E2").as_deref(), Some("end"));
    let tsv = export(&mut app);
    let (copy, out) = mpsc::channel();
    app.host.on_copy(move |s| copy.send(s.to_owned()).unwrap());
    let ctrl = Held {
        control: true,
        ..Default::default()
    };
    for input in [
        Input::Stroke("F5", Held::default(), false),
        Input::Stroke("a", ctrl, false),
        Input::Stroke("c", ctrl, false),
    ] {
        app.dispatch(input, |f, _| Ok(f)).unwrap();
    }
    assert_eq!(out.try_recv().unwrap(), tsv);
    assert_eq!(tsv, "Doe, Jane\ta\"b\t\t=1+2\t\n茶\t  two \t+7\t\tend");
    let reopened = open(&tsv);
    assert_eq!(reopened.host.text("value-D1").as_deref(), Some("3"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), csv);
}

#[test]
fn seeded_csv_rejects_ambiguous_records_before_showing_a_grid() {
    for (text, detail) in [
        ("a,b\r1,\"a\tb\"".to_owned(), "B2"),
        ("a,\"first\r\nsecond\"".to_owned(), "B1"),
        ("\"unclosed".to_owned(), "A1"),
        ("a,b\"c".to_owned(), "B1"),
        ("\"closed\"oops,b".to_owned(), "A1"),
        (format!("\"{}\"", "🦊".repeat(129)), "A1"),
        (",".repeat(26), "26 columns"),
        ("a\n".repeat(513), "512 rows"),
        (
            format!("{}\n{}", ",".repeat(25), "a\n".repeat(118)),
            "3,072",
        ),
    ] {
        let (app, _) = open_snapshot(Source { text, csv: true });
        let error = app.host.text("error").unwrap();
        assert!(error.contains(detail), "{error}");
        assert!(app.host.find("grid").is_none());
        assert!(app.host.find("export").is_none());
    }
    let (mut app, _) = open_snapshot(Source {
        text: format!("\"{}\",🦊\r\"=bad\"", "\"\"".repeat(256)),
        csv: true,
    });
    assert_eq!(app.host.text("value-A2").as_deref(), Some("#REF!"));
    assert_eq!(
        export(&mut app),
        format!("{}\t🦊\n=bad\t", "\"".repeat(256))
    );
    assert_eq!(export(&mut open("a,b")), "a,b");
}

#[test]
fn seeded_sheet_rejects_large_or_malformed_files() {
    let temp = tempfile::tempdir().unwrap();
    let table = temp.path().join("Sample.TSV");
    std::fs::write(&table, b"Tea\t4").unwrap();
    let source = read(&table).unwrap();
    assert!(!source.csv);
    assert_eq!(source.text, "Tea\t4");
    std::fs::write(&table, [0xff]).unwrap();
    assert!(read(&table).is_err());
    std::fs::write(&table, vec![b' '; 65537]).unwrap();
    assert!(read(&table).is_err());
}

#[test]
fn seeded_arrow_keys_keep_the_active_row_visible() {
    let mut display = open(&"Tea\t3\t2\n".repeat(512));
    let count = display.host.presented().unwrap().controls.len();
    assert!(count < 128);
    for _ in 0..16 {
        display
            .dispatch(
                Input::Stroke("ArrowDown", Held::default(), false),
                |f, _| Ok(f),
            )
            .unwrap();
    }
    for (key, address) in [("", "A17"), ("End", "C512"), ("Home", "A1")] {
        if !key.is_empty() {
            display
                .dispatch(Input::Stroke(key, Held::default(), false), |f, _| Ok(f))
                .unwrap();
        }
        assert_eq!(display.host.text("address").as_deref(), Some(address));
        let node = display.host.find(address).expect(address);
        let shown = display.host.presented().unwrap();
        assert!(
            shown.controls.iter().any(|c| c.node == node
                && c.rect.y >= c.clip.y
                && c.rect.y + c.rect.h <= c.clip.y + c.clip.h),
            "{address}"
        );
    }
}

fn click(display: &mut Display<Table>, id: &str) {
    let cell = display.host.find(id).unwrap();
    let clicked = display
        .host
        .presented()
        .unwrap()
        .controls
        .iter()
        .find(|control| control.node == cell)
        .unwrap()
        .rect;
    let (x, y) = (clicked.x + 8, clicked.y + 8);
    for event in [Input::Down(x, y), Input::Up(x, y)] {
        display.dispatch(event, |frame, _| Ok(frame)).unwrap();
    }
}

#[test]
fn seeded_enter_after_moving_keeps_the_new_cell() {
    let mut display = open("Tea\t2\nBread\t3\nTotal\t5");
    click(&mut display, "B2");
    assert_eq!(display.host.text("address").as_deref(), Some("B2"));
    for (key, expected) in [
        ("ArrowUp", "B1"),
        ("Enter", "B1"),
        ("End", "B3"),
        (" ", "B3"),
        ("Home", "A1"),
    ] {
        display
            .dispatch(Input::Stroke(key, Held::default(), false), |frame, _| {
                Ok(frame)
            })
            .unwrap();
        assert_eq!(
            display.host.text("address").as_deref(),
            Some(expected),
            "{key}"
        );
    }
    for stop in [
        "selection",
        "export",
        "copy",
        "toggle",
        "draft",
        "apply",
        "selection",
    ] {
        assert_eq!(display.host.focus(), Some(display.host.find(stop).unwrap()));
        let input = if stop == "draft" {
            Input::FieldTab(false)
        } else {
            Input::Stroke("Tab", Held::default(), false)
        };
        display.dispatch(input, |f, _| Ok(f)).unwrap();
    }
}

#[test]
fn seeded_copy_uses_the_displayed_cell_and_ignores_repeat() {
    use std::{cell::RefCell, rc::Rc};
    let mut display = open("茶🦊\t=A2*3\n2\t");
    let writes = Rc::new(RefCell::new(Vec::new()));
    let captured = writes.clone();
    display
        .host
        .on_copy(move |text| captured.borrow_mut().push(text.to_owned()));
    let control = Held {
        control: true,
        ..Default::default()
    };
    let key = |name| Input::Stroke(name, Held::default(), false);
    let copy = Input::Stroke("c", control, false);
    let stale = display.targets().capture(copy);
    for event in [
        copy,
        Input::Stroke("c", control, true),
        key("ArrowRight"),
        copy,
        key("F5"),
        copy,
        key("End"),
        copy,
    ] {
        display.dispatch(event, |frame, _| Ok(frame)).unwrap();
    }
    display.deliver(stale, |frame, _| Ok(frame)).unwrap();
    click(&mut display, "B1");
    click(&mut display, "copy");
    assert_eq!(*writes.borrow(), ["茶🦊", "6", "=A2*3", "", "=A2*3"]);
}

#[test]
fn seeded_sheet_copies_rectangles_in_reading_order() {
    let mut app = open("Tea\t3\t=B1*2\n海🦊\t\t=C1+1\nSum\t2\t=SUM(C1:C2)");
    let (copy, out) = mpsc::channel();
    app.host
        .on_copy(move |text| copy.send(text.to_owned()).unwrap());
    let shift = Held {
        shift: true,
        ..Default::default()
    };
    let ctrl = Held {
        control: true,
        ..Default::default()
    };
    let plain = Held::default();
    let send = |app: &mut Display<Table>, key, held| {
        app.dispatch(Input::Stroke(key, held, false), |f, _| Ok(f))
            .unwrap();
    };
    click(&mut app, "C2");
    send(&mut app, " ", ctrl);
    assert_eq!(app.host.text("range").as_deref(), Some("C1:C3"));
    assert_eq!(app.host.text("address").as_deref(), Some("C2"));
    send(&mut app, " ", shift);
    assert_eq!(app.host.text("range").as_deref(), Some("A2:C2"));
    send(&mut app, "ArrowLeft", shift);
    send(&mut app, "ArrowUp", shift);
    send(&mut app, "c", ctrl);
    assert_eq!(out.try_recv().unwrap(), "3\t6\n\t7");
    assert_eq!(app.host.text("range").as_deref(), Some("B1:C2"));
    send(&mut app, "F5", plain);
    click(&mut app, "copy");
    assert_eq!(out.try_recv().unwrap(), "3\t=B1*2\n\t=C1+1");
    send(&mut app, "ArrowLeft", plain);
    send(&mut app, "c", ctrl);
    assert_eq!(out.try_recv().unwrap(), "Tea");
    send(&mut app, "End", shift);
    send(&mut app, "F5", plain);
    send(&mut app, "c", ctrl);
    assert_eq!(out.try_recv().unwrap(), "Tea\t3\t6\n海🦊\t\t7\nSum\t2\t13");
    click(&mut app, "B1");
    send(&mut app, "a", ctrl);
    assert_eq!(app.host.text("range").as_deref(), Some("A1:C3"));
    send(&mut app, "Escape", plain);
    assert!(app.host.find("range").is_none());
}

#[test]
fn seeded_copy_reopens_applied_sources_with_the_same_grid() {
    let (mut app, rx) = open_with_wake("茶\t2\t=B1*3\t\n🦊\t\t\t");
    click(&mut app, "B1");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let edit = draft.replace(0..0, "5").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    let saved = export(&mut app);
    assert_eq!(saved, "茶\t5\t=B1*3\t\n🦊\t\t\t");
    let (send, copy) = mpsc::channel();
    app.host
        .on_text_export(move |_, body| send.send(body.to_owned()).unwrap());
    let chord = Held {
        control: true,
        shift: true,
        ..Default::default()
    };
    for repeat in [false, true] {
        app.dispatch(Input::Stroke("s", chord, repeat), |f, _| Ok(f))
            .unwrap();
    }
    assert_eq!(copy.try_recv().unwrap(), saved);
    assert!(copy.try_recv().is_err());
    assert_eq!(app.host.title(), Some("Sheet — Unsaved changes"));
    let mut reopened = open(&saved);
    assert_eq!(reopened.host.text("value-C1").as_deref(), Some("15"));
    click(&mut reopened, "D2");
    assert_eq!(reopened.host.text("address").as_deref(), Some("D2"));
    assert_eq!(export(&mut reopened), saved);
    for input in ["\n", "\u{feff}\u{feff}a\n\n"] {
        assert_eq!(export(&mut open(input)), input);
    }
}

#[test]
fn seeded_sheet_never_truncates_a_range_at_the_clipboard_boundary() {
    let input = format!(
        "{}{}\n=1/3",
        format!("{}x\n", "茶".repeat(85)).repeat(254),
        "x".repeat(253)
    );
    assert_eq!(input.len(), 65536);
    let mut app = open(&input);
    let (copy, out) = mpsc::channel();
    app.host
        .on_copy(move |text| copy.send(text.to_owned()).unwrap());
    click(&mut app, "all");
    assert_eq!(app.host.text("range").as_deref(), Some("A1:A256"));
    assert!(app.host.find("copy-limit").is_some());
    click(&mut app, "copy");
    assert!(out.try_recv().is_err());
    click(&mut app, "toggle");
    assert!(app.host.find("copy-limit").is_none());
    click(&mut app, "copy");
    assert_eq!(out.try_recv().unwrap(), input);
    let (save, saved) = mpsc::channel();
    app.host
        .on_text_export(move |_, text| save.send(text.to_owned()).unwrap());
    click(&mut app, "export");
    assert_eq!(saved.try_recv().unwrap(), input);
    let mut wide = open(&input.replacen("x\n", "\t\n", 1));
    wide.host
        .on_text_export(|_, _| panic!("padded rows exceed 64 KiB"));
    click(&mut wide, "export");
}

#[test]
fn seeded_select_all_copies_unmounted_rows_without_mounting_them() {
    let row = "茶\t2\t\t4\t\t🦊";
    let input = vec![row; 512].join("\n");
    let mut app = open(&input);
    let (copy, out) = mpsc::channel();
    app.host
        .on_copy(move |text| copy.send(text.to_owned()).unwrap());
    click(&mut app, "column-F");
    assert_eq!(app.host.text("range").as_deref(), Some("F1:F512"));
    assert!(app.host.find("paste-limit").is_some());
    click(&mut app, "copy");
    assert_eq!(out.try_recv().unwrap(), vec!["🦊"; 512].join("\n"));
    click(&mut app, "all");
    assert_eq!(app.host.text("range").as_deref(), Some("A1:F512"));
    assert!(app.host.presented().unwrap().controls.len() < 192);
    click(&mut app, "copy");
    assert!(out.try_recv().unwrap() == input);
    assert!(app.host.presented().unwrap().controls.len() < 192);
}

#[test]
fn seeded_even_a_one_cell_column_bounds_the_paste_until_escape() {
    let (mut app, rx) = open_with_wake("Tea\t4\t5");
    click(&mut app, "column-B");
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let edit = draft.replace(0..0, "6\t7").unwrap().unwrap();
    app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
    assert!(app.host.find("shape-error").is_some());
    click(&mut app, "apply");
    assert_eq!(app.host.unanswered(), 0);
    assert_eq!(app.host.text("value-C1").as_deref(), Some("5"));
    app.dispatch(Input::Stroke("Escape", Held::default(), false), |f, _| {
        Ok(f)
    })
    .unwrap();
    assert_eq!(app.host.text("destination").as_deref(), Some("B1:C1"));
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-C1").as_deref(), Some("7"));
}

#[test]
fn seeded_edits_apply_once_recalculate_dependents_and_undo_without_reopening() {
    let (mut app, rx) = open_with_wake("2\t=A1*3\n4\t=SUM(A1:A2)");
    let (face, shown) = app.input_face().expect("enter a value or formula");
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let mut replace = |app: &mut Display<Table>, text: &str| {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
        assert_eq!(app.host.unanswered(), 0, "drafts must not recalculate");
    };
    let commit = |app: &mut Display<Table>, command| {
        click(app, command);
        settle(app, &rx);
    };
    replace(&mut app, "5");
    assert_eq!(app.host.title(), Some("Sheet"));
    assert_eq!(app.host.text("value-B1").as_deref(), Some("6"));
    commit(&mut app, "apply");
    assert_eq!(app.host.title(), Some("Sheet — Unsaved changes"));
    assert_eq!(app.host.text("value-B1").as_deref(), Some("15"));
    assert_eq!(app.host.text("value-B2").as_deref(), Some("9"));
    click(&mut app, "A2");
    replace(&mut app, "=B1+2");
    commit(&mut app, "apply");
    assert_eq!(app.host.text("value-B2").as_deref(), Some("22"));
    replace(&mut app, "=B2");
    commit(&mut app, "apply");
    assert_eq!(app.host.text("value-B2").as_deref(), Some("#CYCLE!"));
    let shortcut = |app: &mut Display<Table>, key| {
        let ctrl = Held {
            control: true,
            ..Held::default()
        };
        app.dispatch(Input::Stroke(key, ctrl, false), |f, _| Ok(f))
            .unwrap();
        settle(app, &rx);
    };
    shortcut(&mut app, "z");
    assert_eq!(app.host.text("expression").as_deref(), Some("=B1+2"));
    shortcut(&mut app, "y");
    assert_eq!(app.host.text("value-B2").as_deref(), Some("#CYCLE!"));
    commit(&mut app, "undo");
    assert_eq!(app.host.text("value-B2").as_deref(), Some("22"));
    let (tx, copies) = mpsc::channel();
    app.host.on_copy(move |s| tx.send(s.to_owned()).unwrap());
    click(&mut app, "toggle");
    click(&mut app, "all");
    click(&mut app, "apply");
    assert_eq!(app.host.unanswered(), 0);
    click(&mut app, "copy");
    assert_eq!(copies.try_recv().unwrap(), "5\t=A1*3\n=B1+2\t=SUM(A1:A2)");
    commit(&mut app, "undo");
    commit(&mut app, "undo");
    assert_eq!(app.host.text("value-A1").as_deref(), Some("2"));
    assert_eq!(app.host.title(), Some("Sheet"));
    assert_eq!(app.host.text("value-A2").as_deref(), Some("4"));
    click(&mut app, "A1");
    replace(&mut app, "青茶🦊");
    commit(&mut app, "apply");
    shortcut(&mut app, "y");
    assert_eq!(app.host.text("value-A1").as_deref(), Some("青茶🦊"));
    replace(&mut app, "");
    commit(&mut app, "apply");
    click(&mut app, "all");
    click(&mut app, "copy");
    assert_eq!(copies.try_recv().unwrap(), "\t=A1*3\n4\t=SUM(A1:A2)");
}

#[test]
fn seeded_edit_at_end_keeps_the_cell_mounted_and_draft_independent() {
    let (mut app, rx) = open_with_wake(&"1\t2\t3\t4\t5\t6\n".repeat(512));
    app.dispatch(Input::Stroke("End", Held::default(), false), |f, _| Ok(f))
        .unwrap();
    let (face, shown) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let change = draft.replace(0..0, "=A512+E512+1").unwrap().unwrap();
    app.deliver(app.targets().edit(change), |f, _| Ok(f))
        .unwrap();
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("address").as_deref(), Some("F512"));
    assert_eq!(app.host.text("value-F512").as_deref(), Some("7"));
    assert!(app.host.presented().unwrap().controls.len() < 192);
    assert_eq!(app.input_face().unwrap().0.field, face.field);
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-F512").as_deref(), Some("6"));
}

#[test]
fn seeded_selected_paste_requires_the_exact_shape_in_either_direction() {
    let (mut app, rx) =
        open_with_wake("Item\tQ\tPrice\tTotal\nTea\t2\t4\t=B2*C2\nJam\t3\t5\t=B3*C3");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let mut paste = |app: &mut Display<Table>, text: &str| {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
        click(app, "apply");
    };
    let extend = |app: &mut Display<Table>, key| {
        let shift = Held {
            shift: true,
            ..Held::default()
        };
        app.dispatch(Input::Stroke(key, shift, false), |f, _| Ok(f))
            .unwrap();
    };
    click(&mut app, "B2");
    extend(&mut app, "ArrowRight");
    extend(&mut app, "ArrowDown");
    assert_eq!(app.host.text("range").as_deref(), Some("B2:C3"));
    for wrong in ["8", "8\t4", "1\t2\n3", "1\t2\n3\t4\n5\t6"] {
        paste(&mut app, wrong);
        assert_eq!(app.host.unanswered(), 0);
        assert_eq!(app.host.title(), Some("Sheet"));
        assert!(app.host.find("shape-error").is_some());
    }
    paste(&mut app, "7\t=3+1\n5\t6\n");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-D2").as_deref(), Some("28"));
    assert_eq!(app.host.text("value-D3").as_deref(), Some("30"));
    assert_eq!(app.host.text("range").as_deref(), Some("B2:C3"));
    click(&mut app, "apply");
    assert_eq!(app.host.unanswered(), 0, "applied an unchanged block");
    click(&mut app, "undo");
    settle(&mut app, &rx);
    assert_eq!(app.host.title(), Some("Sheet"));
    click(&mut app, "C3");
    extend(&mut app, "ArrowUp");
    extend(&mut app, "ArrowLeft");
    click(&mut app, "apply");
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-D2").as_deref(), Some("28"));
    assert_eq!(app.host.text("value-D3").as_deref(), Some("30"));
}

#[test]
fn seeded_paste_keeps_a_rectangle_together_through_undo_and_redo() {
    let (mut app, rx) =
        open_with_wake("Tea\t2\t4\t=B1*C1\nFruit\t3\t5\t=B2*C2\nTotal\t\t\t=SUM(D1:D2)");
    click(&mut app, "B1");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    let mut enter = |app: &mut Display<Table>, text: &str| {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(app.targets().edit(edit), |f, _| Ok(f)).unwrap();
        assert_eq!(app.host.unanswered(), 0);
    };
    for invalid in ["1\t2\n3", "1\t2\t3\t4", "1\n2\n3\n4"] {
        enter(&mut app, invalid);
        click(&mut app, "apply");
        assert_eq!(app.host.unanswered(), 0);
        assert!(app.host.find("paste-error").is_some());
        assert_eq!(app.host.title(), Some("Sheet"));
    }
    enter(&mut app, "=3+4\t2\n5\t\n");
    assert_eq!(app.host.text("value-D3").as_deref(), Some("23"));
    assert_eq!(app.host.text("destination").as_deref(), Some("B1:C2"));
    for (command, total, fruit) in [
        ("apply", "14", "0"),
        ("undo", "23", "15"),
        ("redo", "14", "0"),
    ] {
        click(&mut app, command);
        settle(&mut app, &rx);
        assert_eq!(app.host.text("value-D3").as_deref(), Some(total));
        assert_eq!(app.host.text("value-D2").as_deref(), Some(fruit));
        if command == "apply" {
            click(&mut app, "apply");
            assert_eq!(app.host.unanswered(), 0, "unchanged paste");
        }
    }
    let (tx, copies) = mpsc::channel();
    app.host.on_copy(move |s| tx.send(s.to_owned()).unwrap());
    click(&mut app, "toggle");
    click(&mut app, "all");
    click(&mut app, "copy");
    assert_eq!(
        copies.try_recv().unwrap(),
        "Tea\t=3+4\t2\t=B1*C1\nFruit\t5\t\t=B2*C2\nTotal\t\t\t=SUM(D1:D2)"
    );
}

#[test]
fn seeded_replacements_keep_column_positions_in_ragged_rows() {
    let (mut app, rx) = open_with_wake("One\tTwo\tThree\n1");
    click(&mut app, "C2");
    let (face, frame) = app.input_face().unwrap();
    let mut draft = exact_windows_editor::Document::new(face.field, frame, "").unwrap();
    for text in ["3\t4", "=A2+2"] {
        let change = draft.replace(0..draft.units(), text).unwrap().unwrap();
        app.deliver(app.targets().edit(change), |f, _| Ok(f))
            .unwrap();
        click(&mut app, "apply");
        if text.contains('\t') {
            assert_eq!(app.host.unanswered(), 0);
        }
    }
    settle(&mut app, &rx);
    assert_eq!(app.host.text("value-C2").as_deref(), Some("3"));
    assert_eq!(app.host.text("address").as_deref(), Some("C2"));
}
