use super::*;

#[test]
fn selection_visits_the_old_and_new_key_only() {
    for (container, beside) in [
        ("column", ""),
        (
            "column",
            "      for j in [1,2] key=j:\n        text j.toString()\n",
        ),
        (
            "list virtualized=true height=192 width=200 estimated-item-height=24",
            "",
        ),
    ] {
        let p = contract::compile(&format!(
            r#"component App:
  state selected = 0
  action pick(id: number):
    selected = id
  view:
    {container}:
{beside}      for i in range(64) key=i:
        row height=24:
          text (selected == i ? "active" : "rest")
          for j in [0,1] key=j:
            text (i != selected ? "off" : "on")
"#
        ))
        .unwrap();
        let mut s = crate::boot(&p, 1, Constraints::new(200 * 64, 192 * 64)).unwrap();
        let state = |s: &Session| s.state.as_ref().unwrap().evaluations;
        if !beside.is_empty() {
            assert_eq!(s.keeps_rows(), Some(false));
        }
        let before = state(&s);
        s.action(ActionsId(0), &[Value::Number(3.)]).unwrap();
        let work = state(&s) - before;
        // A virtual row also renders its wrapper.
        let nodes = 4 + usize::from(container.starts_with("list"));
        assert_eq!(work, 2 * nodes, "{container} {beside}");
    }
}

fn sessions(source: &str) -> [Session; 2] {
    let p = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    if source.contains("Label(value=") || source.contains("Wrapper()") {
        assert_eq!(
            p.component_uses.len(),
            if source.contains("virtualized=true") {
                0
            } else {
                2
            }
        );
    }
    ordinary_pair(&p)
}

fn ordinary_pair(p: &Plan) -> [Session; 2] {
    let mut both = core::array::from_fn(|_| {
        boot_selected(p, 1, Constraints::new(240 * 64, 192 * 64), "/", 0., FRAMES).unwrap()
    });
    both[1].state.as_mut().unwrap().disable_selection = true;
    compare_scene(both.each_mut());
    both
}

fn step(pair: &mut [Session; 2], id: u32, args: &[Value]) {
    for s in &mut *pair {
        s.action(ActionsId(id), args).unwrap();
    }
    compare_scene(pair.each_mut());
}

#[test]
fn skipped_operands_and_reused_children_still_read_the_next_selection() {
    for (initial, body, changes) in [
        (
            0,
            r##"      for i in range(6) key=i:
        box width=20 height=20 background-color=(selected == i || selected == i + 1 ? "#123456" : "#ffffff")"##,
            [5, 1],
        ),
        (
            -1,
            r#"      for i in range(3) key=i:
        column:
          if selected == i + offset:
            text "hit""#,
            [-1, 10],
        ),
        (
            -1,
            r#"      list virtualized=true height=96 width=200 estimated-item-height=24:
        for i in range(3) key=i:
          text (selected == i + offset ? "on" : "off") height=24"#,
            [-1, 10],
        ),
        (
            1,
            r#"      for i in range(4) key=i:
        if selected == i:
          column:
            text "hit"
        else:
          column width=(offset + 50):
            text selected.toString()
      for i in [3,4] key=i:
        text (selected == i ? "on" : "off")"#,
            [1, 2],
        ),
    ] {
        let mut pair = sessions(&format!(
            r#"component App:
  state selected = {initial}
  state offset = 0
  action pick(id: number):
    selected = id
  action move:
    offset = 10
  view:
    column:
{body}
"#
        ));
        if changes[0] == initial {
            step(&mut pair, 1, &[]);
        } else {
            step(&mut pair, 0, &[Value::Number(changes[0] as f64)]);
        }
        step(&mut pair, 0, &[Value::Number(changes[1] as f64)]);
    }
}

#[test]
fn comparisons_with_a_shared_outer_item_keep_no_string_per_inner_row() {
    let mut pair = sessions(
        r#"component App:
  state words: string[] = []
  state selected = ""
  action load(value: string):
    words = [value]
  action choose(value: string):
    selected = value
  view:
    column:
      for word, idx in words key=idx:
        column:
          for i in range(500) key=i:
            text (selected == word ? "yes" : "no")
"#,
    );
    let value = Value::str(&"x".repeat(1 << 20));
    let (_, bytes) = work_tests::allocation_work(|| {
        pair[0]
            .action(ActionsId(0), core::slice::from_ref(&value))
            .unwrap();
    });
    assert!(bytes < 64 << 20, "allocated {bytes} bytes");
    pair[1]
        .action(ActionsId(0), core::slice::from_ref(&value))
        .unwrap();
    compare_scene(pair.each_mut());
    step(&mut pair, 1, &[value]);
}

