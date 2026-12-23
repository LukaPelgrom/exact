use super::*;

#[test]
fn streaming_chat_list_10k_rows_measures_one_dirty_row_with_zero_whole_invalidations() {
    const CHAT_DOC: &str = r#"type Msg = {
  id: number,
  body: string,
  has_widget: bool,
}
component App:
  state messages: Msg[] = []
  state stream_tail = ""
  action set_messages(m: Msg[]):
    messages = m
  action append_token(tok: string):
    stream_tail = tok
  view:
    list listStyle="none" virtualized=true scrollFollowEnd=true estimated-item-height=24 height=96 width=160 testId="chat":
      for m in messages key=m.id:
        view testId=`msg-${m.id}`:
          if m.has_widget:
            text stream_tail height=24
          else:
            text m.body height=24
"#;
    let p = Plan::decode(&contract::compile(CHAT_DOC).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 96 * 64)).unwrap();
    let id = s.target("chat").unwrap();

    let msg = |i: i32, body: &str, has_widget: bool| {
        Value::record(vec![
            Value::Number(f64::from(i)),
            Value::str(body),
            Value::Bool(has_widget),
        ])
    };
    let n = 10_000i32;
    let mut rows: Vec<Value> = (0..n)
        .map(|i| msg(i, "earlier message", i == n - 1))
        .collect();
    s.action(ActionsId(0), &[Value::list(rows.clone())])
        .unwrap();
    let end = s.window_position(id).unwrap().1;
    settle(&mut s, id, end);

    let base_whole = s.list(id).unwrap().whole_invalidations;
    // Stream 10 tokens into the tail row via `stream_tail`: only 1 mounted row reads
    // `stream_tail`, so 0 whole-index invalidations happen and only 1 dirty row renders.
    for step in 1..=10 {
        let render_before = s.core().table_work().read().rows_rendered;
        s.action(ActionsId(1), &[Value::str(&format!("token {step}"))])
            .unwrap();
        let rendered = s.core().table_work().read().rows_rendered - render_before;
        if cfg!(debug_assertions) {
            assert_eq!(
                rendered, 1,
                "streaming token {step} rendered {rendered} rows"
            );
        }
        assert_eq!(
            s.list(id).unwrap().whole_invalidations,
            base_whole,
            "streaming token {step} must not invalidate the entire 10k SizeIndex"
        );
        let at = s.window_position(id).unwrap().0;
        let _ = s.report_window(id, at).unwrap();
        assert_eq!(s.list(id).unwrap().whole_invalidations, base_whole);
    }

    // Appending a new chat message also preserves all 10,000 surviving measured heights
    // with 0 whole-index invalidations and follows the end automatically.
    let before_max = s.window_position(id).unwrap().1;
    rows.push(msg(n, "brand new reply", false));
    s.action(ActionsId(0), &[Value::list(rows)]).unwrap();
    assert_eq!(
        s.list(id).unwrap().whole_invalidations,
        base_whole,
        "appending a chat row must not trigger whole-index invalidation"
    );
    let (after_offset, after_max) = s.window_position(id).unwrap();
    assert!(after_max > before_max, "extent grew on append");
    assert!(
        (after_offset - after_max).abs() <= 1.0,
        "scrollFollowEnd keeps offset ({after_offset}) pinned to end ({after_max})"
    );
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_bottom_padding_does_not_evict_a_loaded_return_row() {
    let source = r#"component App
  state offset = 0
  state page = 0
  action moved(x: number, y: number)
    offset = y
    page = 1
  view
    list listStyle="none" scroll=moved virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=4 padding-bottom=8 testId="window"
      for i in range(135) key=`${page}-${i}`
        view height=36
"#;
    for padding in [0, 7, 8, 9, 35, 36, 37, 72] {
        let text = source.replace("padding-bottom=8", &format!("padding-bottom={padding}"));
        let plan = contract::compile(&text).unwrap();
        for (initial, step_back) in [(0., 600.), (16., 728.)] {
            let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 728 * 64)).unwrap();
            let id = s.target("window").unwrap();
            settle(&mut s, id, 0.);
            let end = s.window_position(id).unwrap().1;
            for step in 1..=6 {
                settle(&mut s, id, initial + 600. * f64::from(step));
            }
            let before = rows(&s, id);
            assert_eq!(before.len(), 106);
            let renders = s.core().table_work().read().rows_rendered;
            for at in [end, end, end - step_back, end - 2. * step_back] {
                settle(&mut s, id, at);
                let mounted = rows(&s, id);
                assert_eq!(mounted.len(), before.len(), "padding {padding} at {at}");
                assert_eq!(mounted, before);
                assert_eq!(s.window_position(id).unwrap().0, at);
                assert!(s.window_quiet_interval(id).is_none());
            }
            assert_eq!(s.core().table_work().read().rows_rendered, renders);
            if padding == 8 {
                settle(&mut s, id, end - step_back);
                settle(&mut s, id, end);
                assert_eq!(rows(&s, id), before);
                if initial > 0. {
                    settle(&mut s, id, end - 0.5);
                    assert_eq!(rows(&s, id).len(), before.len(), "half-point return");
                    settle(&mut s, id, end);
                    assert_eq!(rows(&s, id), before);
                }
                // Move one row of height above the mounted span, keeping the
                // same extent. The widened window now needs an absent row.
                let list = s.list(id).unwrap();
                let measure = |i, height| {
                    let mut index = list.index.borrow_mut();
                    let token = index.measurement_token_at(i).unwrap();
                    assert!(index.set_measured_height_at(i, token, height).unwrap());
                };
                measure(28, 72.);
                measure(133, 18.);
                measure(134, 18.);
                let index = list.index.borrow();
                let window = list.row_window(&index, 728.).unwrap();
                let lead = list.lead_mult.map(|m| m * 728.);
                let wider = index
                    .window_led(list.offset, 728., [lead[0] + 8., lead[1]], [None, None])
                    .unwrap();
                assert_eq!(wider.overscan.start, 28);
                assert_eq!(window.overscan.start, 29);
                drop(index);
                measure(28, 36.);
                measure(133, 36.);
                measure(134, 36.);
                let moved = s.handler(id, exact_plan::EventKind::Scroll).unwrap();
                s.action(moved, &[Value::Number(0.), Value::Number(end)])
                    .unwrap();
                let keys = |s: &Session| {
                    let list = s.list(id).unwrap();
                    list.mounted
                        .iter()
                        .filter_map(|m| match m.child {
                            Child::Row(i) => Some(list.row(i).identity.clone()),
                            Child::Space(..) => None,
                        })
                        .collect::<Vec<_>>()
                };
                let expected: Vec<_> = (30..135).map(|i| format!("s:1-{i}")).collect();
                assert_eq!(keys(&s), expected);
                let replaced = rows(&s, id);
                assert_eq!(replaced.len(), 105, "no carry across key replacement");
                settle(&mut s, id, end);
                assert_eq!(rows(&s, id), replaced);
                settle(&mut s, id, end - 1.);
                assert_eq!(rows(&s, id), replaced);
                assert_eq!(keys(&s), expected);
            }
        }
    }
}

