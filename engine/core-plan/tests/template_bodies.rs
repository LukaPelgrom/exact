//! Each arm checks distinct bodies once and shares steps across equal bindings.
use exact_core_eval::{lower, Step};
use exact_core_link::{admit, boot};
use exact_plan::{ActionsId, Code, Opcode, Plan};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

struct Counting;
thread_local! {
    /// Allocations, and the bytes they hold now.
    static COUNT: Cell<(usize, isize)> = const { Cell::new((0, 0)) };
}
fn charge(calls: usize, size: isize) {
    let _ = COUNT.try_with(|c| {
        let (n, bytes) = c.get();
        c.set((n + calls, bytes + size));
    });
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        charge(1, layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        charge(0, -(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        charge(1, size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, size) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

const ROWS: usize = 2000;

/// A document of `rows` rows in a branch, and a keyed list beside it. A row's text is one
/// of four when `distinct` is false.
fn source(rows: usize, distinct: bool) -> String {
    let mut s = String::from(
        "component App:\n  state visible = false\n  state items = [\"a\", \"b\", \"c\"]\n  action show:\n    visible = true\n    items = [\"c\", \"a\"]\n  view:\n    view:\n      for item in items key=item:\n        text item testId=\"item\"\n      if visible:\n",
    );
    for i in 0..rows {
        s.push_str(&format!(
            "        text \"{}\" testId=\"row\"\n",
            if distinct { i } else { i % 4 }
        ));
    }
    s.push_str("      else:\n        text \"hidden\" testId=\"row\"\n");
    s
}
fn compile(source: &str) -> Plan {
    let p = contract::compile(source).unwrap();
    let p = Plan::decode(&p.encode()).unwrap();
    assert!(admit(&p).unwrap().missing.is_empty());
    p
}
fn visible(s: &exact_core_plan::Session) -> Vec<String> {
    child_text(s, 0)
}
fn child_text(s: &exact_core_plan::Session, parent: u32) -> Vec<String> {
    let scene = s.reader();
    let order = scene.child_order(scene.node_at(parent).unwrap().id);
    (0..order.len())
        .map(|i| {
            scene
                .get(order.get(i).unwrap())
                .unwrap()
                .text
                .try_string()
                .unwrap()
        })
        .collect()
}
fn start(p: &Plan) -> Result<exact_core_plan::Session, String> {
    boot(p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
}

fn views(source: &mut String, indent: &str, count: usize) -> String {
    let mut pad = indent.to_owned();
    for _ in 0..count {
        source.push_str(&format!("{pad}view:\n"));
        pad.push_str("  ");
    }
    pad
}

#[test]
fn shared_component_depth_follows_the_mounted_path() {
    for depth in [126, 127] {
        let mut source = String::from("component App:\n  view:\n    column:\n      Card()\n");
        let pad = views(&mut source, "      ", depth);
        source.push_str(&format!("{pad}Card()\n"));
        source.push_str("component Card:\n  view:\n    text \"Card\"\n");
        let plan = compile(&source);
        assert_eq!(plan.component_uses.len(), 2);
        // The shared arm and its text add two levels at each call.
        if depth == 126 {
            let session = start(&plan).unwrap();
            let scene = session.reader();
            assert_eq!(scene.len(), 129);
            assert_eq!(scene.node_at(1).unwrap().text, "Card");
            assert_eq!(scene.node_at(128).unwrap().text, "Card");
        } else {
            let error = start(&plan)
                .err()
                .expect("mounted beyond the recursion limit");
            assert!(error.contains("regions.depth"), "{error}");
        }
    }
}

#[test]
fn kept_rows_count_the_enclosing_path_on_replay() {
    use exact_core_plan::{ActionError, StyleColumn};
    use exact_plan::{SlotsId, Value};

    for port in [
        r#"list virtualized=true listStyle="none" width=160 height=96 estimated-item-height=24"#,
        "view",
    ] {
        let mut source = String::from(
            "component App:\n  state extra = false\n  action deepen:\n    extra = true\n  view:\n",
        );
        // The interval starts below 129 flat views. Its inner row reaches
        // the same component as the outer one, at level 128 or 129.
        let root = views(&mut source, "    ", 129);
        source.push_str(&format!(
            "{root}for outer in range(1) key=outer:\n{root}  Card()\n"
        ));
        let pad = views(&mut source, &format!("{root}  "), 63);
        source.push_str(&format!(
            "{pad}{port}:
{pad}  for inner in range(1) key=inner:
{pad}    view height=24:
{pad}      if extra:
{pad}        view:
{pad}          Card()
{pad}      else:
{pad}        Card()
"
        ));
        source.push_str("component Card:\n  view:\n");
        let label = views(&mut source, "    ", 57);
        source.push_str(&format!(
            "{label}Label()\n{label}Label()\ncomponent Label:\n  view:\n    text \"Card\"\n"
        ));
        let plan = compile(&source);
        assert_eq!(plan.component_defs.len(), 2);
        let space = exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64);
        let mut session = boot(&plan, 1, space, StyleColumn::Web).unwrap();
        let scene = session.reader();
        let cards = (0..scene.len())
            .filter(|&i| scene.node_at(i).unwrap().text == "Card")
            .count();
        assert_eq!(cards, 4);
        let error = session.action(ActionsId(0), &[]).unwrap_err();
        assert!(
            matches!(error, ActionError::Trap(ref trap) if trap.constraint() == Some("regions.depth")),
            "{error:?}"
        );
        assert_eq!(session.slot(SlotsId(0)), Some(&Value::Bool(false)));
        assert_eq!(session.reader().epoch(), scene.epoch());
    }
}

#[test]
fn component_position_checks_ancestors_above_the_flat_limit() {
    let mut source = String::from("component App:\n  view:\n    view width=25:\n");
    let pad = views(&mut source, "      ", 149);
    // Eight calls keep this component unexpanded. Each chain fits on its
    // own, but the absolute box has 258 ancestors through its caller.
    source.push_str(&format!("{pad}Card()\n").repeat(8));
    source.push_str("component Card:\n  view:\n");
    let pad = views(&mut source, "    ", 108);
    source.push_str(&format!(
        "{pad}view position=\"absolute\" right=0 height=3 width=3\n"
    ));
    let plan = contract::compile(&source).unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(plan.component_uses.len(), 8);
    let gaps = admit(&plan).unwrap().missing;
    assert_eq!(
        gaps.get("layout.positioned-viewport-geometry"),
        Some(&1),
        "{gaps:?}"
    );
}

#[test]
fn shared_bodies_render_every_row_in_order_through_regions() {
    for distinct in [false, true] {
        let p = compile(&source(ROWS, distinct));
        let mut s = start(&p).unwrap();
        assert_eq!(visible(&s), ["a", "b", "c", "hidden"]);
        s.action(ActionsId(0), &[]).unwrap();
        let expected = ["c", "a"]
            .into_iter()
            .map(String::from)
            .chain((0..ROWS).map(|i| (if distinct { i } else { i % 4 }).to_string()))
            .collect::<Vec<_>>();
        assert_eq!(visible(&s), expected);
    }
}

#[test]
fn a_malformed_shared_body_is_refused_at_boot() {
    let mut p = compile(&source(8, false));
    assert!(start(&p).is_ok());
    let offset = p.code.len() as u32;
    p.code.to_mut().extend([0xff, Opcode::Return as u8]);
    let bindings = p.bindings.iter().collect::<Vec<_>>();
    let last = p.code(bindings[bindings.len() - 1].expr).to_vec();
    let shared = (0..bindings.len())
        .filter(|&i| p.code(bindings[i].expr) == last)
        .collect::<Vec<_>>();
    assert!(shared.len() > 1, "equal bindings share their bytes");
    for i in shared {
        p.bindings.to_mut()[i].expr = Code { offset, len: 2 };
    }
    assert!(start(&p).is_err());
}

fn without_label(body: &[u8]) -> Result<Vec<Step>, String> {
    if body == [Opcode::LoadSlot as u8, 1, 0, 0, 0, Opcode::Return as u8] {
        return Err("unlinked slot read".into());
    }
    lower(body)
}

#[test]
fn a_missing_direct_load_refuses_the_reveal_and_preserves_the_previous_scene() {
    use exact_core_plan::{boot_selected, ActionError, StyleColumn};
    use exact_plan::{SlotsId, Value};
    let plan = compile(
        r#"component App:
  state show = false
  state label = "new"
  action reveal:
    show = true
  view:
    column:
      if show:
        text label
      else:
        text "old"
"#,
    );
    let mut links = exact_core_link::dynamic(StyleColumn::Web);
    links.body.lower = without_label;
    let mut session = boot_selected(&plan, 1, Default::default(), "/", 0., links).unwrap();
    for _ in 0..2 {
        let failure = session.action(ActionsId(0), &[]).unwrap_err();
        assert!(
            matches!(failure, ActionError::Trap(ref trap)
            if trap.constraint() == Some("regions.arm-bindings")),
            "{failure:?}"
        );
        assert_eq!(session.slot(SlotsId(0)), Some(&Value::Bool(false)));
        assert_eq!(visible(&session), ["old"]);
    }
}

#[test]
fn a_missing_slot_fill_body_refuses_entry_before_the_first_read() {
    use exact_core_plan::{boot_selected, ActionError, StyleColumn};
    use exact_plan::{SlotsId, Value};

    let plan = contract::compile_at_tier(
        r#"component App:
  state show = false
  state label = "new"
  state status = "old"
  action reveal:
    show = true
  action update:
    status = "updated"
  view:
    column:
      if show:
        Panel():
          Label(active=(!show))
          Label(active=show)
          text label
      else:
        Panel():
          text status
component Panel:
  slot
  view:
    column:
      children
component Label(active: bool):
  state ready = !active
  view:
    text (ready ? "ready" : "waiting")
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    let fill = plan
        .component_use_frames
        .iter()
        .find_map(|f| f.slot_arm)
        .unwrap();
    let mut control = start(&plan).unwrap();
    control.action(ActionsId(0), &[]).unwrap();
    assert_eq!(child_text(&control, 1), ["ready", "waiting", "new"]);

    let mut links = exact_core_link::dynamic(StyleColumn::Web);
    links.body.lower = |body| {
        let mut steps = without_label(body)?;
        // Only the fill's argument, initializer and text start with a read
        // followed by more work. Validation may lower them but never run them.
        if steps.len() > 2 && [Opcode::LoadSlot as u8, Opcode::LoadDerive as u8].contains(&body[0])
        {
            steps[0].run = |_, _| panic!("read before the whole fill was checked");
        }
        Ok(steps)
    };
    let mut session = boot_selected(&plan, 1, Default::default(), "/", 0., links).unwrap();
    let epoch = session.reader().epoch();
    for _ in 0..2 {
        let failure = session.action(ActionsId(0), &[]).unwrap_err();
        let ActionError::Trap(trap) = failure else {
            panic!("{failure:?}")
        };
        assert_eq!(trap.constraint(), Some("regions.arm-bindings"));
        let reason = trap.message(&plan);
        assert!(reason.contains("unlinked slot read"), "{reason}");
        assert!(
            reason.contains(&format!("region {}", plan.arm(fill).region.0)),
            "{reason}"
        );
        assert_eq!(session.slot(SlotsId(0)), Some(&Value::Bool(false)));
        assert_eq!(session.reader().epoch(), epoch);
        assert_eq!(child_text(&session, 1), ["old"]);
    }
    session.action(ActionsId(1), &[]).unwrap();
    assert_eq!(child_text(&session, 1), ["updated"]);
}

/// Boot allocations and retained bytes per row, and forest allocations for the extra rows.
fn boot_cost(distinct: bool) -> (f64, f64, usize) {
    let at = |rows| {
        let p = compile(&source(rows, distinct));
        COUNT.set((0, 0));
        let s = start(&p).unwrap();
        let (calls, held) = COUNT.get();
        drop(s);
        let before = COUNT.get().0;
        (exact_core_plan::REGIONS.lower)(&p, lower, None, None, None).unwrap();
        (calls, held, COUNT.get().0 - before)
    };
    let (small, small_held, small_forest) = at(ROWS / 2);
    let (large, large_held, large_forest) = at(ROWS);
    let rows = (ROWS / 2) as f64;
    (
        (large - small) as f64 / rows,
        (large_held - small_held) as f64 / rows,
        large_forest - small_forest,
    )
}

#[test]
fn flat_tables_bound_boot_cost_for_repeated_and_distinct_text() {
    let (equal, equal_held, repeated_forest) = boot_cost(false);
    let (distinct, distinct_held, distinct_forest) = boot_cost(true);
    println!(
        "per row: equal {equal:.2} allocations, {equal_held:.0} bytes held; \
         distinct {distinct:.2} allocations, {distinct_held:.0} bytes held"
    );
    assert!(equal < 12.0, "{equal} allocations per repeated row");
    assert!(equal_held < 180.0 && distinct_held < 180.0);
    // Closed labels require no temporary instruction pairs.
    println!("extra forest allocations: {repeated_forest} repeated, {distinct_forest} distinct");
    assert_eq!((distinct_forest, repeated_forest), (0, 0));
}

fn check_lowering(p: &Plan) {
    thread_local! {
        static CALLS: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    }
    fn counted(wire: &[u8]) -> Result<Vec<Step>, String> {
        CALLS.with_borrow_mut(|calls| calls.push(wire.to_vec()));
        lower(wire)
    }
    // The component fixture enters its definitions with the only conditional.
    // The document checks the row, the open arm and the closed arm separately.
    let mut expected = BTreeSet::new();
    for node in p.nodes.iter() {
        let group = node.arm.filter(|_| p.component_uses.is_empty());
        for id in node.bindings.iter() {
            expected.insert((group, p.code(p.binding(id).expr)));
        }
    }
    for (region, component) in p.regions.iter().zip(p.component_regions()) {
        if !component {
            expected.insert((None, p.code(region.subject)));
            if region.kind == exact_plan::RegionKind::Each {
                expected.insert((None, p.code(region.key)));
            }
        }
    }
    for arg in &p.args {
        expected.insert((None, p.code(arg.expr)));
    }
    for slot in &p.slots {
        if slot.owner.is_some() {
            expected.insert((None, p.code(slot.init)));
        }
    }
    let mut links = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
    links.regions.as_mut().unwrap().lower = |plan, _, styles, columns, template| {
        (exact_core_plan::REGIONS.lower)(plan, counted, styles, columns, template)
    };
    let mut session =
        exact_core_plan::boot_selected(p, 1, Default::default(), "/", 0., links).unwrap();
    if !p.actions.is_empty() {
        session.action(ActionsId(0), &[]).unwrap();
    }
    let mut calls = CALLS.take();
    let mut bodies: Vec<_> = expected.into_iter().map(|(_, body)| body).collect();
    calls.sort_unstable();
    bodies.sort_unstable();
    assert_eq!(calls, bodies);
}

#[test]
fn repeated_rows_lower_each_distinct_body_once() {
    let mut p = compile(&source(ROWS, false));
    check_lowering(&p);
    // One repeated binding has a separate wire range with identical contents.
    let i = p.bindings.len() - 1;
    let code = p.bindings.iter().last().unwrap().expr;
    let bytes = p.code(code).to_vec();
    let offset = p.code.len() as u32;
    p.code.to_mut().extend(bytes);
    p.bindings.to_mut()[i].expr.offset = offset;
    check_lowering(&p);
    // Every distinct label needs its own check.
    check_lowering(&compile(&source(128, true)));
}

#[test]
fn arguments_and_initializers_share_bodies_with_bindings() {
    let p = contract::compile_at_tier(
        r#"component App:
  view:
    view:
      if true:
        text "one" testId="two"
        Label(value="two")
        Label(value="three")
        Label(value="three")
component Label(value: string):
  state local = "two"
  view:
    text value testId=local
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(p.component_uses.len(), 3);
    assert!(p.slots.iter().any(|s| s.owner.is_some()));
    check_lowering(&p);
}

#[test]
fn opening_a_closed_arm_keeps_its_plan_paged() {
    let mut flat = compile(&source(8, false));
    flat.code.to_mut().resize(64 * 1024, Opcode::Return as u8);
    let p = Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&flat.encode()).unwrap();
    assert!(p.is_code_paged());
    let mut s = start(&p).unwrap();
    assert_eq!(visible(&s), ["a", "b", "c", "hidden"]);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(
        visible(&s),
        ["c", "a", "0", "1", "2", "3", "0", "1", "2", "3"]
    );
    assert!(!p.is_code_materialized());
}

#[test]
fn one_render_shares_the_stack_across_bindings_and_their_derives() {
    use exact_core_eval::{Scope, Trap};
    use exact_plan::{SlotsId, Value};
    use std::rc::Rc;

    struct Input {
        body: Rc<[Step]>,
        reads: usize,
    }
    impl Scope for Input {
        fn slot(&mut self, _: SlotsId, _: usize) -> Result<Value, Trap> {
            self.reads += 1;
            Ok(Value::str("row"))
        }
        fn executable(&self, id: u32) -> Option<Rc<[Step]>> {
            (id == 0).then(|| self.body.clone())
        }
        fn cut(&self, _: Option<u32>) -> Option<u16> {
            Some(0)
        }
    }

    let calls = |expr: &str, expected_reads| {
        let rows = format!("        text {expr}\n").repeat(32);
        let mut p = compile(&format!(
            "component App:\n  state label = \"row\"\n  derive title = label.toUpperCase()\n  view:\n    view:\n      if true:\n{rows}"
        ));
        // Execute the derive on every read so the measurement includes nested frames.
        p.derives[0].unsettled = true;
        let mut input = Input {
            body: lower(p.code(p.derives[0].body)).unwrap().into(),
            reads: 0,
        };
        let links = exact_core_plan::REGIONS;
        let forest = (links.lower)(&p, lower, None, None, None).unwrap();
        let render = |scope: &mut Input| {
            (links.render)(
                forest.as_ref(),
                &p,
                scope,
                &Default::default(),
                &Default::default(),
                &mut None,
            )
            .unwrap()
        };
        drop(render(&mut input));
        input.reads = 0;
        let before = COUNT.get().0;
        let (rows, _) = render(&mut input);
        let allocations = COUNT.get().0 - before;
        assert_eq!(input.reads, expected_reads);
        assert_eq!(rows.len(), 32);
        assert!(rows
            .iter()
            .all(|node| node.row.text == Some(Value::str("ROW"))));
        allocations
    };
    let literal = calls("\"ROW\"", 0);
    let dynamic = calls("title", 32);
    println!("32 text rows used {dynamic} allocations for bindings and {literal} for literals");
    assert!(
        dynamic <= literal + 1,
        "{dynamic} allocations for bindings, {literal} for literals"
    );
}