fn history(key: &str, body: &str, layout: &str) {
    let extra = if layout == "siblings" {
        "      for k in [0] key=k:\n        text \"header\"\n"
    } else {
        ""
    };
    let container = if layout == "window" {
        "list virtualized=true height=192 width=200 estimated-item-height=24"
    } else {
        "column"
    };
    let comparison = if key == "pos" { "pos" } else { "item.id" };
    let mut both = sessions(&format!(
        r#"type Item = {{ id: number, tag: number }}
component App:
  state items: Item[] = [Item(id=2, tag=1),Item(id=3, tag=2),Item(id=1, tag=3),Item(id=0, tag=2)]
  state selected = 2
  state other = 0
  derive label = selected
  action pick(id: number):
    selected = 3
    selected = id
  action replace(next: Item[]):
    items = next
  action flip:
    other = 1 - other
  action both:
    selected = 0
    other = 0
  view:
    {container}:
{extra}      for item, pos in items key={key}:
        column:
          text (selected == {comparison} ? "yes" : "no")
          {body}
component Label(value: string):
  view:
    text value
component Wrapper:
  slot
  view:
    column:
      children
"#
    ));
    let pick = |both: &mut [Session; 2], n| step(both, 0, &[Value::Number(n)]);
    for n in [2., 1., 0., -0., 2., 4., 5., 1.] {
        pick(&mut both, n);
    }
    for s in &mut both {
        assert!(s
            .action_with(ActionsId(0), &[Value::Number(3.)], |_, _| Err(
                CoreFault::BudgetExceeded
            ))
            .is_err());
    }
    compare_scene(both.each_mut());
    pick(&mut both, 3.);
    step(&mut both, 2, &[]);
    step(&mut both, 3, &[]);
    let mut seed = 41_u32;
    for ids in [
        &[2, 3, 1, 0][..],
        &[0, 2, 3, 1],
        &[0, 2, 2, 3],
        &[],
        &[1, 2, 0, 3],
    ] {
        let items = Value::list(
            ids.iter()
                .map(|&id| Value::record(vec![Value::Number(id as f64), Value::Number(3.)]))
                .collect(),
        );
        step(&mut both, 1, &[items]);
        for _ in 0..5 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            pick(&mut both, ((seed >> 16) % 5) as f64);
        }
    }
}