#[test]
fn equal_row_measurements_share_reads_but_retire_independently() {
    let mut held = MeasuredReads::default();
    let first = BTreeSet::from([1, 2]);
    held.record(0, &first);
    held.record(1, &first);
    held.record(2, &BTreeSet::from([2, 3]));
    let row = |i| held.rows.get(i).unwrap();
    assert!(Rc::ptr_eq(row(0), row(1)));
    assert_ne!(row(1), row(2));
    held.forget(0);
    assert_eq!(held.cells.get(1), Some(&1));
    held.forget(1);
    assert_eq!(held.cells.get(1), None);
    assert_eq!(held.cells.get(2), Some(&1));
    assert_eq!(held.cells.get(3), Some(&1));
}

#[test]
fn a_row_read_only_by_its_style_holds_one_set_of_readers() {
    let src = r#"component App:
  state selected = -1
  action select(i: number):
    selected = i
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window":
      for i in range(200) key=i:
        view height=24 background-color=(i == selected ? "red" : "blue")
"#;
    let p = contract::compile(src).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(120 * 64, 96 * 64)).unwrap();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    let list = s.list(id).unwrap();
    let mut count = 0;
    for m in list.mounted.iter() {
        if let Child::Row(i) = m.child {
            let (cell, style) = m.facts.style.as_ref().unwrap();
            assert!(m.facts.reads.is_empty());
            assert!(list.body_reads.contains(cell));
            assert_eq!(
                **list.measured_reads.rows.get(i as u64).unwrap(),
                style.reads
            );
            count += 1;
        }
    }
    assert!(count > 1);
    let before = s.core().table_work().read().rows_rendered;
    for i in [1, 2] {
        s.action(ActionsId(0), &[Value::Number(i as f64)]).unwrap();
        settle(&mut s, id, 0.);
    }
    if cfg!(debug_assertions) {
        assert_eq!(s.core().table_work().read().rows_rendered - before, 3);
    }
}

