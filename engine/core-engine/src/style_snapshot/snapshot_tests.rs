use super::*;

#[test]
fn viewport_gates_read_opening_state_before_late_slots_capture_the_answer() {
    let plan = contract::compile(
        r#"type Size = { width: number }
component App:
  state enabled = false
  resource size = exactViewport() when enabled as shape Size
  resource measured = exactViewport() when size.width > 0 as shape Size
  view:
    Capture(width=measured.width)
component Capture:
  props:
    width: number
  state initial = width
  view:
    text "Captured" testId=`initial-${initial}`
"#,
    )
    .unwrap();
    let closed = project_static_snapshot(&plan, &[]).unwrap();
    assert!(closed.resource_is_placeholder("measured"));
    assert!(closed.find_by_test_id("initial-0").is_some());
    let open = project_static_snapshot(&plan, &[("enabled", Value::Bool(true))]).unwrap();
    assert!(!open.resource_is_placeholder("measured"));
    assert!(open.find_by_test_id("initial-390").is_some());
}

#[test]
fn literal_values_match_the_evaluator_byte_for_byte() {
    let plan = contract::compile("component App:\n  view:\n    text \"literal\"\n").unwrap();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    let codes = [
        Value::Unit,
        Value::NONE,
        Value::Bool(false),
        Value::Bool(true),
        Value::Number(-0.0),
        Value::str("a long literal string"),
    ]
    .map(|value| builder.constant(&value));
    let plan = builder.finish().unwrap();
    let snapshot = project_static_snapshot(&plan, &[]).unwrap();
    for code in codes {
        let plan = snapshot.plan();
        let expected = snapshot.eval.eval_program(plan, code, &[], None).unwrap();
        let literal = index::eval_literal(plan, code).unwrap();
        assert_eq!(literal.to_bytes(), expected.to_bytes());
    }
}

#[test]
fn standalone_loads_match_tracked_evaluation_in_nested_frames() {
    use exact_plan::asm::Asm;
    let plan = contract::compile("component App:\n  view:\n    text \"literal\"\n").unwrap();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    let number = builder.primitive(exact_plan::TypeKind::Number);
    let constant = builder.constant(&Value::Number(5.0));
    let slot = builder.slot("count", number, constant);
    let derive = builder.derive("total", number, constant);
    let mut codes = [(); 5].map(|_| Asm::new());
    codes[0].load_item(1);
    codes[1].load_index(1);
    codes[2].load_bound(0);
    codes[3].load_slot(slot);
    codes[4].load_derive(derive);
    let codes = codes.map(|asm| builder.code(asm));
    let plan = builder.finish().unwrap();
    let snapshot = project_static_snapshot(&plan, &[]).unwrap();
    let plan = snapshot.plan();
    let row = DevFrame::new(FrameKind::Row {
        region: 0,
        item: Value::str("item"),
        index: 9,
        key: "row".into(),
        ordinal: 0,
        key_value: Value::str("row"),
    });
    let mut bound = DevFrame::new(FrameKind::Bound {
        region: 1,
        arm: 0,
        value: Value::str("nested"),
    });
    bound.slots.push((slot.0, Value::Number(7.0)));
    let frames = [Rc::new(row), Rc::new(bound)];
    let mut reads = Vec::new();
    for code in codes {
        let direct = snapshot.eval.eval_in(plan, code, &frames).unwrap();
        let tracked = snapshot
            .eval
            .eval_program(plan, code, &frames, Some(&mut reads))
            .unwrap();
        assert_eq!(direct, tracked);
    }
    assert_eq!(
        reads,
        [
            (Opcode::LoadSlot, slot.0.into()),
            (Opcode::LoadDerive, derive.0.into())
        ]
    );
}

#[test]
fn views_in_one_row_share_a_frame() {
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      for item in ["a", "b"] key=item:
        column testId=item:
          text item
"#,
    )
    .unwrap();
    let snapshot = project_static_snapshot(&plan, &[]).unwrap();
    let frames = |view| &snapshot.site_entry(view).unwrap().1;
    let a = snapshot.find_views_by_test_id("a")[0];
    let b = snapshot.find_views_by_test_id("b")[0];
    let child = snapshot.view_node(a).unwrap().children()[0];
    assert!(Rc::ptr_eq(frames(a), frames(child)));
    assert!(!Rc::ptr_eq(frames(a), frames(b)));
}

