use super::*;
use exact_core_engine::CoreEngine;
use exact_scene::Label;

fn open(source: &str) -> (CoreEngine, Snapshot, u32) {
    let plan = contract::compile(source).unwrap();
    let mut engine = CoreEngine::new(plan, 1, host(VIEWPORT)).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    present(&mut engine, &mut scene);
    let select = scene.item(scene.tables().roots[0]).unwrap().children[0];
    (engine, scene, select)
}

fn options(scene: &Snapshot, id: u32) -> Vec<(&str, &str)> {
    scene
        .item(id)
        .unwrap()
        .children
        .iter()
        .map(|&child| {
            (
                scene.row::<Text>(child).unwrap().1.as_str(),
                scene.row::<Label>(child).unwrap().1.as_str(),
            )
        })
        .collect()
}

fn press(engine: &mut CoreEngine, scene: &mut Snapshot) {
    let node = scene.item(scene.tables().roots[0]).unwrap().children[1];
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(engine, scene);
}

#[test]
fn keyed_options_follow_values_and_order() {
    let (mut engine, mut scene, select) = open(
        r#"type Plan = { id: string, name: string }
component App:
  state plan = "team"
  state plans = [Plan(id="free", name="Free"), Plan(id="team", name="Team"), Plan(id="old", name="Old")]
  action replace:
    plans = [Plan(id="team", name="New team"), Plan(id="free", name="Free"), Plan(id="pro", name="Pro")]
  action pick(v: string):
    plan = v
  view:
    column:
      select value=plan change=pick aria-label="Plan":
        for p in plans key=p.id:
          option p.name value=p.id
      button "Replace" press=replace
"#,
    );
    assert_eq!(
        options(&scene, select),
        [("Free", "free"), ("Team", "team"), ("Old", "old")]
    );
    let first = scene.item(select).unwrap().children.clone();
    press(&mut engine, &mut scene);
    assert_eq!(
        options(&scene, select),
        [("New team", "team"), ("Free", "free"), ("Pro", "pro")]
    );
    assert_eq!(
        scene.item(select).unwrap().children[..2],
        [first[1], first[0]]
    );
    assert_eq!(
        engine.post(Event::Text {
            node: select,
            text: "pro".into()
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(select).unwrap().1, "pro");
}

#[test]
fn resource_options_arrive_after_the_bound_value() {
    let (mut engine, mut scene, select) = open(
        r#"type Plan = { id: string, name: string }
source load() -> Plan[]?:
  url "https://example.org/plans"
component App:
  state plan = "long-unmatched-plan-id"
  resource plans = load() as shape Plan[]?
  view:
    column:
      select bind=plan align-self="flex-start" aria-label="Plan":
        match plans:
          some(rows):
            for p in rows key=p.id:
              option p.name value=p.id
          none:
            option "Loading" value=""
"#,
    );
    assert_eq!(options(&scene, select), [("Loading", "")]);
    #[cfg(all(exact_select_control, not(exact_host_appkit)))]
    assert_eq!(scene.item(select).unwrap().node.width, 7. * 8. + MENU_PAD);
    let work = engine.take_work();
    let reply = exact_engine_api::Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"[{"id":"long-unmatched-plan-id","name":"Team"}]"#.to_vec(),
    };
    assert_eq!(
        engine.deliver(&work[0].capability, reply),
        Verdict::Accepted
    );
    present(&mut engine, &mut scene);
    assert_eq!(
        options(&scene, select),
        [("Team", "long-unmatched-plan-id")]
    );
    assert_eq!(
        scene.row::<Text>(select).unwrap().1,
        "long-unmatched-plan-id"
    );
    #[cfg(all(exact_select_control, not(exact_host_appkit)))]
    assert_eq!(scene.item(select).unwrap().node.width, 4. * 8. + MENU_PAD);
}

#[test]
fn conditional_option_between_fixed_choices() {
    let (mut engine, mut scene, select) = open(
        r#"component App:
  state plan = ""
  state showBusiness = false
  action toggle:
    showBusiness = !showBusiness
  view:
    column:
      select bind=plan aria-label="Plan":
        option "Free" value="free"
        if showBusiness:
          option "Business" value="business"
        option "Team" value="team"
      button "Toggle" press=toggle
"#,
    );
    assert_eq!(scene.row::<Text>(select).unwrap().1, "");
    let fixed = [("Free", "free"), ("Team", "team")];
    assert_eq!(options(&scene, select), fixed);
    press(&mut engine, &mut scene);
    assert_eq!(
        options(&scene, select),
        [fixed[0], ("Business", "business"), fixed[1]]
    );
    press(&mut engine, &mut scene);
    assert_eq!(options(&scene, select), fixed);
}

#[test]
fn matched_options_in_a_component_slot() {
    let (mut engine, mut scene, select) = open(
        r#"component App:
  state paid = some("Team")
  action reset:
    paid = none
  view:
    column:
      Picker():
        match paid:
          some(name):
            Choice(name=name)
          none:
            option "Free" value="free"
      button "Reset" press=reset
component Picker:
  slot
  view:
    select aria-label="Plan":
      children
component Choice:
  props:
    name: string
  view:
    option name value="team"
"#,
    );
    assert_eq!(options(&scene, select), [("Team", "team")]);
    press(&mut engine, &mut scene);
    assert_eq!(options(&scene, select), [("Free", "free")]);
}