#[test]
fn changing_the_active_row_only_renders_the_two_changed_backgrounds() {
    let src = r#"component App:
  state items: number[] = []
  state cursor = 0
  state checked: number[] = []
  derive active = match items.at(cursor) { case some(item) => item, case none => -1 }
  action load(data: number[]):
    items = data
  action select(i: number):
    cursor = i
  action check(data: number[]):
    checked = data
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=240 width=160 testId="list":
      for i in items key=i:
        row height=24 background-color=(i == active ? "red" : checked.includes(i) && i > 1 ? "blue" : "white"):
          text (checked.includes(i) ? "yes" : "no") testId=`mark-${i}`
"#;
    let p = contract::compile(src).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 240 * 64)).unwrap();
    s.action(ActionsId(0), &[numbers(0..200)]).unwrap();
    let id = s.target("list").unwrap();
    settle(&mut s, id, 0.);
    let mounted = rows(&s, id);
    assert!(mounted.len() > 5);
    let select = |s: &mut Session, cursor: i32, count| {
        let before = s.core().table_work().read().rows_rendered;
        s.action(ActionsId(1), &[Value::Number(f64::from(cursor))])
            .unwrap();
        if cfg!(debug_assertions) {
            assert_eq!(s.core().table_work().read().rows_rendered - before, count);
        }
        settle(s, id, 0.);
        assert_eq!(rows(s, id), mounted);
    };
    for i in [1, 4, 0] {
        select(&mut s, i, 2);
    }
    select(&mut s, 180, 1);
    select(&mut s, 181, 0);
    select(&mut s, 0, 1);
    s.action(ActionsId(2), &[numbers(0..2)]).unwrap();
    for i in 0..3 {
        let mark = s.target(&format!("mark-{i}")).unwrap();
        assert_eq!(
            s.reader().get(mark).unwrap().text,
            if i < 2 { "yes" } else { "no" }
        );
    }
    select(&mut s, 1, 2);
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_edge_jump_returns_through_mounted_rows_only() {
    let source = r#"component App
  state offset = 0
  state page = 0
  action replace
    page = 1
  action moved(x: number, y: number)
    offset = y
  view
    list listStyle="none" scroll=moved virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=4 padding-bottom=8 testId="window"
      for i in range(135) key=`${page}-${i}`
        view height=36
"#;
    for (n, small_step) in [(135, false), (135, true), (500, false)] {
        let plan = contract::compile(&source.replace("135", &n.to_string())).unwrap();
        for direction in [-1., 1.] {
            let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 728 * 64)).unwrap();
            let id = s.target("window").unwrap();
            settle(&mut s, id, 0.);
            let end = s.window_position(id).unwrap().1;
            let edge = if direction < 0. { end } else { 0. };
            let at = |distance: f64| (edge + direction * distance).clamp(0., end);
            settle(&mut s, id, edge);
            assert_eq!(rows(&s, id).len(), if edge == 0. { 54 } else { 43 });
            for step in 1..=4 {
                settle(&mut s, id, at(1010. * f64::from(step)));
            }
            let prior = s.list(id).unwrap().mounted.clone();
            let before = rows(&s, id);
            assert!(before.len() > 62);
            let renders = s.core().table_work().read().rows_rendered;
            settle(&mut s, id, edge);
            let after = rows(&s, id);
            let limit = if n == 135 { 61 } else { 43 };
            let indices = |list: &List| {
                list.row_window(&list.index.borrow(), 728.)
                    .unwrap()
                    .segments
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
            };
            let mut landed = s.list(id).unwrap().clone();
            if n == 135 {
                let mounted = indices(&landed);
                let start = (at(1200.) - 4.) as usize;
                for i in start / 36..(start + 728).div_ceil(36) {
                    assert!(mounted.contains(&i), "missing row {i}");
                }
                // Only part of the extra band fits. A missing neighbor stops the extension.
                landed.mounted = prior.clone();
                Rc::make_mut(&mut landed.mounted).retain(|m| matches!(m.child, Child::Row(40..94)));
                assert_eq!(indices(&landed).len(), 54);
                let gap = if edge == 0. { 49 } else { 85 };
                Rc::make_mut(&mut landed.mounted).retain(|m| m.child != Child::Row(gap));
                assert_eq!(indices(&landed).len(), 49);
                // A collapsed neighbor spends no slot. Once positive, it stops the run again.
                let token = landed.index.borrow().measurement_token_at(gap).unwrap();
                for (height, count) in [(0., 53), (36., 49)] {
                    assert!(landed
                        .index
                        .borrow_mut()
                        .set_measured_height_at(gap, token, height)
                        .unwrap());
                    let kept = indices(&landed);
                    assert_eq!(kept.len(), count);
                    assert!(!kept.contains(&gap));
                }
            }
            assert_eq!(after.len(), limit, "{n} rows at {edge}");
            let new_rows = after.difference(&before).count();
            if cfg!(debug_assertions) {
                assert_eq!(
                    s.core().table_work().read().rows_rendered - renders,
                    new_rows as u64
                );
            }
            let opening = if edge == 0. { 0..43 } else { n - 43..n };
            let needed = opening
                .filter(|&i| !prior.iter().any(|m| m.child == Child::Row(i)))
                .count();
            assert_eq!(new_rows, needed);
            settle(&mut s, id, edge);
            assert_eq!(rows(&s, id), after);
            assert!(s.window_quiet_interval(id).is_none());
            if small_step {
                settle(&mut s, id, at(12.));
                assert!(s.list(id).unwrap().jump_buffer.is_none());
                assert!(rows(&s, id).len() <= 43);
                continue;
            }
            s.action(ActionsId(0), &[]).unwrap();
            assert_eq!(rows(&s, id).len(), 43, "replaced all keys");
            // A replacement without surviving keys anchors to the first row past the inset.
            assert_eq!(s.window_position(id).unwrap().0, edge.max(4.));
        }
    }
}

