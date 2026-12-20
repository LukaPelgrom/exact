use super::*;

#[test]
fn refreshing_retained_rows_keeps_their_slots_without_reading_the_order_again() {
    let plan = contract::compile(r##"component App:
  state rows: number[] = []
  state tint = false
  action load(data: number[]):
    rows = data
  action change:
    tint = !tint
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=360 width=120 testId="list":
      for i in rows key=i:
        view height=24 background-color=(tint ? "#ffffff" : "#000000")
"##).unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 360 * 64)).unwrap();
    let id = s.target("list").unwrap();
    let data = Value::list((0..200).map(|i| Value::Number(i as f64)).collect());
    s.action(exact_plan::ActionsId(0), &[data]).unwrap();
    for offset in [1200., 1440., 1200.] {
        for _ in 0..5 {
            if s.report_window(id, offset).unwrap().measured {
                break;
            }
        }
        let held = s.list(id).unwrap().mounts.live.clone();
        assert!(held.len() > 64);
        let before = s.core().order_counters(id).tree_steps;
        s.action(exact_plan::ActionsId(1), &[]).unwrap();
        assert_eq!(s.core().order_counters(id).tree_steps, before);
        let list = s.list(id).unwrap();
        assert_eq!(list.mounts.live, held);
        let order = s.reader().child_order(id);
        assert_eq!(order.len() as usize, list.mounted.len());
        for (at, m) in list.mounted.iter().enumerate() {
            assert_eq!(m.slot, order.get(at as u32));
        }
    }
}

/// The generation after the last is 1, as the current engine's slot wraps
/// (`kernel/src/arena.rs`, `alloc`), and the turn that mounts it is not refused.
#[test]
fn the_generation_after_the_last_is_one() {
    let mut mounts = Mounts {
        retired: vec![u32::MAX, 7],
        live: LiveMap::default(),
    };
    let [first, second] = [0, 1].map(|slot| SlotId {
        slot,
        generation: 0,
    });
    mounts.take(first);
    mounts.take(second);
    assert_eq!([mounts.live[&first], mounts.live[&second]], [8, 1]);
}

#[test]
fn wrapper_fields_fill_one_buffer() {
    let p = contract::compile(r#"component App:
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="list":
      for i in [1, 2] key=i:
        view height=24
"#).unwrap();
    let session = crate::boot(&p, 1, Constraints::new(120 * 64, 96 * 64)).unwrap();
    let list = session.list(session.target("list").unwrap()).unwrap();
    for (child, len) in [(Child::Row(1), 10), (Child::Space(1, 12.), 4)] {
        let mut values = Vec::new();
        let calls = crate::state::work_tests::allocations(|| values = nodes::fields(list, child));
        assert_eq!(calls, 1);
        assert_eq!(values.len(), len);
        assert_eq!(values.capacity(), len);
    }
}

#[test]
fn scroll_shares_site_body_reads_and_surviving_row_facts_and_recovers_on_refusal() {
    let plan = contract::compile(
        r##"component App:
  state rows: number[] = []
  state selected = 0
  action load(data: number[]):
    rows = data
  action select(i: number):
    selected = i
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=240 width=160 testId="list":
      for i in rows key=i:
        Row(i=i, active=(selected == i))

component Row:
  props:
    i: number
    active: bool
  view:
    view height=24 background-color=(active ? "#ffffff" : "#000000"):
      text `row-${i}`
"##,
    )
    .unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(160 * 64, 240 * 64)).unwrap();
    let id = s.target("list").unwrap();
    let data = Value::list((0..300).map(|i| Value::Number(i as f64)).collect());
    s.action(exact_plan::ActionsId(0), &[data]).unwrap();
    assert!((0..5).any(|_| s.report_window(id, 480.).unwrap().measured));
    let before = s.list(id).unwrap();
    let site_before = Rc::clone(&before.site);
    let subject_before = Rc::clone(&before.subject);
    let body_reads_before = Rc::clone(&before.body_reads);
    let survivor_facts: Vec<(Child, Rc<RowFacts>)> = before
        .mounted
        .iter()
        .filter(|m| matches!(m.child, Child::Row(_)))
        .map(|m| (m.child, Rc::clone(&m.facts)))
        .collect();

    assert!(!body_reads_before.is_empty());
    s.report_window(id, 528.).unwrap();
    let after = s.list(id).unwrap();
    assert!(Rc::ptr_eq(&site_before, &after.site));
    assert!(Rc::ptr_eq(&subject_before, &after.subject));
    assert!(Rc::ptr_eq(&body_reads_before, &after.body_reads));
    let mut shared_survivors = 0usize;
    for m in after.mounted.iter() {
        if let Some((_, prev_facts)) = survivor_facts.iter().find(|(c, _)| *c == m.child) {
            assert!(Rc::ptr_eq(prev_facts, &m.facts));
            shared_survivors += 1;
        }
    }
    assert!(shared_survivors > 10 && shared_survivors < survivor_facts.len());

    let live_before = after.mounts.live.clone();
    let mounted_before: Vec<_> = after.mounted.iter().map(|m| (m.child, m.slot)).collect();
    s.limits().outcome_records = s.core().outcomes().len();
    assert!(s.report_window(id, 1920.).is_err());
    let after_refusal = s.list(id).unwrap();
    assert_eq!(after_refusal.mounts.live, live_before);
    assert_eq!(
        after_refusal
            .mounted
            .iter()
            .map(|m| (m.child, m.slot))
            .collect::<Vec<_>>(),
        mounted_before
    );

    s.limits().outcome_records = usize::MAX;
    s.action(
        exact_plan::ActionsId(0),
        &[Value::list(vec![Value::Number(7.)])],
    )
    .unwrap();
    let live = &s.list(id).unwrap().mounts.live;
    assert!(live.len() < 10);
    #[cfg(not(exact_core_no_std))]
    assert!(
        live.capacity() <= 64,
        "one row retained {} slots",
        live.capacity()
    );
}
