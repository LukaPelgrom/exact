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

#[test]
fn seeded_opening_uses_the_literal_caption_and_declines_unresolved_ink() {
    let open = |ink: &str| {
        let source = LIST.replace("#fff", ink);
        Opening::lower(&contract::compile(&source).unwrap())
    };
    for (ink, rgba) in [
        ("#fff", 0xffffffff),
        ("#7EF", 0x77eeffff),
        ("#12aBcD", 0x12abcdff),
    ] {
        let opening = open(ink).unwrap();
        assert_eq!(opening.ink, rgba);
        assert_eq!(opening.size, 14);
        assert_eq!(opening.table.rows.at(1).caption, "Seat 1 • open");
    }
    assert!(open("#ffda3780").is_none());
    assert!(open("light-dark(#fff, #000)").is_none());
}

fn build(s: &str) -> Option<Program> {
    Program::compile(&contract::compile(s).unwrap())
}

#[test]
fn seeded_row_program_uses_compiled_bindings_and_committed_selection() {
    let program = build(LIST).unwrap();
    let plain = program.snapshot(|_| Some(&Value::Number(-1.))).unwrap();
    assert_eq!(program.height, 40);
    assert_eq!(plain.rows.len(), 3);
    assert_eq!(plain.rows.at(1).caption, "Seat 1 • open");
    assert_eq!(plain.rows.at(1).fill, 0x112244ff);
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
    assert_eq!(spaced.rows.at(1).caption, "Seat 1 • open");
    assert_eq!(spaced.rows.at(1).name(), "    Seat   1    •    open    ");

    let words = LIST
        .replace("Seat ${i} • open", "Name: ${item}")
        .replace("(picked == i ? \"#ff0000\" : item)", "\"#123456\"");
    let names = build(&words).unwrap().snapshot(|_| None).unwrap();
    assert_eq!(names.rows.at(2).caption, "Name: #ffeecc");
    assert_eq!(names.rows.at(2).fill, 0x123456ff);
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
    let program = build(&source.replace("${i}", "${i + 1}")).unwrap();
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
    assert_eq!(next.rows.at(0).caption, "Seat 1 • open");
    assert_eq!(first.rows.at(1).caption, "Seat 2 • open");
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

#[test]
fn seeded_visible_rows_include_each_exposed_pixel_and_focus_transition() {
    let table = Opening::lower(&contract::compile(LIST).unwrap())
        .unwrap()
        .table;
    assert_eq!(table.visible(-10, 51), 0..2);
    assert_eq!(table.visible(0, 40), 0..1);
    assert_eq!(table.visible(39, 42), 0..3);
    assert_eq!(table.visible(40, 40), 1..2);
    assert_eq!(table.visible(80, 600), 2..3);
    assert!(table.visible(40, 0).is_empty());
    assert!(table.visible(1, 0).is_empty());
    assert!(table.visible(i32::MAX, 40).is_empty());
    assert!(table.stays_offscreen(0, 40, 80, 40));
    assert!(!table.stays_offscreen(0, 39, 80, 40));
    assert!(!table.stays_offscreen(0, 80, 39, 40));
    assert!(!table.stays_offscreen(1, 1, 79, 40));
}

#[test]
fn seeded_caption_alphabet_tracks_the_displayed_text() {
    let latin = |text: &str| {
        let source = LIST.replace("Seat ${i} • open", text);
        let opening = Opening::lower(&contract::compile(&source).unwrap()).unwrap();
        opening.table.rows.at(0).basic_latin
    };
    assert!(latin("Seat ${i}  available"));
    assert!(!latin("123"));
    assert!(!latin("Seat ${i} • open"));
    assert!(!latin("A界"));
    assert!(!latin("e\u{301}"));
    assert!(!latin("Heading שלום"));
    assert!(latin(&"a".repeat(256)));
    assert!(!latin(&"a".repeat(257)));
}

#[test]
fn seeded_row_expansion_keeps_each_raw_name_and_renders_every_index() {
    let template = [
        Part::Text("Seat ".into()),
        Part::Index(0),
        Part::Text(" ".into()),
        Part::Column(Column::Item),
        Part::Index(0),
    ];
    let cases = [
        "A", "   B\t ", "C界", "D", "\u{a0}א", "F", "G", "H", "I", "J", "K",
    ];
    let literal = |s| Some(Input::Literal(s));
    let white = Fill::Constant(0xffffffff);
    let rows = project_rows(&template, white, &mut cases.into_iter().map(literal), None).unwrap();
    assert_eq!(rows.at(0).caption, "Seat 0 A0");
    assert_eq!(rows.at(1).caption, "Seat 1 B 1");
    assert_eq!(rows.at(1).name(), "Seat 1    B\t 1");
    assert_eq!(rows.at(2).name(), "Seat 2 C界2");
    assert_eq!(rows.at(4).caption, "Seat 4 \u{a0}א4");
    assert_eq!(rows.at(10).name(), "Seat 10 K10");
    let long = format!("  {}  ", "x".repeat(257));
    let items = [literal(long.as_str()), literal("ok")];
    let more = project_rows(
        &[Part::Column(Column::Item)],
        white,
        &mut items.into_iter(),
        None,
    )
    .unwrap();
    assert_eq!(more.at(0).name(), long);
    assert_eq!(more.at(0).caption, "x".repeat(257));
    assert_eq!(more.at(1).name(), "ok");
    assert!(rows.at(1).basic_latin && !rows.at(2).basic_latin);
    assert!(project_rows(
        &template,
        white,
        &mut [literal("A"), literal("\0")].into_iter(),
        None
    )
    .is_none());
}

#[test]
fn seeded_numbered_caption_offsets_only_the_printed_index() {
    let source = LIST.replace("Seat ${i}", "Seat  ${i + 1} of ${i + 30}, row ${i}");
    let plan = contract::compile(&source).unwrap();
    let first = Opening::lower(&plan).expect("compile the numbered caption");
    assert_eq!(first.table.rows.at(0).name(), "Seat  1 of 30, row 0 • open");
    let program = Program::compile(&plan).unwrap();
    let picked = program.snapshot(|_| Some(&Value::Number(1.))).unwrap();
    assert_eq!(picked.rows.at(1).caption, "Seat 2 of 31, row 1 • open");
    assert_eq!(picked.fill(0), 0xaabbccff);
    assert_eq!(picked.fill(1), 0xff0000ff);
    assert_eq!(picked.rows.at(2).name(), "Seat  3 of 32, row 2 • open");
    for expr in ["i + picked", "i + 0.5", "i * 2", "i + 4294967296"] {
        let other = LIST.replace("${i}", &format!("${{{expr}}}"));
        assert!(build(&other).is_none(), "{expr}");
    }
}

const RECORDS: &str = r##"type Room = {
  title: string,
  code: string,
  ink: string,
}
component Board:
  state rooms: Room[] = [Room(title="North", code="n", ink="#abc"), Room(title="South", code="s", ink="#def")]
  state picked = -1
  action choose(i: number):
    picked = i
  view:
    list virtualized=true listStyle="none" estimated-item-height=40 width="100%" height="100%":
      for room, i in rooms key=room.code:
        button display="flex" press=choose(i) width="100%" height=40 flex-shrink=0 appearance="none" align-items="center" justify-content="center" background-color=(picked == i ? "#ff0000" : room.ink):
          text `${i + 1} ${room.title}` color="#fff" font-size=14 text-align="center"