#[test]
fn same_height_on_a_new_branch_subscribes_to_its_inputs() {
    let src = r#"component App:
  state values: number[] = []
  state second = false
  state firstHeight = 24
  state secondHeight = 24
  action load(data: number[]):
    values = data
  action switchBranch:
    second = !second
  action grow:
    secondHeight = 36
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=240 width=160 testId="list":
      for i in values key=i:
        view height=(second ? secondHeight : firstHeight) testId=`row-${i}`
"#;
    let p = contract::compile(src).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 240 * 64)).unwrap();
    s.action(ActionsId(0), &[numbers(0..50)]).unwrap();
    let id = s.target("list").unwrap();
    settle(&mut s, id, 0.);
    let row = s.target("row-0").unwrap();
    for (action, expected) in [(1, 24.), (2, 36.), (1, 24.)] {
        s.action(ActionsId(action), &[]).unwrap();
        settle(&mut s, id, 0.);
        assert_eq!(s.reader().get(row).unwrap().frame()[3], expected);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_fine_scroll_releases_rows_as_new_ones_arrive() {
    let source = r#"component App
  state offset = 0
  action moved(x: number, y: number)
    offset = y
  view
    list listStyle="none" scroll=moved virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=4 padding-bottom=8 testId="window"
      for i in range(2000) key=i
        view height=36
"#;
    let plan = contract::compile(source).unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 728 * 64)).unwrap();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    let mut at = 12004.;
    settle(&mut s, id, at);
    let range = |s: &Session| {
        let mut indices = s
            .list(id)
            .unwrap()
            .mounted
            .iter()
            .filter_map(|row| match row.child {
                Child::Row(i) => Some(i),
                _ => None,
            });
        (indices.next().unwrap(), indices.next_back().unwrap() + 1)
    };
    for step in [12_f64, -12., 6., -6., 24., -24.] {
        // Fill both reserves before measuring the interior of the list.
        for _ in 0..16 {
            at += 300. * step.signum();
            settle(&mut s, id, at);
        }
        let mut exchanges = 0;
        for _ in 0..36 {
            let previous = range(&s);
            at += step;
            settle(&mut s, id, at);
            let (first, end) = range(&s);
            assert!(4. + 36. * first as f64 <= at - 1456.);
            assert!(4. + 36. * end as f64 >= at + 728. + 1456.);
            assert!(s.window_quiet_interval(id).is_none());
            assert_eq!(end - first, 106);
            if previous != (first, end) {
                assert_eq!(previous.0.abs_diff(first), 1);
                assert_eq!(previous.1.abs_diff(end), 1);
                exchanges += 1;
            }
        }
        assert_eq!(exchanges, step.abs() as usize);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_opening_burst_has_rows_before_the_engine_can_reply() {
    let source = r#"component App
  state offset = 0
  action moved(x: number, y: number)
    offset = y
  view
    list listStyle="none" scroll=moved virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=4 padding-bottom=8 testId="window"
      for i in range(135) key=i
        view height=36
"#;
    let plan = contract::compile(source).unwrap();
    for (edge, direction) in [(0., 1.), (4144., -1.)] {
        let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 728 * 64)).unwrap();
        let id = s.target("window").unwrap();
        settle(&mut s, id, edge);
        for nudge in [0., 0.5, 12.] {
            settle(&mut s, id, edge + direction * nudge);
            let current = super::super::revealed_tests::mounted_rows(&s, id);
            for distance in [600., 1200.] {
                let start = edge + direction * (nudge + distance) - 4.;
                for i in (start / 36.).floor() as usize..((start + 728.) / 36.).ceil() as usize {
                    assert!(
                        current.contains(&i),
                        "missing row {i} from {edge} after {nudge} and {distance}"
                    );
                }
            }
        }
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_opening_burst_bounds_work_and_uses_current_keys() {
    let source = r#"component App
  state offset = 0
  state page = 0
  state inset = 0
  action moved(x: number, y: number)
    offset = y
  action replace()
    page = 1
  action pad()
    inset = 8
  view
    list listStyle="none" scroll=moved virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=inset testId="window"
      for i in range(1200) key=`${page}-${i}`
        view height=36 testId=`cell-${page}-${i}`
"#;
    for (height, row, expected) in [
        (400, 36, 34),
        (728, 36, 54),
        (1100, 36, 65),
        (728, 20, 97),
        (728, 18, 108),
        (728, 4, 387 + 24),
        (728, 100, 15),
    ] {
        let src = source
            .replace("728", &height.to_string())
            .replace("36", &row.to_string());
        let plan = contract::compile(&src).unwrap();
        for at_end in [false, true] {
            let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, height * 64)).unwrap();
            let id = s.target("window").unwrap();
            let end = f64::from(1200 * row - height);
            let edge = if at_end { end } else { 0. };
            settle(&mut s, id, edge);
            assert_eq!(rows(&s, id).len(), expected, "{height} / {row} at {edge}");
            if at_end || height != 728 || row != 36 {
                continue;
            }
            s.action(ActionsId(1), &[]).unwrap();
            settle(&mut s, id, edge);
            assert!(s.target("cell-0-53").is_none());
            assert!(s.target("cell-1-53").is_some());
            s.action(ActionsId(2), &[]).unwrap();
            settle(&mut s, id, edge);
            assert!(s.list(id).unwrap().opening_reserve.is_none());
            assert_eq!(rows(&s, id).len(), 43);
        }
    }
}

