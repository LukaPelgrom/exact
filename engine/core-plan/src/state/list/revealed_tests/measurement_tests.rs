use super::*;
use crate::lists::index::work::entries;
use crate::state::work_tests::allocation_work;

#[cfg(not(any(exact_host_appkit, exact_core_no_std)))]
#[test]
fn quiet_steps_keep_the_reader_and_refill_from_the_last_report() {
    let source = r#"component App:
  view:
    list virtualized=true listStyle="none" height=200 width=120 estimated-item-height=40 testId="window":
      for i in range(80) key=i:
        view height=40
"#;
    for direction in [1., -1.] {
        let start = 1400.;
        let mut quiet = boot(source);
        let mut every = boot(source);
        let id = quiet.target("window").unwrap();
        let other = every.target("window").unwrap();
        for (s, list) in [(&mut quiet, id), (&mut every, other)] {
            settle(s, list, start - direction * 200.);
            settle(s, list, start);
        }
        // A 200-point report leaves 190 points of measured travel in front.
        for i in 1..=16 {
            let at = start + direction * f64::from(i) * 12.5;
            settle(&mut every, other, at);
            assert_eq!(quiet.move_quiet_window(id, at), i < 16);
            if i == 16 {
                settle(&mut quiet, id, at);
                assert_eq!(
                    quiet.window_quiet_interval(id),
                    crate::lists::fixed_row_interval(start, at, 200., 3200., 40.)
                );
            }
            assert_eq!(quiet.window_position(id), every.window_position(other));
            assert_eq!(
                quiet.observed_window_position(id),
                every.observed_window_position(other)
            );
            let visible = |s: &Session, list| {
                mounted_rows(s, list)
                    .into_iter()
                    .filter(|&i| {
                        let top = i as f64 * 40.;
                        top < at + 200. && top + 40. > at
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(visible(&quiet, id), visible(&every, other));
        }
    }
}

#[cfg(not(any(exact_host_appkit, exact_core_no_std)))]
#[test]
fn resizing_after_quiet_travel_matches_reporting_every_step() {
    let source = r#"component App:
  view:
    list virtualized=true listStyle="none" height="100%" width=120 estimated-item-height=40 testId="window":
      for i in range(80) key=i:
        view height=40
"#;
    let plan = contract::compile(source).unwrap();
    for height in [200, 320, 40] {
        let resize = |quiet| {
            let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 250 * 64)).unwrap();
            drain(&mut s);
            let id = s.target("window").unwrap();
            settle(&mut s, id, 1200.);
            settle(&mut s, id, 1400.);
            // The final resize makes the 150 points of travel exceed three viewports.
            for at in [1450., 1500., 1550.] {
                if quiet {
                    assert!(s.move_quiet_window(id, at));
                } else {
                    settle(&mut s, id, at);
                }
            }
            s.resize_roots(&[id], Constraints::new(120 * 64, height * 64))
                .unwrap();
            let (at, target) = s.window_preparation(id).unwrap();
            assert_eq!(at, 1550.);
            let frame = s.measure_window(id, at, target).unwrap();
            assert_eq!(s.list(id).unwrap().quiet_origin, None);
            if !frame.measured {
                assert!(s.measure_window(id, at, target).unwrap().measured);
            }
            (mounted_rows(&s, id), s.window_quiet_interval(id))
        };
        assert_eq!(resize(true), resize(false), "height {height}");
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_nearest_reveal_keeps_the_clip_covered_when_selection_reverses() {
    let mut s = boot(
        r#"component App:
  state selected = 0
  action select(i: number):
    selected = i
  view:
    list id="threads" testId="threads" listStyle="none" virtualized=true estimated-item-height=20 height=196 width=120:
      for i in range(80) key=i:
        view height=20 background-color=(i == selected ? "blue" : "white")
"#,
    );
    let id = s.target("threads").unwrap();
    settle(&mut s, id, 0.);
    // Repainting each selection invalidates row measurements. AppKit can
    // move down inside the quiet interval without reporting its position.
    for row in (1..=30).chain((22..30).rev()) {
        let key = Value::Number(f64::from(row));
        s.action(ActionsId(0), core::slice::from_ref(&key)).unwrap();
        s.reveal_row("threads", &key, "nearest", None)
            .unwrap()
            .unwrap();
        drain(&mut s);
    }
    // Row 30 leaves the clip at 424..620. Moving back to row 22 keeps
    // that clip in place, including the bottom of row 21.
    let mounted = mounted_rows(&s, id);
    assert!((21..=30).all(|i| mounted.contains(&i)), "{mounted:?}");
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_nearest_reveal_preserves_the_reader_across_inbox_edits() {
    let mut s = boot(
        r#"component App:
  state selected = 0
  state inset = 120
  state delivered = 0
  derive rows = range(80).map(i => i - delivered)
  action select(i: number, top: number, count: number):
    selected = i
    inset = top
    delivered = count
  view:
    list id="threads" testId="threads" listStyle="none" virtualized=true estimated-item-height=20 height=196 width=120 box-sizing="border-box" padding-top=inset:
      for i in rows key=i:
        view height=20 background-color=(i == selected ? "blue" : "white")
"#,
    );
    let id = s.target("threads").unwrap();
    let select = |s: &mut Session, key, padding, delivered| {
        let args = [key, padding, delivered].map(Value::Number);
        s.action(ActionsId(0), &args).unwrap();
        s.reveal_row("threads", &args[0], "nearest", None)
            .unwrap()
            .unwrap();
        s.publish_list(id, PLACEMENT_PIXEL, false);
        drain(s);
        let mounted = mounted_rows(s, id);
        assert!((17..=27).all(|i| mounted.contains(&i)), "{mounted:?}");
    };
    settle(&mut s, id, 544.);
    s.publish_list(id, PLACEMENT_PIXEL, false);
    // AppKit can move to 470 without a report. Its clip spans 350..546
    // in row coordinates, including part of rows 17 and 27.
    let (lo, hi) = s.window_quiet_interval(id).unwrap();
    assert!((lo..=hi).contains(&470.));
    select(&mut s, 22., 120., 0.);
    let at = s.report_list(id, 470., 1524., false, PLACEMENT_PIXEL);
    settle(&mut s, id, at);
    // Reducing the padding preserves the reading row. An explicit reveal
    // then cancels the anchor movement from ten new rows above it.
    select(&mut s, 20., 40., 0.);
    assert_eq!(s.window_position(id).unwrap().0, 390.);
    select(&mut s, 16., 40., 10.);
    assert_eq!(s.list_request(id), None);
    assert_eq!(s.window_position(id).unwrap().0, 390.);
}

#[test]
fn a_keyed_reveal_counts_prepended_heights_once() {
    let source = r#"component App:
  state start = 10
  state height = 60
  action prepend(count: number):
    start = start - count
  action grow:
    height = 70
  view:
    list id="chat" testId="chat" listStyle="none" virtualized=true estimated-item-height=40 height=160 width=120:
      for i in range(20).slice(start, 20) key=i:
        view height=(i == 9 ? height : 40)
"#;
    // Two new rows leave the target mounted. Ten require a new window.
    for (count, top) in [(2., 100.), (10., 420.)] {
        let mut s = boot(source);
        let id = s.target("chat").unwrap();
        settle(&mut s, id, 0.);
        s.publish_list(id, PLACEMENT_PIXEL, false);
        s.action(ActionsId(0), &[Value::Number(count)]).unwrap();
        s.publish_list(id, PLACEMENT_PIXEL, false);
        let row = s
            .reveal_row("chat", &Value::Number(10.), "start", None)
            .unwrap()
            .unwrap();
        s.publish_list(id, PLACEMENT_PIXEL, false);
        assert_eq!(f64::from(s.core().reader_frame(row).unwrap()[1]), top);
        let maximum = top + 10. * 40. - 160.;
        let at = s.report_list(id, top, maximum, false, PLACEMENT_PIXEL);
        settle(&mut s, id, at);
        s.publish_list(id, PLACEMENT_PIXEL, false);
        assert_eq!(s.list_request(id), None, "prepended {count} rows");
        assert_eq!(s.window_position(id), Some((top, maximum)));

        // A later change above the reader still needs an anchor correction.
        s.action(ActionsId(1), &[]).unwrap();
        settle(&mut s, id, top);
        s.publish_list(id, PLACEMENT_PIXEL, false);
        assert_eq!(s.window_position(id), Some((top + 10., maximum + 10.)));
        if PLACES {
            assert_eq!(
                s.list_request(id).unwrap().payload,
                crate::PlacementPayload::Delta { run: 1, total: 10. }
            );
        }
    }
}

#[test]
fn matching_measurements_leave_mounted_keys_alone() {
    let measure = |len| {
        let source = r#"component App
  view
    list listStyle="none" virtualized=true initial-item-count=3 estimated-item-height=5 height=96 width=120 testId="window"
      for i in range(200) key=`prefix-${i}`
        view height=5 testId=`row-${i}`
"#.replace("prefix", &"x".repeat(len));
        let mut s = boot(&source);
        let id = s.target("window").unwrap();
        settle(&mut s, id, 0.);
        let first = s.report_window(id, 102.).unwrap();
        assert!(!first.measured);
        drain(&mut s);
        let row = s.target("row-45").unwrap();
        let ready = |s: &Session| s.list(id).unwrap().index.borrow().is_measured_at(45);
        assert!(!ready(&s));
        s.limits().outcome_records = s.core().outcomes().len();
        assert!(s.report_window(id, 102.).is_err());
        assert!(!ready(&s), "refusal must roll back measured heights");
        s.limits().outcome_records = usize::MAX;
        let (calls, bytes) = allocation_work(|| {
            let next = s.report_window(id, 102.).unwrap();
            assert!(next.measured);
            assert_eq!((next.offset, next.maximum), (102., 904.));
        });
        assert!(ready(&s));
        assert_eq!(s.target("row-45"), Some(row));
        assert!(s.take_revision().is_none());
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= 102. && hi > 102.);
        let before = entries();
        let (_, moved) = allocation_work(|| {
            let next = s.report_window(id, 102.25).unwrap();
            assert!(next.measured);
            assert_eq!(next.offset, 102.25);
        });
        let visited = entries() - before;
        eprintln!("prefix={len} confirmation={bytes} step={moved} calls={calls} entries={visited}");
        assert!(visited <= 512, "scanned the index again: {visited} entries");
        assert_eq!(s.window_position(id), Some((102.25, 904.)));
        assert_eq!(s.target("row-45"), Some(row));
        assert!(s.take_revision().is_none());
        assert!(
            bytes <= 8 * 1024,
            "rebuilt the measured window in {bytes} bytes"
        );
        assert!(
            moved <= 8 * 1024,
            "rebuilt the window on a small step: {moved}"
        );
        bytes
    };
    let short = measure(8);
    let long = measure(1024);
    assert!(long <= short + 512, "copied row keys: {short} to {long}");
}

#[test]
fn a_short_list_retries_only_the_refused_edge() {
    use EventKind::{Reachend, Reachstart};
    let mut s = boot(
        r#"component App
  state seen = false
  action reached
    seen = true
  view
    list listStyle="none" virtualized=true estimated-item-height=20 height=96 width=120 reachstart=reached reachend=reached testId="window"
      for i in range(3) key=i
        view height=20
"#,
    );
    let id = s.target("window").unwrap();
    for edge in [Reachstart, Reachend] {
        assert_eq!(s.report_window(id, 0.).unwrap().edge, Some(edge));
        s.rearm_window(id, edge);
        assert_eq!(s.report_window(id, 0.).unwrap().edge, Some(edge));
    }
    assert_eq!(s.report_window(id, 0.).unwrap().edge, None);
}

#[test]
fn a_small_step_can_cross_a_reach_margin_without_changing_rows() {
    let mut s = boot(
        r#"component App
  state seen = false
  action reached
    seen = true
  view
    list listStyle="none" virtualized=true estimated-item-height=20 height=96 width=120 reach-margin="2px" reachstart=reached testId="window"
      for i in range(100) key=i
        view height=20
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 22.25);
    let held = mounted_rows(&s, id);
    let prepare = crate::lists::WindowTarget::Prepare(None);
    assert_eq!(
        s.report_window(id, 21.75).unwrap().edge,
        Some(EventKind::Reachstart)
    );
    assert_eq!(s.report_window(id, 21.75).unwrap().edge, None);
    assert_eq!(s.measure_window(id, 21.75, prepare).unwrap().edge, None);
    assert_eq!(s.report_window(id, 21.75).unwrap().edge, None);
    assert_eq!(s.measure_window(id, 22.25, prepare).unwrap().edge, None);
    assert_eq!(s.measure_window(id, 21.75, prepare).unwrap().edge, None);
    assert_eq!(
        s.report_window(id, 21.75).unwrap().edge,
        Some(EventKind::Reachstart)
    );
    assert_eq!(mounted_rows(&s, id), held);
    assert!(s.take_revision().is_none());
}

#[test]
fn changed_row_heights_still_refill_a_nested_window_at_rest() {
    let mut s = boot(
        r#"component App
  state short = false
  action shrink
    short = true
  view
    column
      for group in [1] key=group
        list listStyle="none" virtualized=true estimated-item-height=8 height=96 width=120 testId="window"
          for i in range(200) key=i
            view height=(short ? 4 : 8) testId=`row-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    let first = s.target("row-0").unwrap();
    assert!(s.target("row-26").is_none());
    s.action(exact_plan::ActionsId(0), &[]).unwrap();
    drain(&mut s);
    assert!(s.window_quiet_interval(id).is_none());
    settle(&mut s, id, 0.);
    assert_eq!(s.target("row-0"), Some(first));
    let count = if cfg!(exact_host_appkit) { 51 } else { 48 };
    assert_eq!(mounted_rows(&s, id), (0..count).collect::<Vec<_>>());
    assert!(s.target(&format!("row-{}", count - 1)).is_some());
    assert!(s.target(&format!("row-{count}")).is_none());
    assert!(s.window_quiet_interval(id).is_some());
    let extent = 200. * 8. - count as f64 * 4. - 96.;
    assert_eq!(s.window_position(id), Some((0., extent)));
}

#[test]
fn a_matching_window_retires_the_last_measured_read_of_a_cell() {
    let mut s = boot(
        r#"component App
  state label = "old"
  action change
    label = "new"
  view
    column
      button press=change aria-label="Change" testId="change" height=24
      for group in [1] key=group
        list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window"
          for i in range(32) key=i
            Row(i=i, label=label)

component Row
  props
    i: number
    label: string
  state shown = true
  action hide
    shown = false
  view
    button press=hide testId=`hide-${i}` height=24 aria-label="Hide"
      text (shown && i == 0 ? label : "fixed") testId=`text-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 2.);
    let rows = mounted_rows(&s, id);
    let text = s.target("text-0").unwrap();
    assert_eq!(s.reader().get(text).unwrap().text, "old");
    s.dispatch(s.target("hide-0").unwrap(), EventKind::Press, None)
        .unwrap();
    drain(&mut s);
    settle(&mut s, id, 2.25);
    assert_eq!(mounted_rows(&s, id), rows);
    assert_eq!(s.reader().get(text).unwrap().text, "fixed");
    let before = s.core().table_work().read().ports_visited;
    s.dispatch(s.target("change").unwrap(), EventKind::Press, None)
        .unwrap();
    assert_eq!(s.core().table_work().read().ports_visited, before);
    assert_eq!(s.reader().get(text).unwrap().text, "fixed");
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
fn uikit_list(source: &str, height: i32) -> (Session, SlotId) {
    let plan = contract::compile(source).unwrap();
    let s = crate::boot_selected(
        &plan,
        1,
        Constraints::new(120 * 64, height * 64),
        "/",
        0.,
        crate::DYNAMIC.in_column(crate::StyleColumn::Ios),
    )
    .unwrap();
    let id = s.target("window").unwrap();
    (s, id)
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_prepares_rows_exposed_by_a_shorter_header_without_scrolling() {
    for count in [1, 30] {
        let (mut s, id) = uikit_list(
            &format!(
                r#"component App:
  state count = {count}
  state header = 1500
  state selected = false
  action select:
    selected = !selected
  action load:
    header = 40
    count = 30
  view:
    list virtualized=true listStyle="none" height=640 width=120 estimated-item-height=120 testId="window":
      for i in range(count) key=i:
        view height=(i == 0 ? header : 120) background-color=(selected ? "blue" : "white")
"#
            ),
            640,
        );
        settle(&mut s, id, 0.);
        assert!(!mounted_rows(&s, id).contains(&5));
        s.action(ActionsId(1), &[]).unwrap();
        if count == 30 {
            // A repaint in the same revision must preserve the height change.
            s.action(ActionsId(0), &[]).unwrap();
        }
        if let Some((at, target)) = s.window_preparation(id) {
            s.measure_window(id, at, target).unwrap();
        }
        // The header and five rows now fill the 640-point viewport.
        let rows = mounted_rows(&s, id);
        assert!(
            rows.starts_with(&[0, 1, 2, 3, 4, 5]),
            "initial count {count}, mounted after load {rows:?}"
        );
        assert!(!rows.contains(&29));
        assert!(s.window_preparation(id).is_none());
        drain(&mut s);
        s.action(ActionsId(0), &[]).unwrap();
        assert!(s.window_remeasures(id));
        assert!(
            s.window_preparation(id).is_none(),
            "only the colour changed"
        );
    }
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_skips_measurement_when_a_zero_height_row_keeps_its_height() {
    let (mut s, id) = uikit_list(
        r#"component App:
  state selected = false
  state label = "old"
  action repaint:
    selected = !selected
  action rename:
    label = "new"
  view:
    list virtualized=true listStyle="none" height=640 width=120 estimated-item-height=88 testId="window":
      for i in range(50) key=i:
        view height=(i == 2 ? 0 : 88) background-color=(selected ? "blue" : "white"):
          text label
"#,
        640,
    );
    settle(&mut s, id, 0.);
    assert_eq!(s.list(id).unwrap().index.borrow().height(2), Some(0.));
    for action in [0, 0, 0, 0, 0, 1] {
        s.action(ActionsId(action), &[]).unwrap();
        assert!(s.core().has_revision());
        assert!(s.window_preparation(id).is_none());
        drain(&mut s);
    }
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_skips_measurement_when_repainting_appended_rows_with_estimates() {
    let (mut s, id) = uikit_list(
        r#"component App:
  state count = 4
  state selected = false
  action append:
    count = 50
  action repaint:
    selected = true
  view:
    list virtualized=true listStyle="none" height=640 width=120 estimated-item-height=120 testId="window":
      for i in range(count) key=i:
        view height=88 background-color=(selected ? "blue" : "white")
"#,
        640,
    );
    settle(&mut s, id, 0.);
    s.action(ActionsId(0), &[]).unwrap();
    assert!(s.window_preparation(id).is_none());
    drain(&mut s);
    assert!(mounted_rows(&s, id).contains(&4));
    assert_eq!(s.list(id).unwrap().index.borrow().height(4), Some(120.));
    s.action(ActionsId(1), &[]).unwrap();
    assert!(s.window_remeasures(id));
    assert!(s.window_preparation(id).is_none());
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_keeps_mounted_cards_for_the_return_from_either_edge() {
    let source = r#"component App:
  state page = 0
  action replace:
    page = page + 1
  view:
    list virtualized=true listStyle="none" height=96 width=120 estimated-item-height=72 testId="window":
      for i in range(12) key=`${page}-${i}`:
        column height=72:
          for j in range(14) key=j:
            text `Item ${i}.${j}` height=5
"#;
    for option in [
        "reachstart=replace",
        "reachend=replace",
        "scrollFollowEnd=true",
    ] {
        let (mut s, id) = uikit_list(
            &source.replace("listStyle", &format!("{option} listStyle")),
            96,
        );
        for at in [0., 36., 0.] {
            settle(&mut s, id, at);
        }
        assert_eq!(mounted_rows(&s, id), [0, 1, 2], "{option}");
    }
    for (edge, direction, first) in [(0., 1., 0), (768., -1., 8)] {
        let (mut s, id) = uikit_list(source, 96);
        settle(&mut s, id, edge);
        assert_eq!(mounted_rows(&s, id).len(), 3, "no extra cards on opening");
        let quiet = s.window_quiet_interval(id).unwrap();
        let back = edge + direction * 36.;
        settle(&mut s, id, back);
        assert_eq!(mounted_rows(&s, id), (first..first + 4).collect::<Vec<_>>());
        let slots = |s: &Session| {
            s.list(id)
                .unwrap()
                .mounted
                .iter()
                .map(|m| m.slot)
                .collect::<Vec<_>>()
        };
        let before = slots(&s);
        for at in [edge, edge, back, edge] {
            settle(&mut s, id, at);
            assert_eq!(slots(&s), before);
            if at == edge {
                assert_eq!(s.window_quiet_interval(id), Some(quiet));
            }
            assert_eq!(s.window_position(id), Some((at, 768.)));
        }
        assert!(s.move_quiet_window(id, back));
        assert_eq!(s.window_quiet_interval(id), Some(quiet));
        assert!(s.move_quiet_window(id, edge));
        s.action(exact_plan::ActionsId(0), &[]).unwrap();
        drain(&mut s);
        assert_eq!(
            mounted_rows(&s, id).len(),
            3,
            "no spare cards after replacement"
        );
    }
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_crossing_a_tall_card_keeps_the_previous_card_for_the_next_report() {
    let source = r#"component App:
  view:
    list virtualized=true listStyle="none" height=800 width=120 estimated-item-height=1768 testId="window":
      for i in range(12) key=i:
        view height=1768 testId=`card-${i}`
"#;
    let (mut s, id) = uikit_list(source, 800);
    for at in [0., 240., 2080.] {
        settle(&mut s, id, at);
    }
    assert_eq!(mounted_rows(&s, id), [0, 1, 2, 3]);
    let card = s.target("card-2").unwrap();
    // A series of 80-point steps can stay quiet for more than three viewports.
    assert!(s.window_quiet_interval(id).unwrap().1 >= 5520.);
    for i in 1..=43 {
        assert!(s.move_quiet_window(id, 2080. + f64::from(i * 80)));
    }
    settle(&mut s, id, 5600.);
    assert_eq!(mounted_rows(&s, id), [2, 3]);
    assert!(s.window_quiet_interval(id).is_none());
    settle(&mut s, id, 5680.);
    assert_eq!(mounted_rows(&s, id), [2, 3, 4]);
    assert_eq!(s.target("card-2"), Some(card));
    settle(&mut s, id, 16000.);
    assert_eq!(mounted_rows(&s, id), [8, 9]);
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_quiet_steps_gradually_reduce_the_fling_buffer() {
    let source = r#"component App:
  view:
    list virtualized=true listStyle="none" height=800 width=120 estimated-item-height=65 testId="window":
      for i in range(82) key=i:
        view height=65
"#;
    for (start, direction, step, buffer) in [
        (0., 1., 800., 1200.),
        (4530., -1., 800., 1200.),
        (0., 1., 1440., 1944.),
        (4530., -1., 1440., 1944.),
        (0., 1., 1600., 2160.),
        (4530., -1., 1600., 2160.),
    ] {
        let (mut s, id) = uikit_list(source, 800);
        settle(&mut s, id, start);
        settle(&mut s, id, start + direction * step);
        // Count rows from the starting edge so the same bounds apply both ways.
        let front = |s: &Session| {
            let rows = mounted_rows(s, id);
            if direction > 0. {
                rows.last().unwrap() + 1
            } else {
                82 - rows[0]
            }
        };
        let mut edge = front(&s);
        let mut travel = step;
        let lead = |edge: usize, travel| (edge * 65) as f64 - travel - 800.;
        assert!((buffer..buffer + 65.).contains(&lead(edge, travel)));

        // UIKit skips small steps inside the quiet interval.
        let mut reports = 0;
        let interval = |s: &Session| {
            let (lo, hi) = s.window_quiet_interval(id).unwrap();
            s.window_coast_interval(id)
                .map_or((lo, hi), |(a, b)| (lo.max(a), hi.min(b)))
        };
        let mut quiet = interval(&s);
        for _ in 0..64 {
            travel += 32.;
            let at = start + direction * travel;
            if !(quiet.0..=quiet.1).contains(&at) {
                settle(&mut s, id, at);
                reports += 1;
                quiet = interval(&s);
                let next = front(&s);
                assert!(
                    (edge..=edge + 6).contains(&next),
                    "at {at}, edge {edge} to {next}"
                );
                edge = next;
            }
            assert!(lead(edge, travel) >= 520., "lost the refill guard at {at}");
        }
        assert!(lead(edge, travel) < 865., "still carrying the fling buffer");
        assert!(reports <= 7, "{reports} reports for 64 steps");
    }
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_only_shortens_quiet_travel_for_small_rows_without_a_scroll_handler() {
    let source = r#"component App
  state position = 0
  action moved(x: number, y: number)
    position = y
  view
    list virtualized=true listStyle="none" height=800 width=120 estimated-item-height=280 testId="window"
      for i in range(82) key=i
        view height=280
"#;
    // At 280 points a row just fits the ordinary quiet distance.
    for (height, limit) in [("280", Some(1220.)), ("281", None)] {
        let (mut s, id) = uikit_list(&source.replace("280", height), 800);
        settle(&mut s, id, 0.);
        settle(&mut s, id, 800.);
        assert_eq!(s.window_coast_interval(id).map(|q| q.1), limit, "{height}");
    }
    let source = source
        .replace("280", "65")
        .replace("listStyle", "scroll=moved listStyle");
    let (mut s, id) = uikit_list(&source, 800);
    settle(&mut s, id, 0.);
    settle(&mut s, id, 1600.);
    assert_eq!(s.window_quiet_interval(id), None);
    assert_eq!(mounted_rows(&s, id).last(), Some(&70));
    settle(&mut s, id, 1632.);
    assert_eq!(mounted_rows(&s, id).last(), Some(&49));
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_does_not_refill_a_retained_end_early() {
    let source = r#"component App
  view
    list virtualized=true listStyle="none" height=800 width=120 estimated-item-height=65 testId="window"
      for i in range(36) key=i
        view height=65
"#;
    for (start, at, expected) in [
        (0., 400., (f64::NEG_INFINITY, 825.)),
        (1540., 1140., (715., f64::INFINITY)),
    ] {
        let (mut s, id) = uikit_list(source, 800);
        for offset in [0., 800., start, at] {
            settle(&mut s, id, offset);
        }
        assert_eq!(mounted_rows(&s, id).len(), 36);
        assert_eq!(s.window_coast_interval(id), None);
        assert_eq!(s.window_quiet_interval(id), Some(expected));
    }
}