"##;

#[test]
fn seeded_record_rows_require_a_unique_key_and_exact_projection() {
    let program = build(RECORDS).expect("compile the committed record list");
    let row = |title: &str, code: &str, ink: &str| {
        Value::record(vec![title.into(), code.into(), ink.into()])
    };
    let read = |items: &Value, picked: &Value| {
        program.snapshot(|name| match name {
            "rooms" => Some(items),
            "picked" => Some(picked),
            _ => None,
        })
    };
    let open = Value::Number(-1.);
    let items = Value::list(vec![row("Hall", "a", "#abc"), row("Hall", "b", "#123")]);
    let first = read(&items, &open).unwrap();
    assert!(first.live);
    let key = first.row_key(&row("Hall", "a", "#abc")).unwrap();
    assert!(!key.matches(&row("Hall", "b", "#abc")));
    assert!(key.matches(&row("Renamed", "a", "#def")));
    assert_eq!(first.rows.at(0).caption, "1 Hall");
    assert_eq!(first.rows.at(1).caption, "2 Hall");
    assert_eq!(first.fill(1), 0x112233ff);
    let selected = read(&items, &Value::Number(1.)).unwrap();
    assert!(Arc::ptr_eq(&first.rows, &selected.rows));
    assert_eq!(selected.fill(1), 0xff0000ff);

    let changed = Value::list(vec![
        row("South  wing", "b", "#def"),
        row("Hall", "a", "#abc"),
    ]);
    assert!(program.current(&first, |_| Some(&changed)).is_none());
    let next = read(&changed, &open).unwrap();
    assert_eq!(next.rows.at(0).caption, "1 South wing");
    assert_eq!(next.rows.at(0).name(), "1 South  wing");
    assert_eq!(next.fill(0), 0xddeeffff);
    assert!(program.current(&first, |_| Some(&items)).is_none());

    for bad in [
        row("Other", "a", "#000"),
        row("Other", "b", "#0008"),
        row("Other", "b", &format!("#fff{}", " ".repeat((4 << 20) - 4))),
        Value::record(vec![Value::Number(0.), "b".into(), "#123".into()]),
        Value::record(vec!["missing".into()]),
        "scalar".into(),
    ] {
        assert!(read(&Value::list(vec![row("Hall", "a", "#abc"), bad]), &open).is_none());
    }
    assert!(build(&RECORDS.replace("key=room.code", "key=i")).is_none());
    assert!(build(&RECORDS.replace("key=room.code", "key=`id-${room.code}`")).is_none());
    assert!(build(&RECORDS.replace("room.ink)", "\"#abc\")")).is_some());
}