#[test]
fn nearby_pictures_are_direct_fields_of_unconditional_rows() {
    const SOURCE: &str = r#"type Item = {
  id: number,
  url: string,
}
component App:
  state rows: Item[] = []
  action replace(values: Item[]):
    rows = values
  state seen = false
  action loaded:
    seen = true
  action failed(message: string):
    seen = false
  view:
    list listStyle="none" virtualized=true estimated-item-height=80 height=128 width=160 testId="list":
      for item in rows key=item.id:
        column height=80 width=160:
          image item.url width=140 height=64
"#;
    for (expression, admitted) in [
        ("item.url", true),
        ("\"https://example.org/poster\"", false),
        ("`https://example.org/${item.id}`", false),
        ("item.url loading=\"lazy\"", false),
        (
            "item.url display=(item.id > 0 ? \"flex\" : \"none\")",
            false,
        ),
        ("item.url\n          image item.url loading=\"lazy\"", false),
        ("item.url opacity=0", false),
        ("item.url load=loaded", false),
        ("item.url error=failed", false),
        ("item.url display=\"none\"", false),
        (
            "item.url\n          if item.id > 50:\n            image item.url loading=\"lazy\"",
            false,
        ),
        ("ancestor", false),
        ("conditional", false),
    ] {
        let source = if expression == "ancestor" {
            SOURCE.replace("column height=80", "column opacity=0 height=80")
        } else if expression == "conditional" {
            SOURCE.replace(
                "image item.url",
                "if item.id >= 0:\n            image item.url",
            )
        } else {
            SOURCE.replace("item.url", expression)
        };
        let p = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut links = crate::DYNAMIC;
        links.property_mask |= crate::IMAGES | crate::IMAGE_ERRORS;
        let mut s =
            crate::boot_selected(&p, 1, Constraints::new(160 * 64, 128 * 64), "/", 0., links)
                .unwrap();
        let id = s.target("list").unwrap();
        let urls = (0..100)
            .map(|n| format!("https://example.org/a?k={n}"))
            .collect::<Vec<_>>();
        let items = urls
            .iter()
            .enumerate()
            .map(|(i, url)| Value::record(vec![Value::Number(i as f64), Value::str(url)]))
            .collect();
        s.action(ActionsId(0), &[Value::list(items)]).unwrap();
        settle(&mut s, id, 0.);
        let mounted = |s: &Session| {
            s.list(id)
                .unwrap()
                .mounts
                .live
                .keys()
                .copied()
                .find(|&slot| {
                    s.reader()
                        .get(slot)
                        .unwrap()
                        .properties
                        .string(exact_core::scene_delta::StringProperty::ImageSource)
                        .is_some()
                })
                .unwrap()
        };
        let retired = mounted(&s);
        assert!(s
            .next_image_sources(id, retired, false)
            .unwrap_or_default()
            .is_empty());
        settle(&mut s, id, 3200.);
        let picture = mounted(&s);
        let rows = s
            .list(id)
            .unwrap()
            .mounted
            .iter()
            .filter_map(|m| match m.child {
                Child::Row(i) => Some(i),
                Child::Space(..) => None,
            })
            .collect::<Vec<_>>();
        let start = rows[0];
        let after = rows.last().unwrap() + 1;
        for down in [true, false] {
            let expected = (0..if admitted { 4 } else { 0 })
                .map(|i| &urls[if down { after + i } else { start - i - 1 }])
                .collect::<Vec<_>>();
            assert_eq!(
                s.next_image_sources(id, picture, down).unwrap_or_default(),
                expected
            );
            assert!(s
                .next_image_sources(id, retired, down)
                .unwrap_or_default()
                .is_empty());
            assert!(s.next_image_sources(id, id, down).is_none());
        }
    }
}

