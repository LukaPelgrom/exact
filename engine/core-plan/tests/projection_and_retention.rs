use exact_core::layout_seam::Constraints;
use exact_core_plan::{boot_selected, StyleColumn};
use exact_plan::{ActionsId, EventKind, Plan, SlotsId, Value};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct LiveAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
}

// SAFETY: Every request forwards directly to the system allocator.
unsafe impl GlobalAlloc for LiveAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|c| c.set(c.get() + layout.size() as isize));
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            let _ = LIVE_BYTES.try_with(|c| c.set(c.get() + layout.size() as isize));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = LIVE_BYTES.try_with(|c| c.set(c.get() - layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, new_size) };
        if !next.is_null() {
            let _ = LIVE_BYTES
                .try_with(|c| c.set(c.get() + new_size as isize - layout.size() as isize));
        }
        next
    }
}

#[global_allocator]
static ALLOC: LiveAlloc = LiveAlloc;

fn live_bytes() -> isize {
    LIVE_BYTES.with(Cell::get)
}

fn compile_frames(src: &str) -> Plan {
    let plan = contract::compile_at_tier(src, contract::ComponentTier::Frames).unwrap();
    Plan::decode(&plan.encode()).unwrap()
}

fn dynamic_links() -> exact_core_plan::Links {
    let mut links = exact_core_link::dynamic(StyleColumn::Web);
    links.property_mask |= exact_core_plan::COMPONENTS | exact_core_plan::WINDOWS;
    links
}

fn drain(session: &mut exact_core_plan::Session) {
    if let Some(rev) = session.take_revision() {
        session.acknowledge(rev.epoch).unwrap();
    }
    session.release_records();
    session.forget_outcomes();
}

fn all_texts(session: &exact_core_plan::Session) -> Vec<String> {
    let r = session.reader();
    let mut out = Vec::new();
    let mut stack = r.node_at(0).map(|n| vec![n.id]).unwrap_or_default();
    while let Some(id) = stack.pop() {
        if let Some(node) = r.get(id) {
            let s = node.text.try_string().unwrap();
            if !s.is_empty() {
                out.push(s);
            }
            let order = r.child_order(id);
            for i in (0..order.len()).rev() {
                if let Some(child) = order.get(i) {
                    stack.push(child);
                }
            }
        }
    }
    out
}

fn make_rows(prefix: &str, count: usize) -> Vec<Value> {
    (0..count)
        .map(|i| {
            Value::record(vec![
                Value::str(&format!("{prefix}-{i}")),
                Value::str(&format!("author-{}", i % 5)),
                Value::str(&format!("payload-{prefix}-{i}")),
            ])
        })
        .collect()
}

