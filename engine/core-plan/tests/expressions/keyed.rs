use super::refuse_rotation;

#[test]
fn uikit_rotation_checks_an_inlined_guard_in_its_own_row() {
    use exact_plan::Opcode;
    let mut plan = contract::compile(
        r#"component App:
  state rows = ["a", "b"]
  view:
    column:
      for s in rows key=s:
        text s
      for r in rows key=r:
        Disclosure(expanded=(r == "a"))
component Disclosure(expanded: bool):
  state visible = true
  view:
    if visible:
      image "symbol:forward-chevron" width=10 height=10 rotate=(expanded ? "90deg" : "0deg")
"#,
    )
    .unwrap();
    assert!(plan.component_defs.is_empty());
    assert_eq!(plan.derives.len(), 1);
    let guard = plan.derives[0].clone();
    assert!(guard.unsettled && guard.owner.is_some());
    exact_core_link::admit_ios(&plan, false).unwrap();
    exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();

    // A sibling has the same item type but is outside the disclosure's scope.
    for owner in [None, Some(exact_plan::ArmsId(plan.regions[0].arms.start))] {
        plan.derives[0].owner = owner;
        refuse_rotation(&plan);
    }
    plan.derives[0].owner = guard.owner;
    assert_eq!(plan.code(guard.body)[0], Opcode::LoadItem as u8);
    plan.code.to_mut()[guard.body.offset as usize] = Opcode::LoadIndex as u8;
    refuse_rotation(&plan);
}

#[test]
fn uikit_rotation_checks_the_selected_field_of_each_keyed_record() {
    use exact_plan::{bytecode::instructions, Opcode};
    let mut plan = contract::compile(
        r#"type Card = {
  id: string,
  distance: number,
}
component App:
  state cards = [Card(id="a", distance=-1), Card(id="b", distance=1)]
  view:
    row:
      for card in cards key=card.id:
        text "Photo" rotate=(card.distance < 0 ? "-5deg" : "5deg") transition="rotate 250ms linear"
"#,
    )
    .unwrap();
    exact_core_link::admit_ios(&plan, false).unwrap();
    exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
    let expr = plan
        .bindings
        .iter()
        .find(exact_core_plan::presentation::rotates)
        .unwrap()
        .expr;
    let field = instructions(plan.code(expr))
        .map(Result::unwrap)
        .find(|i| i.op == Opcode::Field)
        .unwrap();
    // The first field is a string. The third lies outside the card.
    for index in [0, 2] {
        plan.code.to_mut()[expr.offset as usize + field.pc + 1] = index;
        refuse_rotation(&plan);
    }
}

#[test]
fn continuous_rotation_selects_only_planar_presenters() {
    use exact_core_link::{emit_android, emit_appkit, emit_uikit, plan_uses_android_transforms};
    let source = r#"component App:
  state distance = 0
  view:
    text "Photo" rotate=(distance * 5)
"#;
    for angle in ["(distance * 5)", "distance"] {
        let p = contract::compile(&source.replace("(distance * 5)", angle)).unwrap();
        assert!(plan_uses_android_transforms(&p));
        for product in [
            emit_uikit(&p, false, false, true, false),
            emit_appkit(&p, false, false, true, false),
            emit_android(&p),
        ] {
            let product = product.unwrap();
            assert!(product.contains(".rotation_checks::<"));
            assert!(!product.contains("PaintOp::rotation("));
            assert!(!product.contains("parse_scalar_open"));
        }
        assert!(emit_uikit(&p, false, false, false, false).is_err());
    }
    let container = source
        .replace("text \"Photo\"", "column")
        .trim_end()
        .to_owned()
        + ":\n      text \"Photo\"\n";
    let p = contract::compile(&container).unwrap();
    assert!(emit_android(&p).unwrap_err().contains("rotate"));
    for value in ["`${distance}deg`", "`x ${distance}deg`"] {
        let p = contract::compile(&source.replace("(distance * 5)", value)).unwrap();
        refuse_rotation(&p);
        assert!(emit_appkit(&p, false, false, true, false).is_err());
        assert!(emit_android(&p).is_err());
    }
}

#[cfg(all(exact_native, not(exact_host_appkit)))]
#[test]
fn continuous_rotation_and_translation_share_each_mounted_sample() {
    use super::*;
    let source = r#"component App:
  state distance = 0
  state sides = [-1, 1]
  action drag(next: number):
    distance = next
  view:
    column:
      for side in sides key=side:
        text "Photo" translate=`${distance * side * 20}px 0px` rotate=(distance * side * 5)
"#;
    let plan = contract::compile(source).unwrap();
    let mut s = boot(
        &plan,
        1,
        Default::default(),
        exact_core_plan::StyleColumn::Ios,
    )
    .unwrap();
    for distance in [-2.5, -0.75, 0., 2.5] {
        s.action(ActionsId(0), &[Value::Number(distance)]).unwrap();
        for (i, side) in [(1, -1.), (2, 1.)] {
            let row = s.reader().node_at(i).unwrap();
            assert_eq!(
                row.properties
                    .style_choice(exact_schema::StyleId::RotateAxis as u16),
                None
            );
            let reader = s.style_reader();
            let paint = reader.paint(1, &row, [60., 20.]).unwrap();
            let offset = distance as f32 * side;
            assert_eq!(paint.translate, Some([offset * 20., 0.]));
            assert_eq!(
                paint.rotation.unwrap().transform(),
                ([0., 0., 1.], offset * 5.)
            );
        }
    }
}

#[cfg(all(exact_native, not(exact_host_appkit)))]
#[test]
fn continuous_rotation_refuses_overflow_before_publishing_the_pose() {
    use super::*;
    let p = contract::compile(
        r#"component App:
  state distance = 1
  action drag(next: number):
    distance = next
  view:
    text "Photo" translate=(distance > 1 ? "20px 0px" : "10px 0px") rotate=(distance * 5)
"#,
    )
    .unwrap();
    let mut session = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Ios).unwrap();
    for input in [f32::MAX as f64, f64::MAX] {
        session
            .action(ActionsId(0), &[Value::Number(input)])
            .unwrap_err();
        assert_eq!(session.slot(SlotsId(0)), Some(&Value::Number(1.)));
        let row = session.reader().node_at(0).unwrap();
        let reader = session.style_reader();
        let pose = reader.paint(0, &row, [60., 20.]).unwrap();
        assert_eq!(pose.translate, Some([10., 0.]));
        assert_eq!(pose.rotation.unwrap().transform(), ([0., 0., 1.], 5.));
    }
}