#[cfg(exact_host_appkit)]
fn fast_list(pitch: f64) -> String {
    let source = r#"component App
  state offset = 0
  action moved(x: number, y: number)
    offset = y
  view
    list listStyle="none" scroll=moved virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=4 padding-bottom=8 testId="window"
      for i in range(2000) key=i
        view height=36
"#;
    source.replace("height=36", &format!("height={pitch}"))
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_fast_step_can_return_to_the_previous_clip() {
    let plan = contract::compile(&fast_list(36.)).unwrap();
    for distance in [1500., 1456., 1528., 1512.5] {
        for sign in [1., -1.] {
            let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 728 * 64)).unwrap();
            let id = s.target("window").unwrap();
            settle(&mut s, id, 0.);
            let mut at = 25204.;
            settle(&mut s, id, at);
            for dir in [1., -1., 1., -1., 1., 1., 1., -1.] {
                let step = sign * dir * distance;
                let prev = at;
                at += step;
                settle(&mut s, id, at);
                let mounted: Vec<_> = s
                    .list(id)
                    .unwrap()
                    .mounted
                    .iter()
                    .filter_map(|m| match m.child {
                        Child::Row(i) => Some(i),
                        _ => None,
                    })
                    .collect();
                assert!(mounted.len() <= 107);
                for origin in [prev, at, at + step] {
                    let first = ((origin - 4.) / 36.).floor() as usize;
                    let end = ((origin + 728. - 4.) / 36.).ceil() as usize;
                    assert!(
                        (first..end).all(|i| mounted.contains(&i)),
                        "from {prev} to {at}, missing clip at {origin}, rows {:?}..{:?}",
                        mounted.first(),
                        mounted.last()
                    );
                }
            }
        }
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_fast_return_preserves_two_forward_steps_when_available() {
    for pitch in [30., 36., 44.] {
        let text = fast_list(pitch);
        let plan = contract::compile(&text).unwrap();
        for step in [1000., -1000., 1100., -1100.] {
            let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 728 * 64)).unwrap();
            let id = s.target("window").unwrap();
            settle(&mut s, id, 0.);
            let mut at = 24004.;
            settle(&mut s, id, at);
            for _ in 0..6 {
                at += step;
                settle(&mut s, id, at);
            }
            let mounted: Vec<_> = s
                .list(id)
                .unwrap()
                .mounted
                .iter()
                .filter_map(|m| match m.child {
                    Child::Row(i) => Some(i),
                    _ => None,
                })
                .collect();
            for origin in [at, at + step, at + step * 2.] {
                let first = ((origin - 4.) / pitch).floor() as usize;
                let end = ((origin + 728. - 4.) / pitch).ceil() as usize;
                assert!(
                    (first..end).all(|i| mounted.contains(&i)),
                    "lost forward coverage at {origin} on a {step} movement"
                );
            }
            assert!(mounted.len() <= (728. * 5.2 / pitch).ceil() as usize + 1);
        }
    }
}

#[test]
fn a_refill_mounts_wrappers_in_their_final_style() {
    let p = contract::compile(r#"component App:
  state tall = false
  action resize:
    tall = !tall
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="list":
      for i in [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40] key=i:
        view height=(tall ? 32 : 24)
"#).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(120 * 64, 96 * 64)).unwrap();
    let id = s.target("list").unwrap();
    let first = s.list(id).unwrap().mounted[0].slot.unwrap();
    let reference = s.core().computed_style(first).unwrap().clone();
    s.report_window(id, 192.).unwrap();
    s.report_window(id, 576.).unwrap();
    let mut wrappers = 0;
    for row in s.list(id).unwrap().mounted.iter() {
        let slot = row.slot.unwrap();
        let same = *s.core().computed_style(slot).unwrap() == reference;
        assert_eq!(same, matches!(row.child, Child::Row(_)));
        wrappers += u64::from(same);
    }
    assert!(wrappers >= 4);
    if cfg!(debug_assertions) {
        let visits = s.core().layout_counters().restyle_visits;
        assert!(
            visits <= wrappers * 3 + 3,
            "{visits} cascades for {wrappers} incoming rows"
        );
    }
    s.action(exact_plan::ActionsId(0), &[]).unwrap();
    for row in s
        .list(id)
        .unwrap()
        .mounted
        .iter()
        .filter(|m| matches!(m.child, Child::Row(_)))
    {
        let slot = row.slot.unwrap();
        assert_eq!(*s.core().computed_style(slot).unwrap(), reference);
        assert_eq!(s.core().layout_output(slot).unwrap().rect.height, 32 * 64);
    }
}

#[test]
fn burst_trim_releases_both_window_buffers() {
    let plan = contract::compile(DOC).unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 96 * 64)).unwrap();
    let id = s.target("list").unwrap();
    for range in [0..16, -320..16, -320..336, -8..336, -8..24, -4..24, -4..20] {
        s.action(ActionsId(0), &[numbers(range)]).unwrap();
        let list = s.list(id).unwrap();
        let index = list.index.borrow();
        assert_eq!(index.len(), list.len());
        for i in 0..list.len() {
            assert_eq!(index.position(&list.row(i).identity), Some(i));
        }
    }
    let list = s.list(id).unwrap();
    assert_eq!(list.len(), 24);
    assert_eq!(list.row(0).item, Value::Number(-4.));
    assert_eq!(list.row(23).item, Value::Number(19.));
    for end in [&list.prefix, &list.suffix] {
        assert_eq!(end.len(), 4);
        assert!(end.capacity() <= 8, "capacity {}", end.capacity());
    }
}