#[test]
fn seeded_opening_accepts_only_closed_record_rows() {
    let plan = contract::compile(&RECORDS.replace("picked = -1", "picked = 1")).unwrap();
    let mut first = Opening::lower(&plan).expect("closed record initializer");
    assert!(first.table.live);
    assert_eq!(
        (first.table.height, first.size, first.ink),
        (40, 14, 0xffffffff)
    );
    assert_eq!(first.table.rows.at(0).caption, "1 North");
    assert_eq!(first.table.rows.at(1).caption, "2 South");
    assert_eq!(first.table.fill(0), 0xaabbccff);
    assert_eq!(first.table.fill(1), 0xff0000ff);
    let visit = Visit::new(first.take_handoff());
    let values = Value::list(vec![
        Value::record(vec!["North".into(), "n".into(), "#abc".into()]),
        Value::record(vec!["South".into(), "s".into(), "#def".into()]),
    ]);
    let read = |name: &str| match name {
        "rooms" => Some(&values),
        "picked" => Some(&Value::Number(1.)),
        _ => None,
    };
    let project = |count, end_slack, extent| {
        visit.project(
            &plan,
            read,
            Some(crate::ListRows { count, end_slack }),
            extent,
        )
    };
    assert!(visit.current(&first.table, read).is_none());
    assert!(project(2, 1., 80).is_none());
    assert!(project(1, 0., 40).is_none());
    assert!(project(2, 0., 79).is_none());
    let committed = project(2, 0., 80).unwrap();
    assert!(Arc::ptr_eq(&committed.rows, &first.table.rows));
    assert!(visit.current(&first.table, read).is_none());
    assert!(visit.current(&committed, read).is_some());
    assert!(Visit::default().current(&committed, read).is_none());
    for (old, new) in [
        ("code=\"s\"", "code=\"n\""),
        ("ink=\"#def\"", "ink=\"transparent\""),
        ("picked = -1", "picked = 1 + 1"),
        ("color=\"#fff\"", "color=\"#ffda3780\""),
    ] {
        let source = RECORDS.replace(old, new);
        assert_ne!(source, RECORDS);
        assert!(
            Opening::lower(&contract::compile(&source).unwrap()).is_none(),
            "{new}"
        );
    }
    for slot in 0..2 {
        let mut plan = plan.clone();
        plan.slots[slot].persist = true;
        assert!(Opening::lower(&plan).is_none());
        plan.slots[slot].persist = false;
        plan.slots[slot].late = true;
        assert!(Opening::lower(&plan).is_none());
        plan.slots[slot].late = false;
        plan.slots[slot].init.len = u32::MAX;
        assert!(Opening::lower(&plan).is_none());
    }
}