#[test]
fn key_identity_handles_numbers_duplicates_and_non_finite_keys() {
    use exact_core_regions::key_identity;

    assert_eq!(key_identity(&Value::Number(0.0)).as_deref(), Some("n:0"));
    assert_eq!(key_identity(&Value::Number(-0.0)).as_deref(), Some("n:0"));
    assert_eq!(key_identity(&Value::Number(42.0)).as_deref(), Some("n:42"));
    assert_eq!(
        key_identity(&Value::Number(999_999_999_999_999.0)).as_deref(),
        Some("n:999999999999999")
    );
    assert_eq!(
        key_identity(&Value::Number(1_000_000_000_000_000.0)).as_deref(),
        Some("n:1000000000000000")
    );
    assert_eq!(
        key_identity(&Value::Number(9_007_199_254_740_991.0)).as_deref(),
        Some("n:9007199254740991")
    );
    assert_eq!(
        key_identity(&Value::Number(-3.25)).as_deref(),
        Some("n:-3.25")
    );
    assert_eq!(key_identity(&Value::Bool(true)).as_deref(), Some("b:true"));
    assert_eq!(
        key_identity(&Value::Bool(false)).as_deref(),
        Some("b:false")
    );
    assert_eq!(
        key_identity(&Value::str("d1:colon")).as_deref(),
        Some("s:d1:colon")
    );
    assert_eq!(key_identity(&Value::Number(f64::NAN)), None);
    assert_eq!(key_identity(&Value::Number(f64::INFINITY)), None);
    assert_eq!(key_identity(&Value::Number(f64::NEG_INFINITY)), None);
    assert_eq!(key_identity(&Value::Unit), None);

    const SRC: &str = r#"component App:
  state keys: string[] = ["a", "a", "b", "a"]
  action setKeys(next: string[]):
    keys = next
  view:
    column:
      for k in keys key=k:
        text k
"#;
    let plan = compile_frames(SRC);
    let mut s = boot_selected(
        &plan,
        1,
        Constraints::new(400 * 64, 300 * 64),
        "/",
        0.,
        dynamic_links(),
    )
    .unwrap();
    assert_eq!(all_texts(&s), ["a", "a", "b", "a"]);
    let before_ids = {
        let r = s.reader();
        let root = r.node_at(0).unwrap().id;
        let order = r.child_order(root);
        (0..order.len())
            .map(|i| order.get(i).unwrap())
            .collect::<Vec<_>>()
    };
    // Keep prefix ["a", "a"], change tail so seeded duplicate counting must continue from d2:.
    let next = Value::list(vec![
        Value::str("a"),
        Value::str("a"),
        Value::str("a"),
        Value::str("c"),
    ]);
    s.action(ActionsId(0), &[next]).unwrap();
    assert_eq!(all_texts(&s), ["a", "a", "a", "c"]);
    let after_ids = {
        let r = s.reader();
        let root = r.node_at(0).unwrap().id;
        let order = r.child_order(root);
        (0..order.len())
            .map(|i| order.get(i).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(after_ids[0], before_ids[0]);
    assert_eq!(after_ids[1], before_ids[1]);
    assert_eq!(after_ids[2], before_ids[3]);
    assert_ne!(after_ids[0], after_ids[1]);
    assert_ne!(after_ids[1], after_ids[2]);
}

#[test]
fn scoped_arms_isolate_stateless_lists_beside_stateful_components() {
    const SRC: &str = r##"type Row = {
  id: string,
  author: string,
  body: string,
}
component App:
  state items: Row[] = []
  state picked = -1
  action setItems(next: Row[]):
    items = next
  action pick(id: number):
    picked = id
  view:
    row:
      column width=200:
        for i in range(4) key=i:
          NavItem(id=i, label=`Nav-${i}`, active=(i == picked), onPick=pick)
      Panel(heading=`Picked ${picked}`):
        for r in items key=r.id:
          StatelessRow(author=r.author, body=r.body)
component Panel(heading: string):
  slot
  view:
    column:
      text heading
      children
component NavItem(id: number, label: string, active: bool, onPick: action):
  state clicks = 0
  action hit:
    clicks = clicks + 1
  view:
    column:
      button press=onPick(id) testId=`pick-${id}`:
        text label
      button press=hit testId=`local-${id}`:
        text (active ? `active:${clicks}` : `idle:${clicks}`)
component StatelessRow(author: string, body: string):
  view:
    row:
      text author
      text body
"##;
    let plan = compile_frames(SRC);
    let mut s = boot_selected(
        &plan,
        1,
        Constraints::new(800 * 64, 500 * 64),
        "/",
        0.,
        dynamic_links(),
    )
    .unwrap();
    let batch_a = Value::list(make_rows("a", 12));
    let batch_b = Value::list(make_rows("b", 12));
    s.action(ActionsId(0), &[batch_a]).unwrap();
    drain(&mut s);

    // Curried action prop and component-local slot both work beside the stateless list.
    let pick2 = s.target("pick-2").unwrap();
    s.dispatch(pick2, EventKind::Press, None).unwrap();
    let local2 = s.target("local-2").unwrap();
    s.dispatch(local2, EventKind::Press, None).unwrap();
    drain(&mut s);
    let texts = all_texts(&s);
    assert!(texts.contains(&"Picked 2".to_owned()));
    assert!(texts.contains(&"active:1".to_owned()));
    assert!(texts.contains(&"payload-a-11".to_owned()));

    // Replacing the stateless list inside the slot fill preserves NavItem local slots.
    s.action(ActionsId(0), &[batch_b]).unwrap();
    drain(&mut s);
    let texts = all_texts(&s);
    assert!(texts.contains(&"Picked 2".to_owned()));
    assert!(texts.contains(&"active:1".to_owned()));
    assert!(texts.contains(&"payload-b-11".to_owned()));
    assert!(!texts.contains(&"payload-a-0".to_owned()));
}

#[test]
fn rows_disjoint_swap_reorder_and_burst_trim_stay_exact_and_bounded() {
    const SRC: &str = r##"type Row = {
  id: string,
  author: string,
  body: string,
}
component App:
  state items: Row[] = []
  state selected = ""
  action setItems(next: Row[]):
    items = next
  view:
    column:
      for r in items key=r.id:
        column background-color=(r.id == selected ? "#1e293b" : "#0f172a"):
          text r.author
          text r.body
"##;
    let plan = compile_frames(SRC);
    let bounds = Constraints::new(800 * 64, 600 * 64);
    let all = make_rows("stream", 640);
    let other = make_rows("other", 240);

    let mut s = boot_selected(&plan, 1, bounds, "/", 0., dynamic_links()).unwrap();
    let initial = Value::list(all[..8].to_vec());
    s.action(ActionsId(0), &[initial.clone()]).unwrap();
    drain(&mut s);

    // Full zero-survivor swap then partial reorder with moved rows.
    s.action(ActionsId(0), &[Value::list(other)]).unwrap();
    drain(&mut s);
    s.action(ActionsId(0), &[Value::list(all[..50].to_vec())])
        .unwrap();
    drain(&mut s);
    let mut reordered = Vec::with_capacity(60);
    reordered.extend_from_slice(&all[40..60]);
    reordered.extend_from_slice(&all[10..40]);
    reordered.extend_from_slice(&all[0..10]);
    let reordered_val = Value::list(reordered);
    s.action(ActionsId(0), &[reordered_val.clone()]).unwrap();
    drain(&mut s);

    let mut cold = boot_selected(&plan, 2, bounds, "/", 0., dynamic_links()).unwrap();
    cold.action(ActionsId(0), &[reordered_val]).unwrap();
    assert_eq!(all_texts(&s), all_texts(&cold));
    drop(cold);

    // Burst append along one shared backing slice, then trim back to 8 rows.
    s.action(ActionsId(0), &[initial.clone()]).unwrap();
    drain(&mut s);
    for count in [64usize, 160, 320, 640] {
        s.action(ActionsId(0), &[Value::list(all[..count].to_vec())])
            .unwrap();
        drain(&mut s);
    }
    let live_peak = live_bytes();
    // A refused action at high water must leave the mounted rows intact.
    let before = all_texts(&s);
    assert!(s.action(ActionsId(0), &[Value::Number(1.0)]).is_err());
    assert_eq!(all_texts(&s), before);
    drop(before);
    s.action(ActionsId(0), &[initial.clone()]).unwrap();
    drain(&mut s);
    let live_trimmed = live_bytes();

    let mut cold_small = boot_selected(&plan, 3, bounds, "/", 0., dynamic_links()).unwrap();
    cold_small.action(ActionsId(0), &[initial]).unwrap();
    assert_eq!(all_texts(&s), all_texts(&cold_small));
    drop(cold_small);

    // Trimming 640 -> 8 must release the bulk of the burst heap (rows + kept buffer).
    assert!(
        live_trimmed < live_peak,
        "expected trim to release burst memory: peak={live_peak}, trimmed={live_trimmed}"
    );
    drop(s);
}