#[test]
fn generated_rows_and_edits_agree_with_ordinary_invalidation() {
    let programs = [
        ("item.id", r#"text (item.id != selected ? "away" : "here")"#),
        ("pos", r#"text (selected == pos ? "here" : "away")"#),
        ("pos", r#"text (selected == item.id ? "yes" : "no")"#),
        ("item.id", r#"text (selected > item.id ? "yes" : "no")"#),
        (
            "item.id",
            r#"text (selected == item.id + 1 ? "yes" : "no")"#,
        ),
        ("item.id", r#"text (selected == pos ? "here" : "away")"#),
        ("item.id", r#"text (selected == item.tag ? "hit" : "miss")"#),
        (
            "item.id",
            r#"text (selected == other ? "same" : "different")"#,
        ),
        (
            "item.id",
            r#"text ((other == 0 ? item.tag : item.id) == selected ? "yes" : "no")"#,
        ),
        ("item.id", "text other.toString()"),
        ("item.id", r#"text (other == item.id ? "also" : "no")"#),
        ("item.id", "Wrapper():\n            text selected.toString()\n          Wrapper()"),
        ("item.id", "for j in [1,2] key=(j + selected):\n            text j.toString()"),
        ("item.id", "for j in items key=j.id:\n            text (selected == j.id ? \"yes\" : \"no\")"),
        ("item.id", r#"text label.toString()"#),
        ("item.id", "Label(value=selected.toString())\n          Label(value=\"other\")"),
        (
            "item.id",
            "let status = selected.toString()\n          text status",
        ),
        (
            "item.id",
            "for flag, j in items.map(v => selected == v.id) key=j:\n            text (flag ? \"yes\" : \"no\")",
        ),
        (
            "item.id",
            "Label(value=(selected == item.id ? \"yes\" : \"no\"))\n          Label(value=\"other\")",
        ),
        ("item.id", "if selected == 1:\n            text \"all\""),
        (
            "item.id",
            "if other == 0:\n            text selected.toString()",
        ),
        (
            "item.id",
            "for j in range(3) key=j:\n            text (selected == j ? \"yes\" : \"no\")",
        ),
        (
            "item.id",
            "for j in range(selected + 1) key=j:\n            text j.toString()",
        ),
        (
            "item.id + 1",
            "text (selected == item.id ? \"yes\" : \"no\")",
        ),
    ];
    std::thread::scope(|scope| {
        for batch in programs.chunks(3) {
            scope.spawn(move || {
                for &(key, body) in batch {
                    for layout in ["kept", "siblings", "window"] {
                        history(key, body, layout);
                    }
                }
            });
        }
    });
}

#[test]
fn recycled_rows_follow_the_outer_key_and_keep_the_column_dependency() {
    let mut both = sessions(
        r#"component App:
  state active = 1
  state col = 0
  state show = true
  action pick(n: number):
    active = n
  action next:
    col = 1 - col
  action toggle:
    show = !show
  view:
    column:
      if show:
        list virtualized=true estimated-item-height=24 width=200 height=96 testId="port":
          for r in range(120) key=r:
            row height=24:
              for c in [0,1] key=c:
                text (active == r && col == c ? "yes" : "no")
"#,
    );
    for base in [0, 60, 4, 85, 0] {
        let offset = f64::from(base * 24);
        for _ in 0..2 {
            let results = both.each_mut().map(|s| {
                let f = s.report_window(s.target("port").unwrap(), offset).unwrap();
                (f.measured, f.maximum, f.offset, f.edge)
            });
            assert_eq!(results[0], results[1]);
            compare_scene(both.each_mut());
        }
        step(&mut both, 0, &[Value::Number(f64::from(base + 1))]);
        #[cfg(debug_assertions)]
        let before = both
            .each_ref()
            .map(|s| s.core().table_work().read().rows_rendered);
        step(&mut both, 0, &[Value::Number(f64::from(base + 2))]);
        #[cfg(debug_assertions)]
        {
            let [a, b] = core::array::from_fn(|i| {
                both[i].core().table_work().read().rows_rendered - before[i]
            });
            assert_eq!(a, 2, "at {offset}");
            assert!(a < b, "visited {a} and {b} at {offset}");
        }
        step(&mut both, 1, &[]);
        step(&mut both, 2, &[]);
        step(&mut both, 0, &[Value::Number(65.)]);
        step(&mut both, 2, &[]);
    }
}

#[test]
fn typed_keys_and_duplicate_occurrences() {
    for (items, ty, initial, values) in [
        (
            "[0,1,2]",
            "number",
            "1",
            vec![Value::Number(-0.), Value::Number(2.), Value::Number(0.)],
        ),
        (
            "[true,false]",
            "bool",
            "true",
            vec![Value::Bool(false), Value::Bool(true)],
        ),
        (
            r#"["a","b","a"]"#,
            "string",
            r#""a""#,
            vec![Value::str("b"), Value::str("a")],
        ),
        (
            r#"["n:0","a:/","é","é"]"#,
            "string",
            r#""n:0""#,
            vec![Value::str("é"), Value::str("é"), Value::str("a:/")],
        ),
    ] {
        for beside in ["", "      for j in [5] key=j:\n        text j.toString()\n"] {
            let mut both = sessions(&format!(
                r#"component App:
  state selected = {initial}
  action choose(n: {ty}):
    selected = n
  view:
    column:
{beside}      for i in {items} key=i:
        row:
          text (selected == i ? "on" : "off")
"#
            ));
            for value in &values {
                step(&mut both, 0, core::slice::from_ref(value));
            }
            for invalid in [Value::Number(f64::NAN), Value::NONE] {
                for s in &mut both {
                    assert!(s
                        .action(ActionsId(0), core::slice::from_ref(&invalid))
                        .is_err());
                }
                compare_scene(both.each_mut());
            }
        }
    }
}

#[test]
fn the_proof_includes_late_arguments_and_unexecuted_branches() {
    let mut mismatches = Vec::new();
    for (extra, expected) in [
        ("text (i == selected ? \"yes\" : \"no\")", true),
        (
            "let on = selected == i\n          text (on ? \"on\" : \"off\")",
            true,
        ),
        (
            "for j in [0,1].map(n => n + 2) key=j:\n            text j.toString()",
            false,
        ),
        ("button \"hit\" press=pick(i)", true),
        ("text performanceNow().toString()", false),
        (
            "for j in [1,2].filter(n => n > 1) key=j:\n            text j.toString()",
            false,
        ),
        (
            "Choice(choose=pick(i))\n          Choice(choose=pick(i))",
            true,
        ),
        (
            "Choice(choose=pick(selected))\n          Choice(choose=pick(i))",
            false,
        ),
        ("button \"hit\" press=pick(selected)", false),
        ("if i > 5:\n            text selected.toString()", false),
        ("text (selected == i + 1 ? \"next\" : \"off\")", false),
        ("text (selected > i ? \"before\" : \"after\")", false),
        ("text (selected == j ? \"yes\" : \"no\")", false),
        ("text (label == i ? \"on\" : \"off\")", false),
        (
            "for j in [1,2] key=(j + selected):\n            text \"inner\"",
            false,
        ),
    ] {
        let p = contract::compile_at_tier(
            &format!(
                r#"component App:
  state selected = 0
  derive label = selected
  action pick(id: number):
    selected = id
  view:
    column:
      for i, j in [2,0,1] key=i:
        column:
          text (selected == i ? "active" : "rest")
          {extra}
component Choice(choose: action()):
  view:
    button "Go" press=choose
"#
            ),
            contract::ComponentTier::Frames,
        )
        .unwrap();
        if extra.starts_with("Choice") {
            assert_eq!(p.component_uses.len(), 2);
            assert_eq!(
                p.component_use_action(exact_plan::ComponentUseActionsId(0))
                    .curried
                    .len,
                1
            );
        }
        if selects(&p, 0) != expected {
            mismatches.push(extra);
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:?}");
}

fn selects(p: &Plan, which: usize) -> bool {
    let s = boot_selected(p, 1, Default::default(), "/", 0., FRAMES).unwrap();
    let state = s.state.as_ref().unwrap();
    let program = state.region.as_ref().unwrap().program::<{ u32::MAX }>();
    let forest = crate::links::forest(program).unwrap();
    let changes = BTreeMap::from([(0, Value::Number(1.))]);
    let mut image = Image::<false>::new(state, &changes);
    image.selecting = true;
    let (region, _) = p
        .regions
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == exact_plan::RegionKind::Each)
        .nth(which)
        .unwrap();
    forest.selected_keys(p, region as u32, &image).is_some()
}

#[test]
fn a_newly_visible_row_can_have_seen_a_pending_direct_write() {
    let mut both = sessions(
        r#"component App:
  state selected = 0
  action pick:
    selected = 2
  view:
    list virtualized=true estimated-item-height=24 height=192 width=200 testId="port":
      for i in range(120) key=i:
        text (selected == i ? "on" : "off") height=24 testId=`item-${i}`
"#,
    );
    for s in &mut both {
        assert!(s.target("item-50").is_none());
        s.set_slots_direct(&[(SlotsId(0), Value::Number(50.))]);
        s.report_window(s.target("port").unwrap(), 48. * 24.)
            .unwrap();
        let id = s.target("item-50").unwrap();
        assert_eq!(s.reader().get(id).unwrap().text, "on");
    }
    compare_scene(both.each_mut());
    for s in &mut both {
        s.action(ActionsId(0), &[]).unwrap();
        assert_eq!(
            s.reader().get(s.target("item-50").unwrap()).unwrap().text,
            "off"
        );
    }
    compare_scene(both.each_mut());
}

#[test]
fn rejecting_one_slot_does_not_hide_a_later_selection() {
    let mut both = sessions(
        r#"component App:
  state n = 0
  state selected = 0
  action count:
    n = n + 1
  action pick:
    selected = 1
  action reset:
    selected = 0
    n = 0
  view:
    column:
      for i in range(8) key=i:
        row:
          text n.toString()
          text (selected == i ? "on" : "off")
"#,
    );
    for (action, rows) in [(0, 8), (1, 2), (2, 8)] {
        let before = both[0].state.as_ref().unwrap().evaluations;
        step(&mut both, action, &[]);
        assert_eq!(
            both[0].state.as_ref().unwrap().evaluations - before,
            rows * 3
        );
    }
}

#[test]
fn only_a_settled_header_adds_a_changed_cell() {
    let mut p = contract::compile(
        r#"component App:
  state selected = 0
  derive title = selected == 0 ? "All" : "One"
  action pick:
    selected = 1
  view:
    column:
      text title testId="title"
      for i in range(24) key=i:
        column:
          text (selected == i ? "on" : "off")
"#,
    )
    .unwrap();
    for (unsettled, expected) in [(true, 5), (false, 50)] {
        p.derives[0].unsettled = unsettled;
        let mut both = ordinary_pair(&p);
        let before = both[0].state.as_ref().unwrap().evaluations;
        step(&mut both, 0, &[]);
        let s = &both[0];
        assert_eq!(
            s.reader().get(s.target("title").unwrap()).unwrap().text,
            "One"
        );
        assert_eq!(s.state.as_ref().unwrap().evaluations - before, expected);
    }
}

#[test]
fn a_cold_handler_page_waits_for_the_first_selection_change() {
    for beside in ["", "      for j in [4] key=j:\n        text j.toString()\n"] {
        let p = contract::compile(&format!(
            r#"component App:
  state selected = 0
  state items: number[] = []
  action pick(id: number):
    selected = id
  action load:
    items = range(3)
  view:
    column:
{beside}      for i in items key=i:
        button press=pick(i):
          text (selected == i ? "on" : "off")
"#,
        ))
        .unwrap();
        let mut both = paged_pair(p);
        step(&mut both, 1, &[]);
        assert_eq!(both[0].plan.code_cache_pages(), 1, "{beside}");
        step(&mut both, 0, &[Value::Number(1.)]);
        assert_eq!(both[0].plan.code_cache_pages(), 2);
    }
}

fn tabbed(source: &str) -> Session {
    let p = contract::compile(source).unwrap();
    assert!(crate::tabs::tab_panels(&p) > 0);
    let links = crate::Links {
        regions: Some(crate::TAB_REGIONS),
        columns: Some(&crate::TAB_COLUMNS),
        ..crate::DYNAMIC
    };
    boot_selected(&p, 1, Constraints::new(240 * 64, 192 * 64), "/", 0., links).unwrap()
}

#[test]
fn a_tab_in_one_row_opens_the_waiting_panel_in_another() {
    let mut s = tabbed(
        r#"component App:
  state selected = 0
  action pick:
    selected = 1
  view:
    main navigationKey=`${selected}` navigationBack="back":
      column role="tablist":
        for i in [0,1,2] key=i:
          button role="tab" aria-controls=`p${i == 0 ? 0 : 3 - i}` aria-selected=(selected == i) aria-label="Choose" height=24
          column role="tabpanel" id=`p${i}` position="static":
            view navigationKey=`${i == 0 ? 0 : 3 - i}` testId=`body-${i}` height=24
          text (selected == i ? "on" : "off")
        for j in [3] key=j:
          text j.toString()
"#,
    );
    assert_eq!(s.keeps_rows(), Some(false));
    assert!(s.target("body-0").is_some());
    assert!(s.target("body-2").is_none());
    s.action(ActionsId(0), &[]).unwrap();
    assert!(s.target("body-2").is_some());
    assert!(s.target("body-1").is_none());
}

#[test]
fn tabbed_rows_and_windows_can_narrow_a_selection() {
    for parent in [
        "list virtualized=true estimated-item-height=24 height=192 width=200",
        "column",
    ] {
        let mut s = tabbed(&format!(
            r#"component App:
  state selected = 0
  action pick:
    selected = 1
  view:
    main navigationKey="none" navigationBack="back":
      {parent}:
        for i in range(24) key=i:
          column role="tabpanel" position="static" id=`p${{i}}` height=24:
            text (selected == i ? "on" : "off") testId=`body-${{i}}`
"#,
        ));
        let before = s.state.as_ref().unwrap().evaluations;
        #[cfg(debug_assertions)]
        let rendered = s.core().table_work().read().rows_rendered;
        s.action(ActionsId(0), &[]).unwrap();
        let work = s.state.as_ref().unwrap().evaluations - before;
        assert_eq!(
            s.reader().get(s.target("body-1").unwrap()).unwrap().text,
            "on"
        );
        if parent == "column" {
            assert_eq!(work, 4);
        } else {
            #[cfg(debug_assertions)]
            assert_eq!(s.core().table_work().read().rows_rendered - rendered, 2);
        }
    }
}

#[test]
fn the_key_must_belong_to_this_loop() {
    for (key, expected) in [("i", false), ("j", true)] {
        let p = contract::compile(&format!(
            r#"component App:
  state selected = 0
  view:
    column:
      for i in [5,6] key=i:
        column:
          for j in [0] key={key}:
            text (selected == j ? "on" : "off")
"#,
        ))
        .unwrap();
        assert_eq!(selects(&p, 1), expected, "{key}");
    }
}

#[test]
fn a_key_can_follow_several_fields() {
    for (field, expected) in [("id", true), ("tag", false)] {
        let p = contract::compile(&format!(
            r#"type Meta = {{ id: number, tag: number }}
type Item = {{ meta: Meta }}
component App:
  state selected = 0
  state items = [Item(meta=Meta(id=0, tag=1))]
  view:
    column:
      for item in items key=item.meta.id:
        text (selected == item.meta.{field} ? "on" : "off")
"#,
        ))
        .unwrap();
        assert_eq!(selects(&p, 0), expected, "{field}");
    }
}

#[test]
fn row_initializers_are_reads_even_when_the_slot_is_already_live() {
    for (seed, expected) in [("selected", false), ("i", true)] {
        let p = contract::compile_inline(&format!(
            r#"component App:
  state selected = 0
  view:
    column:
      for i in range(3) key=i:
        column:
          text (selected == i ? "on" : "off")
          Counter(seed={seed})
component Counter(seed: number):
  state count = seed
  view:
    text count.toString()
"#,
        ))
        .unwrap();
        assert!(p.slots.iter().any(|slot| slot.owner.is_some()));
        assert_eq!(selects(&p, 0), expected, "{seed}");
    }
}

#[test]
fn a_mixed_local_write_reaches_a_third_row() {
    for beside in ["", "      for j in [4] key=j:\n        text j.toString()\n"] {
        let mut both = sessions(&format!(
            r#"component App:
  state selected = 0
  action pick:
    selected = 1
  view:
    column:
{beside}      for i in range(6) key=i:
        column:
          text (selected == i ? "on" : "off")
          Counter(id=i, choose=pick)
component Counter(id: number, choose: action()):
  state count = 0
  action bump:
    count = count + 1
    choose()
  view:
    button press=bump testId=`add-${{id}}`:
      text count.toString() testId=`count-${{id}}`
"#,
        ));
        assert_eq!(both[0].keeps_rows(), Some(beside.is_empty()));
        let visits = both.each_mut().map(|s| {
            let before = s.state.as_ref().unwrap().evaluations;
            s.dispatch(s.target("add-4").unwrap(), EventKind::Press, None)
                .unwrap();
            assert_eq!(
                s.reader().get(s.target("count-4").unwrap()).unwrap().text,
                "1"
            );
            assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(1.)));
            s.state.as_ref().unwrap().evaluations - before
        });
        compare_scene(both.each_mut());
        assert_eq!(visits[0], visits[1]);
    }
}

#[test]
fn external_reads_in_a_handler_prevent_selection() {
    let allowed = ["i", "reply", "pending(saved) ? 1 : 0", "props"].map(|arg| {
        let input = if arg == "props" { "i" } else { arg };
        let mut p = contract::compile(&format!(
            r#"component App:
  state selected = 0
  resource reply = read(false) as shape number
  mutation saved as shape number parallel
  action pick(id: number):
    selected = id
  view:
    column:
      for i in range(3) key=i:
        button press=pick({input}):
          text (selected == i ? "on" : "off")
"#,
        ))
        .unwrap();
        if arg == "props" {
            let mut body = exact_plan::asm::Asm::new();
            body.native_props(0);
            let code = body.finish();
            let arg = p.handlers[0].args.start as usize;
            p.args[arg].expr = exact_plan::Code {
                offset: p.code_len() as u32,
                len: code.len() as u32,
            };
            p.code.to_mut().extend(code);
        }
        selects(&p, 0)
    });
    assert_eq!(allowed, [true, false, false, false]);
}

#[test]
fn a_loop_cannot_see_what_an_enclosing_prop_reads() {
    for (label, expected) in [("value.toString()", false), ("i.toString()", true)] {
        let mut p = contract::compile_at_tier(
            &format!(
                r#"component App:
  state selected = 0
  view:
    column:
      Outer(value=selected)
      Outer(value=1)
component Outer(value: number):
  view:
    column:
      for i in range(3) key=i:
        column:
          text (value == i ? "on" : "off")
          text {label}
"#,
            ),
            contract::ComponentTier::Frames,
        )
        .unwrap();
        assert_eq!(p.component_uses.len(), 2);
        // Keep the label's prop read independent of the direct slot comparison.
        let code = p
            .bindings
            .iter()
            .map(|b| b.expr)
            .find(|&code| {
                exact_plan::bytecode::instructions_of(p.code_at(code))
                    .flatten()
                    .any(|op| op.op == exact_plan::Opcode::Eq)
            })
            .unwrap();
        let start = code.offset as usize;
        assert_eq!(p.code(code)[0], exact_plan::Opcode::LoadDerive as u8);
        let mut load = exact_plan::asm::Asm::new();
        load.load_slot(SlotsId(0));
        p.code.to_mut()[start..start + 5].copy_from_slice(&load.finish()[..5]);
        assert_eq!(selects(&p, 0), expected, "{label}");
    }
}

#[test]
fn a_selected_offset_keeps_its_projection() {
    let mut both = sessions(
        r#"component App:
  state selected = 0
  task animate mount:
    every(8, advance)
  action advance:
    selected = selected + 1
  view:
    column width=180 height=100 position="relative" overflow="hidden":
      for i in [0,1,2] key=i:
        box position="absolute" left=(selected == i ? 10 : 0) top=(i * 10) width=8 height=8
"#,
    );
    for s in &mut both {
        s.project_positions(|id| Some(id.slot)).unwrap();
        s.advance(8.).unwrap();
        s.run_due().unwrap();
    }
    for revision in 1..=2 {
        let [fast, ordinary] = both.each_ref().map(Session::presentation_offsets);
        let (version, offsets) = ordinary.unwrap();
        assert_eq!(version, revision);
        assert_eq!(offsets[0].1, -10);
        assert_eq!(offsets[revision as usize].1, 10);
        assert_eq!(fast, ordinary);
        compare_scene(both.each_mut());
        if revision == 1 {
            for s in &mut both {
                s.action(ActionsId(0), &[]).unwrap();
            }
        }
    }
}

#[test]
fn a_third_row_and_its_nested_loop_see_other_changes_in_the_same_turn() {
    for (declaration, extra, read, expected) in [
        ("", "", "performanceNow()", "12"),
        (
            "resource reply = read(selected) as shape number",
            "",
            "pending(reply)",
            "true",
        ),
        (
            "mutation saved as shape number parallel",
            "send saved = save()",
            "pending(saved)",
            "true",
        ),
        ("derive title = selected + 10", "", "title", "11"),
        ("derive elapsed = performanceNow()", "", "elapsed", "12"),
    ] {
        let mut p = contract::compile(&format!(
            r#"component App:
  state selected = 0
  {declaration}
  action pick:
    selected = 1
    {extra}
  view:
    column:
      for i in range(4) key=i:
        row:
          text (selected == i ? "on" : "off")
          text {read}.toString() testId=`item-${{i}}`
          column:
            for j in [5,6] key=j:
              text {read}.toString() testId=`inner-${{i}}-${{j}}`
"#,
        ))
        .unwrap();
        if matches!(read, "title" | "elapsed") {
            p.derives[0].unsettled = false;
        }
        let mut both = ordinary_pair(&p);
        for s in &mut both {
            if read == "pending(reply)" {
                let call = s.take_calls().pop().unwrap();
                s.settle_work(call.capability, Some(Value::Number(9.)))
                    .unwrap();
            }
            if matches!(read, "performanceNow()" | "elapsed") {
                s.advance(12.).unwrap();
            }
            assert_ne!(
                s.reader().get(s.target("item-3").unwrap()).unwrap().text,
                expected
            );
        }
        compare_scene(both.each_mut());
        step(&mut both, 0, &[]);
        for name in ["item-3", "inner-3-6"] {
            let s = &both[0];
            assert_eq!(
                s.reader().get(s.target(name).unwrap()).unwrap().text,
                expected,
                "{read}"
            );
        }
    }
}

#[test]
fn a_surface_argument_sees_the_selection_in_every_mounted_row() {
    let p = contract::compile(
        r#"component App:
  state selected = 0
  action pick:
    selected = 1
  view:
    column:
      for i in range(4) key=i:
        row:
          text (selected == i ? "on" : "off")
          canvas surface=chart(selected) width=10 height=10
"#,
    )
    .unwrap();
    let mut both = ordinary_pair(&p);
    step(&mut both, 0, &[]);
    let [fast, ordinary] = both.each_ref().map(|s| {
        let root = s.reader().node_at(0).unwrap().id;
        s.evaluate_canvas_surfaces(&[root], &BTreeSet::from(["chart".into()]))
    });
    assert_eq!(fast, ordinary);
    assert_eq!(fast.len(), 4);
    assert!(fast.iter().all(|args| args.3 == [Value::Number(1.)]));
    assert!(!selects(&p, 0));
}

#[test]
fn a_component_derive_reads_an_uncompared_argument_inside_its_own_loop() {
    let p = contract::compile_at_tier(
        r#"component App:
  state selected = 0
  action pick:
    selected = 1
  view:
    column:
      for i in range(4) key=i:
        row:
          text (selected == i ? "on" : "off")
          Card(value=selected)
          Card(value=i)
component Card(value: number):
  derive label = value + 1
  view:
    column:
      for j in [0,1] key=j:
        text label.toString()
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(p.component_uses.len(), 2);
    assert!(p.derives.iter().any(|d| d.owner.is_some()));
    let mut both = ordinary_pair(&p);
    step(&mut both, 0, &[]);
    assert!(!selects(&p, 0));
}

// Keep the first press argument and the unentered branch, if any, on a separate code page.
fn paged_pair(mut p: Plan) -> [Session; 2] {
    assert!(p.code_len() < 64 * 1024);
    p.code.to_mut().resize(64 * 1024, 0);
    let mut page = |code: &mut exact_plan::Code| {
        let start = code.offset as usize;
        let body = p.code[start..start + code.len as usize].to_vec();
        code.offset = p.code.len() as u32;
        p.code.to_mut().extend(body);
    };
    page(&mut p.args[p.handlers[0].args.start as usize].expr);
    if let Some(hidden) = p
        .regions
        .iter()
        .find(|r| r.kind == exact_plan::RegionKind::When)
    {
        let node = p
            .nodes
            .iter()
            .find(|n| n.arm == Some(exact_plan::ArmsId(hidden.arms.start)))
            .unwrap();
        page(&mut p.bindings.to_mut()[node.bindings.start as usize].expr);
    }
    p.code.to_mut().resize(80 * 1024, 0);
    let mut admitted = Admitted::<true, { u32::MAX }>::new(&p, crate::tests::DYNAMIC).unwrap();
    let cold = Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&p.encode()).unwrap();
    assert!(cold.is_code_paged());
    admitted.plan = crate::PlanRef::new(cold);
    let mut both = core::array::from_fn(|_| admitted.boot(1, Default::default(), "/", 0.).unwrap());
    both[1].state.as_mut().unwrap().disable_selection = true;
    compare_scene(both.each_mut());
    assert_eq!(both[0].plan.code_cache_pages(), 1);
    both
}

#[test]
fn rejected_loops_leave_handlers_and_unentered_arms_cold() {
    for (count, subject, op, declaration, action, advance) in [
        (50, "[0,1,2]", ">", "", "", false),
        (1, "range(selected + 1)", "==", "", "", false),
        (1, "[0,1,2]", "==", "", "", true),
        (
            1,
            "[0,1,2]",
            "==",
            "resource reply = read(selected) as shape number",
            "",
            false,
        ),
        (
            1,
            "[0,1,2]",
            "==",
            "mutation saved as shape number",
            "send saved = save()",
            false,
        ),
    ] {
        let body = format!(
            r#"      for i in {subject} key=i:
        button press=pick(i):
          if i > 5:
            text "hidden"
          text (selected {op} i ? "on" : "off")
"#
        );
        let p = contract::compile(&format!(
            r#"component App:
  state selected = 2
  {declaration}
  action pick(id: number):
    selected = id
    {action}
  view:
    column:
      for j in [5] key=j:
        text "header"
{}"#,
            body.repeat(count)
        ))
        .unwrap();
        let mut both = paged_pair(p);
        assert_eq!(both[0].keeps_rows(), Some(false));
        if advance {
            for s in &mut both {
                s.advance(12.).unwrap();
            }
        }
        step(&mut both, 0, &[Value::Number(1.)]);
        assert_eq!(
            both[0].plan.code_cache_pages(),
            1,
            "{subject} {op} {advance} {declaration}"
        );
    }
}

#[test]
fn a_framed_timer_can_change_a_local_and_the_selection_together() {
    let mut p = contract::compile_at_tier(
        r#"component App:
  state selected = 0
  action pick:
    selected = 1
  task tick mount:
    after(8, pick)
  view:
    column:
      for i in [3,0,1] key=i:
        row:
          text (selected == i ? "on" : "off")
          Counter(id=i, choose=pick)
      Counter(id=4, choose=pick)
component Counter(id: number, choose: action()):
  state count = 0
  action bump:
    count = count + 1
    choose()
  view:
    button press=bump:
      text count.toString() testId=`count-${id}`
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    // Contract rejects a task under a loop. Exercise the equivalent framed plan.
    p.timers[0].action = p.handlers[0].action;
    p.component_def_timers
        .push(exact_plan::ComponentDefTimersRow {
            def: p.component_uses[0].def,
            timers: exact_plan::TimersRange { start: 0, len: 1 },
        });
    let p = Plan::decode(&p.encode()).unwrap();
    let mut both = ordinary_pair(&p);
    for s in &mut both {
        s.advance(8.).unwrap();
    }
    for _ in 0..4 {
        for s in &mut both {
            s.run_due().unwrap();
        }
        compare_scene(both.each_mut());
    }
    for s in &both {
        assert_eq!(
            s.reader().get(s.target("count-3").unwrap()).unwrap().text,
            "1"
        );
        assert_eq!(s.slot(SlotsId(0)), Some(&Value::Number(1.)));
    }
}

#[test]
fn a_subject_change_replaces_items_even_when_the_keys_stand() {
    let mut both = sessions(
        r#"type Item = { id: number, label: string }
component App:
  state selected = 0
  action pick:
    selected = 1
  view:
    column:
      for j in [5] key=j:
        text "header"
      for item in range(3).map(i => Item(id=i, label=selected.toString())) key=item.id:
        row:
          text (selected == item.id ? "on" : "off")
          text item.label testId=`label-${item.id}`
"#,
    );
    assert_eq!(both[0].keeps_rows(), Some(false));
    step(&mut both, 0, &[]);
    let s = &both[0];
    assert_eq!(
        s.reader().get(s.target("label-2").unwrap()).unwrap().text,
        "1"
    );
}