#[test]
fn blog_lookup_uses_the_article_slug() {
    let path = std::path::Path::new("../../apps/web-fixture/static-blog/app.contract");
    let (plan, _) = contract::compile_path_mapped(path).unwrap();
    let index = Rc::new(PlanIndex::new(Arc::new(plan)));
    let view =
        project_static_snapshot_indexed(&index, "/articles/layout-solvers", None, &[]).unwrap();
    assert!(view.journal().next().is_none());
    assert!(index.groups.borrow().values().any(|rows| {
        rows.as_ref()
            .is_some_and(|m| m.contains_key("layout-solvers"))
    }));
}

#[test]
fn filtering_by_outer_key_keeps_equal_rows_in_source_order() {
    let source = r#"type Ticket = {
  id: number,
  team: string,
}
component App:
  derive tickets = range(3).map(i => Ticket(id=i, team=`team-${i % 2}`))
  view:
    column:
      for team in ["team-0", "missing"] key=team:
        for t in tickets.filter(t => t.team == team) key=t.id:
          text t.team testId=`ticket-${t.id}`
"#;
    let index = Rc::new(PlanIndex::new(Arc::new(contract::compile(source).unwrap())));
    let view = project_static_snapshot_indexed(&index, "/", None, &[]).unwrap();
    assert!(!index.groups.borrow().is_empty());
    let tickets = ["ticket-0", "ticket-2"].map(|id| view.find_views_by_test_id(id)[0]);
    assert_eq!(view.view_node(view.roots()[0]).unwrap().children(), tickets);
}

#[test]
fn packed_plan_index_keeps_compact_child_layout_and_list_parity() {
    let source = r#"component App:
  state shown = true
  derive items = ["alpha", "beta", "gamma"]
  view:
    Wrapper():
      if shown:
        list listStyle="none" virtualized=true estimated-item-height=24 height=120 width=200 testId="list":
          for item in items key=item:
            Row(label=item)

component Wrapper:
  slot
  view:
    column testId="root":
      children

component Row:
  props:
    label: string
  view:
    text label testId=`item-${label}`
"#;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    let index = Rc::new(PlanIndex::new(Arc::new(plan)));
    assert_eq!(std::mem::size_of_val(&index.root_children[0]), 4);
    assert_eq!(index.each_by_parent.len(), 1);
    let view = project_static_snapshot_indexed(&index, "/", None, &[]).unwrap();
    let unique = |name: &str| {
        let ids = view.find_views_by_test_id(name);
        assert_eq!(ids.len(), 1, "{name}");
        ids[0]
    };
    let root = unique("root");
    let list = unique("list");
    let rows = ["item-alpha", "item-beta", "item-gamma"].map(unique);
    assert_eq!(view.roots(), [root]);
    assert_eq!(view.view_node(root).unwrap().children(), [list]);
    assert_eq!(view.view_node(list).unwrap().children(), rows);
    let collection = view.collection(list).unwrap();
    assert_eq!(collection.count, rows.len());
    assert_eq!(collection.rows.len(), rows.len());
    for (index, root) in rows.into_iter().enumerate() {
        assert_eq!(collection.rows[index], SsrCollectionRow { index, root });
    }
}

#[test]
fn children_report_the_steps_to_the_row_that_shows_them() {
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      Rows(names=["a", "b"]):
        text "shown" testId="shown"
      Rows(names=["c"]):
        text "other"
component Rows(names: string[]):
  slot
  view:
    column:
      for name in names key=name:
        children
"#,
    )
    .unwrap();
    let snapshot = project_static_snapshot(&plan, &[]).unwrap();
    let mut rows = Vec::new();
    for (view, ..) in snapshot.view_sites_all() {
        let node = snapshot.view_node(view).unwrap();
        if node.props.str(PropId::TestId) != Some("shown") {
            continue;
        }
        let steps: Vec<_> = snapshot.view_occurrences(view).collect();
        let [SsrOccurrence::Fill(_, shown)] = &steps[..] else {
            panic!("children have one step in their caller");
        };
        let [SsrOccurrence::Component(_), SsrOccurrence::Row(_, key, 0)] = &shown[..] else {
            panic!("the step leads through the component to its row");
        };
        rows.push(key.as_str().unwrap().to_owned());
    }
    assert_eq!(rows, ["a", "b"]);
}