#[test]
fn a_color_branch_with_equal_output_replaces_its_readers() {
    let src = r#"component App:
  state enabled = false
  state selected = -1
  action toggle:
    enabled = !enabled
  action select(i: number):
    selected = i
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window":
      for i in range(200) key=i:
        view height=24 background-color=(enabled && i == selected ? "red" : "blue")
"#;
    let p = contract::compile(src).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(120 * 64, 96 * 64)).unwrap();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    let check = |s: &Session, count| {
        let list = s.list(id).unwrap();
        assert!(list.mounted.iter().any(|m| m.child == Child::Row(1)));
        for m in list.mounted.iter() {
            if matches!(m.child, Child::Row(_)) {
                assert_eq!(m.facts.reads().len(), count);
            }
        }
    };
    check(&s, 1);
    s.action(ActionsId(0), &[]).unwrap();
    check(&s, 2);
    let before = s.core().table_work().read().rows_rendered;
    s.action(ActionsId(1), &[Value::Number(1.)]).unwrap();
    if cfg!(debug_assertions) {
        assert_eq!(s.core().table_work().read().rows_rendered - before, 1);
    }
    s.action(ActionsId(0), &[]).unwrap();
    check(&s, 1);
}

#[test]
fn filtering_a_large_keyed_list_preserves_unchanged_measurements_and_invalidates_changed_rows() {
    const FILTER_DOC: &str = r#"type Item = {
  id: string,
  kind: string,
  tall: bool,
}
component App:
  state items: Item[] = []
  state filter = "all"
  derive visible = filter == "all" ? items : items.filter(it => it.kind == filter)
  action load(rows: Item[]):
    items = rows
  action setFilter(next: string):
    filter = next
  action loadAndFilter(rows: Item[], next: string):
    items = rows
    filter = next
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=160 testId="feed":
      for row in visible key=row.id:
        view height=(row.tall ? 48 : 24) testId=`row-${row.id}`
"#;
    let p = Plan::decode(&contract::compile(FILTER_DOC).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 96 * 64)).unwrap();
    let id = s.target("feed").unwrap();
    let mk = |i: i32, tall: bool| {
        Value::record(vec![
            Value::str(&format!("k-{i}")),
            Value::str(if i % 3 == 0 { "alert" } else { "other" }),
            Value::Bool(tall),
        ])
    };
    let n = 1500i32;
    let initial: Vec<Value> = (0..n).map(|i| mk(i, i == 0 || i == 3)).collect();
    s.action(ActionsId(0), &[Value::list(initial.clone())])
        .unwrap();
    settle(&mut s, id, 0.);
    // Rows 0 and 3 were measured at height 48; rows 6..1500 are unmeasured (estimated 24).
    {
        let list = s.list(id).unwrap();
        let idx = list.index.borrow();
        assert!(idx.is_measured_at(0) && idx.height(0) == Some(48.));
        assert!(idx.is_measured_at(3) && idx.height(3) == Some(48.));
        assert!(!idx.has_measured_height_at(1000));
    }
    // Filter to "alert" (500 rows): surviving measured rows keep their heights and index entries
    // stay bounded without an O(old_len) scan over unmeasured old rows.
    let before_entries = crate::lists::index::work::entries();
    s.action(ActionsId(1), &[Value::str("alert")]).unwrap();
    let used_filter = crate::lists::index::work::entries() - before_entries;
    {
        let list = s.list(id).unwrap();
        assert_eq!(list.len(), 500);
        let idx = list.index.borrow();
        assert!(idx.is_measured_at(0) && idx.height(0) == Some(48.));
        assert!(idx.is_measured_at(1) && idx.height(1) == Some(48.));
    }
    // Clear filter back to "all" (1500 rows): measured rows move back to 0 and 3.
    let before_clear = crate::lists::index::work::entries();
    s.action(ActionsId(1), &[Value::str("all")]).unwrap();
    let used_clear = crate::lists::index::work::entries() - before_clear;
    {
        let list = s.list(id).unwrap();
        assert_eq!(list.len(), 1500);
        let idx = list.index.borrow();
        assert!(idx.is_measured_at(0) && idx.height(0) == Some(48.));
        assert!(idx.is_measured_at(3) && idx.height(3) == Some(48.));
    }
    // Changing a surviving measured row's item AND filtering in the SAME turn reaches
    // `List::replace`'s `summary.survived_measured` equivalence loop (the membership changes so
    // `stands` is false). Row k-3 (old_idx=3 -> new_idx=1) must be invalidated immediately while
    // unchanged row k-0 (old_idx=0 -> new_idx=0) keeps its measured height 48.
    let mut edited = initial;
    edited[3] = mk(3, false);
    s.action(ActionsId(2), &[Value::list(edited), Value::str("alert")])
        .unwrap();
    {
        let list = s.list(id).unwrap();
        let idx = list.index.borrow();
        assert!(idx.is_measured_at(0) && idx.height(0) == Some(48.));
        assert!(
            !idx.is_measured_at(1),
            "changed surviving row k-3 must be invalidated in List::replace before re-measurement"
        );
    }
    settle(&mut s, id, 0.);
    {
        let list = s.list(id).unwrap();
        let idx = list.index.borrow();
        assert_eq!(idx.height(0), Some(48.));
        assert_eq!(idx.height(1), Some(24.));
    }
    // Filter 1500->500 touches a few entries per kept row and the new sum tree, about 4.6k. A scan
    // of all 1500 old rows pushes this over 6,000.
    assert!(
        used_filter < 5_200,
        "filtering 1500->500 touched {used_filter} index entries (clear={used_clear})"
    );
    // Clear 500->1500 touches ~1500*(2+2) + SumTree(2048*4) ≈ 13.3k entries without O(old_len)
    // new_between/equivalence scans.
    assert!(
        used_clear < 14_000,
        "clearing 500->1500 touched {used_clear} index entries (filter={used_filter})"
    );
}

