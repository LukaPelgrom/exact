use super::*;

#[test]
fn select_detects_unauthored_and_authored_tablists() {
    let compiled = contract::compile(
        r#"component App:
  state key = ""
  action remember(value: string):
    key = value
  view:
    column:
      row role="tablist":
        button role="tab" keyup=remember:
          text key
      row role="tablist":
        button role="tab":
          text "Two"
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    let selection = select(&plan);
    assert!(selection.script.is_some());
    assert_eq!(selection.authored, BTreeSet::from([1]));
}

#[test]
fn recovery_is_selected_by_the_group_that_can_lose_its_stop() {
    let cases = [
        (
            "tablist",
            r#"button "One" role="tab" disabled=gone"#,
            Some(Script::Roving),
        ),
        (
            "tablist",
            "if !gone:\n        button \"One\" role=\"tab\"",
            Some(Script::Roving),
        ),
        (
            "toolbar",
            r#"button "One" tabindex=(gone ? -1 : 0)"#,
            Some(Script::Roving),
        ),
        ("toolbar", r#"button "One""#, None),
        (
            "radiogroup",
            r#"button "One" role="radio""#,
            Some(Script::Roving),
        ),
        (
            "menu",
            "button \"Open\"\n      button \"Save\"",
            Some(Script::Roving),
        ),
        ("group", r#"button "One" disabled=gone tabindex=0"#, None),
    ];
    for (role, children, expected) in cases {
        let compiled = contract::compile(&format!(
            r#"component App:
  state gone = false
  action hide:
    gone = true
  view:
    row role="{role}":
      {children}
      button "Hide" press=hide
"#
        ))
        .unwrap();
        assert_eq!(
            select(&Plan::new(&compiled)).script,
            expected,
            "{role} {children}"
        );
    }
}

#[test]
fn a_selected_arm_takes_precedence_without_changing_the_cached_guard() {
    let compiled = contract::compile(
        r#"component App:
  view:
    column:
      if false:
        row role="tablist":
          button "One" role="tab"
          button "Two" role="tab"
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    assert_eq!(select_arms(&plan, BTreeMap::new()).script, None);
    let selected = BTreeMap::from([(0, 0)]);
    assert_eq!(select_arms(&plan, selected).script, Some(Script::Tabs));
    assert_eq!(select_arms(&plan, BTreeMap::new()).script, None);
}
