use super::*;
use exact_core_engine::forms::Choices;

#[test]
fn seeded_select_matches_a_live_option_with_a_distinct_value() {
    let plan = contract::compile(include_str!(
        "../../../../host/macos/tests/select/app.contract"
    ))
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let update = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    };
    update(&mut engine, &mut scene);
    let find = |name: &str| {
        scene
            .reading_order()
            .into_iter()
            .find(|&id| scene.name(id).as_deref() == Some(name))
            .unwrap()
    };
    let (popup, hours, lock) = (find("Pickup"), find("Hours"), find("Lock"));
    let first = Choices::read(&scene, popup).expect("choices for the displayed select");
    let rows = &first.options;
    assert_eq!(first.selected, Some(1));
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0].title, rows[1].title);
    assert_eq!(rows[0].value, "west");
    assert_eq!(rows[1].value, "east");
    assert_eq!(rows[3].value, "");
    assert_eq!(rows[4].value, "Museum");
    assert_eq!(rows[5].value, "\u{304c}");
    assert_eq!(rows[6].value, "\u{304b}\u{3099}");
    assert!(!rows[2].enabled);
    assert!(!engine.choose(popup, &rows[2]).unwrap());
    assert!(!engine.choose(lock, &rows[0]).unwrap());
    let mut fake = rows[0].clone();
    fake.value = "east".into();
    assert!(!engine.choose(popup, &fake).unwrap());
    for &i in &[0, 3, 5, 6] {
        assert!(engine.choose(popup, &rows[i]).unwrap());
        update(&mut engine, &mut scene);
        assert_eq!(Choices::read(&scene, popup).unwrap().selected, Some(i));
    }
    let press = |node, engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        update(engine, scene);
    };
    press(hours, &mut engine, &mut scene);
    let now = Choices::read(&scene, popup).unwrap();
    assert_eq!(now.options[2].title, "Park open");
    assert!(!engine.choose(popup, &rows[2]).unwrap());
    assert!(engine.choose(popup, &now.options[2]).unwrap());
    update(&mut engine, &mut scene);
    press(hours, &mut engine, &mut scene);
    let closed = Choices::read(&scene, popup).unwrap();
    assert_eq!(closed.selected, Some(2));
    assert!(!closed.options[2].enabled);
    assert!(!engine.choose(popup, &now.options[2]).unwrap());
    press(lock, &mut engine, &mut scene);
    assert!(!engine.choose(popup, &rows[0]).unwrap());
}