#[test]
fn virtualized_list_swap_and_burst_trim_release_high_water_capacity() {
    const SRC: &str = r##"type Row = {
  id: string,
  author: string,
  body: string,
}
component App:
  state items: Row[] = []
  state selected = ""
  action setItems(next: Row[]):
    items = next
  view:
    list listStyle="none" virtualized=true estimated-item-height=40 height=480 width=600:
      for r in items key=r.id:
        column height=40 background-color=(r.id == selected ? "#1e293b" : "#0f172a"):
          text r.author
          text r.body
"##;
    let plan = compile_frames(SRC);
    let bounds = Constraints::new(600 * 64, 480 * 64);
    let all = make_rows("vstream", 640);
    let alt = make_rows("valt", 240);

    let mut s = boot_selected(&plan, 1, bounds, "/", 0., dynamic_links()).unwrap();
    let small = Value::list(all[..16].to_vec());
    s.action(ActionsId(0), &[small.clone()]).unwrap();
    drain(&mut s);

    // Disjoint full replacement followed by two burst-append/trim cycles (16 -> 640 -> 16).
    s.action(ActionsId(0), &[Value::list(alt)]).unwrap();
    drain(&mut s);
    s.action(ActionsId(0), &[small.clone()]).unwrap();
    drain(&mut s);
    let mut cycle = || {
        for count in [64usize, 160, 320, 640] {
            s.action(ActionsId(0), &[Value::list(all[..count].to_vec())])
                .unwrap();
            drain(&mut s);
        }
        let peak = live_bytes();
        s.action(ActionsId(0), &[small.clone()]).unwrap();
        drain(&mut s);
        let after = live_bytes();
        (peak, after)
    };
    let (peak1, after1) = cycle();
    let (peak2, after2) = cycle();

    let mut cold = boot_selected(&plan, 2, bounds, "/", 0., dynamic_links()).unwrap();
    cold.action(ActionsId(0), &[small]).unwrap();
    assert_eq!(all_texts(&s), all_texts(&cold));
    drop(cold);
    drop(s);

    // Trimming 640 -> 16 must release burst storage and stay flat across repeated cycles.
    assert!(
        after1 < peak1 - 64 * 1024,
        "cycle 1 trim did not release burst storage: peak={peak1}, after={after1}"
    );
    assert!(
        after2 < peak2 - 64 * 1024,
        "cycle 2 trim did not release burst storage: peak={peak2}, after={after2}"
    );
    assert!(
        after2 <= after1 + 4096,
        "retained live bytes grew across repeated burst/trim cycles: c1={after1}, c2={after2}"
    );
}

