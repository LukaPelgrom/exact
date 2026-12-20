use super::*;

const LIST: &str = r##"component Board
  state picked = -1
  action choose(i: number)
    picked = i
  view
    list virtualized=true listStyle="none" estimated-item-height=40 width="100%" height="100%"
      for item, i in ["#aabbcc", "#124", "#ffeecc"] key=i
        button display="flex" press=choose(i) width="100%" height=40 flex-shrink=0 appearance="none" align-items="center" justify-content="center" background-color=(picked == i ? "#ff0000" : item)
          text `Seat ${i} • open` color="#fff" font-size=14 text-align="center"
"##;

fn build(s: &str) -> Option<Program> {
    Program::compile(&contract::compile(s).unwrap())
}

#[test]
fn seeded_row_program_uses_compiled_bindings_and_committed_selection() {
    let program = build(LIST).unwrap();
    let plain = program.snapshot(|_| Some(&Value::Number(-1.))).unwrap();
    assert_eq!(program.height, 40);
    assert_eq!(plain.rows.len(), 3);
    assert_eq!(plain.rows[1].caption, "Seat 1 • open");
    assert_eq!(plain.rows[1].fill, 0x112244ff);
    assert_eq!(program.selection.as_ref().unwrap().0, "picked");

    let picked = program.snapshot(|_| Some(&Value::Number(1.))).unwrap();
    assert_eq!(plain.height, 40);
    assert_eq!(plain.fill(1), 0x112244ff);
    assert_eq!(picked.fill(1), 0xff0000ff);
    assert_eq!(picked.fill(0), 0xaabbccff);
    assert!(Arc::ptr_eq(&picked.rows, &plain.rows));
    assert!(program.snapshot(|_| None).is_none());

    let spaced =
        build(&LIST.replace("Seat ${i} • open", "    Seat   ${i}    •    open    ")).unwrap();
    let spaced = spaced.snapshot(|_| Some(&Value::Number(-1.))).unwrap();
    assert_eq!(spaced.rows[1].caption, "Seat 1 • open");
    assert_eq!(spaced.rows[1].name(), "    Seat   1    •    open    ");

    let words = LIST
        .replace("Seat ${i} • open", "Name: ${item}")
        .replace("(picked == i ? \"#ff0000\" : item)", "\"#123456\"");
    let names = build(&words).unwrap().snapshot(|_| None).unwrap();
    assert_eq!(names.rows[2].caption, "Name: #ffeecc");
    assert_eq!(names.rows[2].fill, 0x123456ff);
    assert!(names.selected.is_none());
}

#[test]
fn seeded_row_program_keeps_unsafe_templates_on_the_existing_path() {
    for (pattern, replacement) in [
        (
            "height=40 flex-shrink",
            "height=(i == 0 ? 40 : 42) flex-shrink",
        ),
        ("height=40 flex-shrink", "height=41 flex-shrink"),
        ("press=choose(i) ", ""),
        ("#ffeecc", "#ffeecc44"),
        ("Seat ${i}", "Seat ${picked}"),
        ("choose(i) width", "choose(i) disabled=(i == 2) width"),
        (
            "text-align=\"center\"",
            "text-align=\"center\"\n          text \"detail\"",
        ),
        ("font-size=14", "font-size=(i == 0 ? 14 : 16)"),
        ("font-size=14", "font-size=picked"),
        (
            "virtualized=true listStyle=\"none\" estimated-item-height=40",
            "listStyle=\"none\"",
        ),
        ("key=i", "key=item"),
        ("appearance=\"none\"", "appearance=\"none\" opacity=0.8"),
    ] {
        let s = LIST.replace(pattern, replacement);
        assert_ne!(s, LIST);
        assert!(build(&s).is_none(), "{pattern} replaced by {replacement:?}");
    }
}

#[test]
fn seeded_live_rows_reject_ambiguous_data_and_old_inputs() {
    let data = r##"["#aabbcc", "#124", "#ffeecc"]"##;
    let source = LIST
        .replace(&format!("in {data} key=i"), "in colors key=item")
        .replace(
            "  state picked",
            &format!("  state colors = {data}\n  state picked"),
        );
    let program = build(&source).unwrap();
    let values = |items: &[&str]| Value::list(items.iter().map(|s| Value::from(*s)).collect());
    let a = values(&["#123", "#456"]);
    let b = values(&["#456", "#123"]);
    let read = |input: &Value| {
        program.snapshot(|n| {
            if n == "colors" {
                Some(input)
            } else {
                Some(&Value::Number(-1.))
            }
        })
    };
    let first = read(&a).unwrap();
    assert_eq!(
        program.current(&first, |_| Some(&a)).unwrap()[1].as_str(),
        Some("#456")
    );
    assert!(program.current(&first, |_| Some(&b)).is_none());
    let next = read(&b).unwrap();
    assert!(program.current(&first, |_| Some(&a)).is_none());
    assert!(program.current(&next, |_| Some(&b)).is_some());
    assert_eq!(next.fill(0), 0x445566ff);
    assert!(read(&values(&["#abc", "#abc"])).is_none());
    assert!(read(&values(&["#123", "invalid"])).is_none());
    assert!(read(&values(&[])).is_none());
    assert!(read(&Value::list(vec![Value::Number(42.)])).is_none());
    let restored = read(&a).unwrap();
    assert!(!Arc::ptr_eq(&first.rows, &restored.rows));
    assert!(program.current(&first, |_| Some(&a)).is_none());
    assert!(build(&source.replace("key=item", "key=i")).is_none());
}

#[test]
fn seeded_row_colors_keep_computed_channels_and_decline_transparency() {
    let plan = build(
        &LIST
            .replace("#aabbcc", "rgb(17, 34, 51)")
            .replace("#124", "hsl(120, 100%, 50%)"),
    )
    .unwrap();
    let table = plan.snapshot(|_| Some(&Value::Number(-1.))).unwrap();
    assert_eq!(table.fill(0), 0x112233ff);
    assert_eq!(table.fill(1), 0x00ff00ff);
    for bad in ["rgba(255, 0, 0, 0.5)", "transparent"] {
        assert!(build(&LIST.replace("#124", bad)).is_none());
        assert!(build(&LIST.replace("#ff0000", bad)).is_none());
    }
    assert!(build(&LIST.replace("#124", "not-a-color")).is_none());
    assert!(contract::compile(&LIST.replace("#ff0000", "not-a-color")).is_err());
}