#[test]
fn seeded_opening_bounds_unpainted_record_fields() {
    let source = RECORDS
        .replace("South", "North")
        .replace("room.title", "room.code");
    let mut plan = contract::compile(&source).unwrap();
    assert!(Opening::lower(&plan).is_some());
    let i = plan.strings.iter().position(|s| s == "North").unwrap();
    plan.strings.set(i, "x".repeat(2 << 20));
    assert!(Opening::lower(&plan).is_none());
}

#[test]
fn seeded_opening_reads_the_declared_column_order_and_denies_computed_data() {
    let shuffled = RECORDS.replace(
        "title: string,\n  code: string,",
        "code: string,\n  title: string,",
    );
    let plan = contract::compile(&shuffled).unwrap();
    let first = Opening::lower(&plan).unwrap();
    assert_eq!(first.table.rows.at(1).name(), "2 South");
    assert_eq!(first.table.fill(0), 0xaabbccff);
    let second = Value::record(vec!["s".into(), "South".into(), "#def".into()]);
    assert!(first
        .table
        .row_key(&second)
        .unwrap()
        .matches(&Value::record(vec![
            "s".into(),
            "Renamed".into(),
            "#fff".into()
        ])));
    let dynamic = RECORDS.replace("title=\"North\"", "title=(\"Nor\" + \"th\")");
    assert!(Opening::lower(&contract::compile(&dynamic).unwrap()).is_none());
}

#[test]
fn seeded_handoff_reuses_only_the_exact_committed_input() {
    let source = RECORDS.replace("South", "South  hall");
    let plan = contract::compile(&source).unwrap();
    let row = |title: &str, key: &str, color: &str| {
        Value::record(vec![title.into(), key.into(), color.into()])
    };
    let north = row("North", "n", "#abc");
    let south = row("South  hall", "s", "#def");
    let initial = Value::list(vec![north.clone(), south.clone()]);
    let open = Value::Number(-1.);
    let picked = Value::Number(1.);
    let fresh = |value: &Value, ordinal: &Value| {
        let mut opening = Opening::lower(&plan).unwrap();
        let read = |name: &str| match name {
            "rooms" => Some(value),
            "picked" => Some(ordinal),
            _ => None,
        };
        let worker = Program::compile(&plan).unwrap();
        let hint = opening.take_handoff().unwrap();
        assert!(opening.take_handoff().is_none());
        let _ = worker.adopt(&plan, hint, read);
        let accepted = worker.snapshot(read);
        (opening.table, worker, accepted)
    };
    let (initial_table, worker, accepted) = fresh(&initial, &picked);
    let accepted = accepted.unwrap();
    assert!(
        Arc::ptr_eq(&initial_table.rows, &accepted.rows),
        "a second row table"
    );
    assert_eq!(accepted.rows.at(1).name(), "2 South  hall");
    assert_eq!(accepted.rows.at(1).caption, "2 South hall");
    assert_eq!(initial_table.fill(1), 0xddeeffff);
    assert_eq!(accepted.fill(1), 0xff0000ff);
    assert!(worker.current(&initial_table, |_| Some(&initial)).is_none());
    assert!(worker.current(&accepted, |_| Some(&initial)).is_some());
    let replacement = Value::list(vec![north.clone(), south.clone()]);
    assert!(worker.current(&accepted, |_| Some(&replacement)).is_none());
    let next = worker
        .snapshot(|name| {
            if name == "rooms" {
                Some(&replacement)
            } else {
                Some(&open)
            }
        })
        .unwrap();
    assert!(!Arc::ptr_eq(&accepted.rows, &next.rows));
    assert!(worker.current(&accepted, |_| Some(&initial)).is_none());
    for items in [
        vec![north.clone(), row("Renamed", "s", "#def")],
        vec![north.clone(), row("South hall", "s", "#def")],
        vec![north.clone(), row("South  hall", "changed", "#def")],
        vec![north.clone(), row("South  hall", "s", "#abc")],
        vec![south.clone(), north.clone()],
        vec![north.clone()],
        vec![north.clone(), south.clone(), row("Extra", "x", "#333")],
    ] {
        let values = Value::list(items);
        let (draft, worker, real) = fresh(&values, &open);
        let real = real.unwrap();
        let canonical = Program::compile(&plan)
            .unwrap()
            .snapshot(|n| {
                if n == "rooms" {
                    Some(&values)
                } else {
                    Some(&open)
                }
            })
            .unwrap();
        assert!(!Arc::ptr_eq(&draft.rows, &real.rows));
        assert_eq!(canonical.rows.len(), real.rows.len());
        assert!(worker.current(&real, |_| Some(&values)).is_some());
        for i in 0..real.rows.len() {
            let r = real.rows.at(i);
            assert_eq!(
                (r.name(), r.caption, real.fill(i)),
                (
                    canonical.rows.at(i).name(),
                    canonical.rows.at(i).caption,
                    canonical.fill(i)
                )
            );
        }
    }
    for bad in [
        north,
        Value::record(vec!["B".into()]),
        row("B", "x", "transparent"),
    ] {
        assert!(
            fresh(&Value::list(vec![row("North", "n", "#abc"), bad]), &open)
                .2
                .is_none()
        );
    }
}