#[test]
fn settlement_direct_loads_dynamic_reads_and_multi_write_last_write_wins() {
    const SRC: &str = r#"component App:
  state flag = true
  state left = "L0"
  state right = "R0"
  state count = 0
  derive active = flag ? left : right
  derive alias1 = active
  derive alias2 = alias1
  derive countAlias = count
  action setFlag(v: bool):
    flag = v
  action setLeft(v: string):
    left = v
  action setRight(v: string):
    right = v
  action bumpTwice:
    let base = count
    count = base + 1
    count = base + 5
  view:
    column:
      text alias2
      text `${countAlias}`
"#;
    let plan = compile_frames(SRC);
    let mut s = boot_selected(
        &plan,
        1,
        Constraints::new(400 * 64, 300 * 64),
        "/",
        0.,
        dynamic_links(),
    )
    .unwrap();
    assert_eq!(all_texts(&s), ["L0", "0"]);

    // Switch dynamic read set from {flag, left} to {flag, right}.
    s.action(ActionsId(0), &[Value::Bool(false)]).unwrap();
    assert_eq!(all_texts(&s), ["R0", "0"]);

    // Updating `right` must now propagate through the direct LoadDerive chain.
    s.action(ActionsId(2), &[Value::str("R1")]).unwrap();
    assert_eq!(all_texts(&s), ["R1", "0"]);

    // Updating `left` must leave `alias2` unchanged while still updating slot `left`.
    s.action(ActionsId(1), &[Value::str("L1")]).unwrap();
    assert_eq!(all_texts(&s), ["R1", "0"]);
    assert_eq!(s.slot(SlotsId(1)), Some(&Value::str("L1")));

    // Multi-write action to the same slot keeps the last write.
    s.action(ActionsId(3), &[]).unwrap();
    assert_eq!(all_texts(&s), ["R1", "5"]);
    assert_eq!(s.slot(SlotsId(3)), Some(&Value::Number(5.0)));

    // Switching back to `flag = true` observes the previously stored `L1`.
    s.action(ActionsId(0), &[Value::Bool(true)]).unwrap();
    assert_eq!(all_texts(&s), ["L1", "5"]);
}

#[test]
fn settlement_respects_a_linked_evaluator() {
    let plan = compile_frames(
        r#"component App:
  state label = "before"
  action update:
    label = "after"
  view:
    text label
"#,
    );
    let mut links = dynamic_links();
    links.run = Some(|steps, plan, scope| {
        let value = exact_core_eval::run(steps, plan, scope)?;
        if steps.last().is_some_and(|s| s.pc == 5) && value == Value::str("after") {
            return Ok(Value::str("linked"));
        }
        Ok(value)
    });
    let mut s = boot_selected(&plan, 1, Default::default(), "/", 0., links).unwrap();
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::str("after")));
    assert_eq!(all_texts(&s), ["linked"]);
}