#[test]
fn direct_item_key_and_duplicate_key_numbering_preserve_identities_across_filters() {
    // Tests both `key=row.id` (direct record field) and `key=row` (direct bare item), plus
    // duplicate key numbering across a retained prefix and re-numbered suffix in `Keys::numbered`.
    const DOC: &str = r#"type Item = {
  id: string,
  keep: bool,
}
component App:
  state rows: Item[] = []
  state scalars: string[] = []
  state filter = false
  derive visibleRows = filter ? rows.filter(r => r.keep) : rows
  derive visibleScalars = filter ? scalars.filter(s => s != "drop") : scalars
  action setData(r: Item[], s: string[], f: bool):
    rows = r
    scalars = s
    filter = f
  view:
    column:
      list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=160 testId="rec-list":
        for row in visibleRows key=row.id:
          view height=24 testId=`r-${row.id}`
      list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=160 testId="scalar-list":
        for item in visibleScalars key=item:
          view height=24 testId=`s-${item}`
"#;
    let p = Plan::decode(&contract::compile(DOC).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(160 * 64, 240 * 64)).unwrap();
    let rec_id = s.target("rec-list").unwrap();
    let scalar_id = s.target("scalar-list").unwrap();
    let rec = |id: &str, keep: bool| Value::record(vec![Value::str(id), Value::Bool(keep)]);

    // Initial rows contain duplicate keys ("a" x3, "b" x2) and scalar items ("x" x3, "drop").
    let rows = vec![
        rec("a", true),
        rec("a", true),
        rec("b", false),
        rec("a", true),
        rec("b", true),
    ];
    let scalars = vec![
        Value::str("x"),
        Value::str("x"),
        Value::str("drop"),
        Value::str("x"),
    ];
    s.action(
        ActionsId(0),
        &[
            Value::list(rows.clone()),
            Value::list(scalars.clone()),
            Value::Bool(false),
        ],
    )
    .unwrap();
    {
        let rl = s.list(rec_id).unwrap();
        let ids: Vec<&str> = (0..rl.len()).map(|i| rl.row(i).identity.as_str()).collect();
        assert_eq!(ids, vec!["s:a", "d1:s:a", "s:b", "d2:s:a", "d1:s:b"]);
        let sl = s.list(scalar_id).unwrap();
        let sids: Vec<&str> = (0..sl.len()).map(|i| sl.row(i).identity.as_str()).collect();
        assert_eq!(sids, vec!["s:x", "d1:s:x", "s:drop", "d2:s:x"]);
    }
    // Filtering keeps the prefix ("a", "a") standing and renumbers the suffix ("a", "b")
    // starting after the prefix counts ("d2:s:a", "s:b"); scalar list keeps ("x", "x") standing
    // and numbers the third "x" as "d2:s:x".
    s.action(
        ActionsId(0),
        &[Value::list(rows), Value::list(scalars), Value::Bool(true)],
    )
    .unwrap();
    {
        let rl = s.list(rec_id).unwrap();
        let ids: Vec<&str> = (0..rl.len()).map(|i| rl.row(i).identity.as_str()).collect();
        assert_eq!(ids, vec!["s:a", "d1:s:a", "d2:s:a", "s:b"]);
        let sl = s.list(scalar_id).unwrap();
        let sids: Vec<&str> = (0..sl.len()).map(|i| sl.row(i).identity.as_str()).collect();
        assert_eq!(sids, vec!["s:x", "d1:s:x", "d2:s:x"]);
    }
}

#[test]
fn nearby_reads_skip_component_calls_and_slot_outlets_in_rows() {
    let mut plan = contract::compile(
        r#"component App:
  view:
    column:
      Panel()
      Panel()
      list virtualized=true estimated-item-height=50 height=200:
        for i in range(100) key=i:
          column height=50:
            image "https://example.org/photo"
component Panel:
  slot
  view:
    view:
      children
"#,
    )
    .unwrap();
    // Put each kind of site in the repeated arm independently of compiler inlining.
    let arm = plan
        .nodes
        .iter()
        .find(|n| n.node_type == crate::vocab::NodeType::Image as u8)
        .unwrap()
        .arm;
    let region = plan.arm(arm.unwrap()).region.0;
    assert!(crate::lists::allows_nearby_images(&plan, region));
    plan.component_uses[0].arm = arm;
    assert!(!crate::lists::allows_nearby_images(&plan, region));
    plan.component_uses[0].arm = None;
    plan.component_slots[0].arm = arm;
    assert!(!crate::lists::allows_nearby_images(&plan, region));
}