#[test]
fn seeded_row_projection_packs_text_once_and_preserves_distinct_names() {
    let data = ["A", " b  c", "東京", "🙂   סוף", "X"];
    let rows = project_rows(
        &[Part::Column(Column::Item)],
        Fill::Constant(0xacead1ff),
        &mut data.into_iter().map(|s| Some(Input::Literal(s))),
        None,
    )
    .unwrap();
    let mut offset = rows.at(0).name().as_ptr() as usize;
    for (i, caption) in ["A", "b c", "東京", "🙂 סוף", "X"].into_iter().enumerate() {
        let row = rows.at(i);
        assert_eq!(row.name(), data[i]);
        assert_eq!(row.caption, caption);
        assert_eq!(row.name().as_ptr() as usize, offset);
        if data[i] != caption {
            offset += data[i].len();
        }
        assert_eq!(row.caption.as_ptr() as usize, offset);
        offset += caption.len();
    }
}

#[test]
fn seeded_row_projection_bounds_storage_between_oversize_rows() {
    let long = "é".repeat(20000);
    let data = ["Before", &long, "  After  ", &long, "界"];
    let rows = project_rows(
        &[Part::Column(Column::Item)],
        Fill::Constant(0xffffffff),
        &mut data.into_iter().map(|s| Some(Input::Literal(s))),
        None,
    )
    .unwrap();
    for (i, name) in data.into_iter().enumerate() {
        let row = rows.at(i);
        assert_eq!(row.name(), name);
        assert_eq!(row.caption, name.trim());
    }
    assert!(rows.get(data.len()).is_none());
    assert_eq!(rows.pages.len(), 3);
    assert_eq!(rows.pages[0], "Before  After  After界");
    assert!(rows
        .pages
        .iter()
        .all(|page| page.capacity() <= 32768 || page.len() == long.len()));
    assert_eq!(rows.pages.iter().filter(|s| **s == long).count(), 2);
}

#[test]
fn seeded_row_projection_releases_unused_page_tails() {
    let large = "x".repeat(4095);
    let data = [large.as_str(), "ok"];
    let rows = project_rows(
        &[Part::Column(Column::Item)],
        Fill::Constant(0xffffffff),
        &mut (0..512).map(|i| Some(Input::Literal(data[i % 2]))),
        None,
    )
    .unwrap();
    assert!(rows.pages.len() > 1);
    assert!(rows.pages.iter().all(|s| s.len() == s.capacity()));
    assert_eq!(rows.at(511).caption, "ok");
}