#[test]
fn control_edits_supply_the_input_event() {
    use exact_core_engine::forms::ControlEdit;
    let plan = contract::compile(
        r#"component App:
  state done = false
  state news = true
  state level = 10
  state size = "s"
  state log = ""
  action note(e: InputEvent):
    log = e.value + (e.checked ? " on " : " off ") + e.selectionDirection
  action flip(checked: bool, e: InputEvent):
    done = checked
    note(e)
  action subscribe(checked: bool, e: InputEvent):
    news = checked
    note(e)
  action slide(value: number, e: InputEvent):
    level = value
    note(e)
  action fit(value: string, e: InputEvent):
    size = value
    note(e)
  view:
    column:
      input type="checkbox" checked=done change=flip aria-label="Done"
      input type="checkbox" switch checked=news value=(news ? "weekly" : "") input=subscribe aria-label="News"
      input type="range" min=0 max=50 step=5 value=level change=slide aria-label="Level"
      select value=size change=fit aria-label="Size":
        option "Small" value="s"
        option "Large" value="l"
      text log
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    present(&mut engine, &mut scene);
    let ids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let &[done, news, level, size, log] = ids.as_slice() else {
        panic!("unexpected controls projection")
    };
    let slide = ControlEdit::Adjust {
        value: 16.,
        commit: true,
    };
    for (node, edit, expected) in [
        (done, ControlEdit::Toggle, "on on none"),
        (news, ControlEdit::Toggle, "weekly off none"),
        (news, ControlEdit::Toggle, " on none"),
        (level, slide, "15 off none"),
    ] {
        assert!(engine.edit_control(node, edit).unwrap());
        present(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(log).unwrap().1, expected);
    }
    let large = Choices::read(&scene, size).unwrap().options[1].clone();
    assert!(engine.choose(size, &large).unwrap());
    present(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(log).unwrap().1, "l off none");
}

#[test]
fn seeded_forms_keep_boolean_state_and_commit_a_stepped_range_once() {
    use exact_core_engine::forms::{ControlEdit, FormState};
    let plan = contract::compile(include_str!(
        "../../../../host/linux/trials/gtk/controls.contract"
    ))
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let update = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    };
    update(&mut engine, &mut scene);
    let ids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let &[_, _, flag, _, include, _, amount, lock, summary, trail, steps] = ids.as_slice() else {
        panic!("unexpected Controls projection")
    };
    assert_eq!(
        engine.form_state(flag),
        Some(FormState::Toggle {
            checked: false,
            mixed: false
        })
    );
    assert_eq!(
        engine.form_state(include),
        Some(FormState::Toggle {
            checked: true,
            mixed: false
        })
    );
    assert_eq!(
        engine.form_state(amount),
        Some(FormState::Range {
            value: 10.,
            min: 5.,
            max: 50.,
            step: Some(5.)
        })
    );
    let toggle = ControlEdit::Toggle;
    assert!(!engine.edit_control(amount, toggle).unwrap());
    assert!(!engine
        .edit_control(
            amount,
            ControlEdit::Adjust {
                value: f64::NAN,
                commit: true
            }
        )
        .unwrap());
    for control in [flag, include] {
        assert!(engine.edit_control(control, toggle).unwrap());
        update(&mut engine, &mut scene);
    }
    assert_eq!(scene.row::<Text>(trail).unwrap().1, "Trail ICS");
    for (value, commit, expected) in [
        (16., false, "Status flagged unread 15"),
        (89., true, "Status flagged unread 50"),
    ] {
        assert!(engine
            .edit_control(amount, ControlEdit::Adjust { value, commit })
            .unwrap());
        update(&mut engine, &mut scene);
        assert_eq!(scene.row::<Text>(summary).unwrap().1, expected);
    }
    assert_eq!(scene.row::<Text>(steps).unwrap().1, "Adjustments 2 / 1");
    assert_eq!(engine.post(Event::Press { node: lock }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    update(&mut engine, &mut scene);
    assert!(!engine.edit_control(flag, toggle).unwrap());
    assert!(!engine.edit_control(include, toggle).unwrap());
    assert!(!engine
        .edit_control(
            amount,
            ControlEdit::Adjust {
                value: 5.,
                commit: true
            }
        )
        .unwrap());
}

#[test]
fn a_range_delivers_and_shows_a_maximum_on_a_step() {
    use exact_core_engine::forms::{ControlEdit, FormState};
    let plan = contract::compile(
        r#"component App:
  state amount = 1
  action edit(next: number):
    amount = next
  view:
    column:
      input type="range" min=0.8 max=1.4 step=0.05 value=amount input=edit aria-label="Text size"
      text `${amount}`
      input type="range" max="2.999999999999999" value=3 aria-label="Count"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    present(&mut engine, &mut scene);
    let ids = &scene.item(scene.tables().roots[0]).unwrap().children;
    let &[slider, amount, count] = ids.as_slice() else {
        panic!("unexpected range projection")
    };
    assert!(matches!(
        engine.form_state(count),
        Some(FormState::Range { value: 2.0, .. })
    ));
    let edit = ControlEdit::Adjust {
        value: 1.4,
        commit: false,
    };
    assert!(engine.edit_control(slider, edit).unwrap());
    present(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(amount).unwrap().1, "1.4");
    assert_eq!(
        engine.form_state(slider),
        Some(FormState::Range {
            value: 1.4,
            min: 0.8,
            max: 1.4,
            step: Some(0.05)
        })
    );
}
