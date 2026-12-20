use crate::accepted;

pub(super) const BADGES: &str = r#"component App:
  state dark = false
  action flip:
    dark = !dark
  provide:
    tone = dark ? "dark" : "light"
    pressed = dark
  view:
    column:
      button "flip" press=flip testId="flip"
      Badge(label="a")
      Frame():
        Badge(label="b")
      Badge(label="c")
component Frame:
  slot
  provide:
    tone = "frame"
    pressed = true
  view:
    row:
      children
component Badge:
  props:
    label: string
  inject:
    tone: string
    pressed: bool
  derive caption = `${label} ${tone}`
  view:
    row gap=4:
      text caption testId=label aria-pressed=pressed
test "flip":
  expect text "a" == "a light"
  tap "flip"
  expect text "b" == "b dark"
  tap "flip"
  expect text "c" == "c light"
"#;

pub(super) const CHOICES: &str = r#"component App:
  state selected = ""
  action choose(label: string):
    selected = label
  provide:
    current = selected
    pick = choose
  view:
    column:
      Wrap(label="a")
      Wrap(label="b")
      Choice(label="c")
component Wrap(label: string):
  view:
    row:
      Choice(label=label)
component Choice(label: string):
  inject:
    pick: action(string)
    current: string
  action select:
    pick(label)
  view:
    column:
      button appearance="none" press=pick(label) testId=label:
        text `${label}/${current}` testId=`text-${label}`
      button "select" appearance="none" press=select testId=`select-${label}`
test "pick":
  tap "a"
  expect text "text-b" == "b/a"
  tap "select-b"
  expect text "text-c" == "c/b"
  tap "c"
  expect text "text-a" == "a/c"
"#;

#[test]
fn uses_that_read_an_inject_share_one_body() {
    let (compiled, _) = accepted(BADGES);
    assert_eq!(compiled.component_defs.len(), 1);
    assert_eq!(compiled.component_uses.len(), 3);
}

#[test]
fn nested_uses_keep_the_callers_injected_value_and_action() {
    let (plan, _) = accepted(CHOICES);
    assert_eq!(plan.component_defs.len(), 1);
    assert_eq!(plan.str(plan.component_defs[0].name), "Choice");
    assert_eq!(plan.component_uses.len(), 3);
    assert_eq!(plan.component_use_actions.len(), 3);
}

#[test]
fn injected_svg_tints_need_the_same_literal_proof_as_props() {
    let src = r##"component App:
  state color = "#ef4444"
  provide:
    tint = color
  view:
    column:
      Icon()
      Icon()
component Icon:
  inject:
    tint: string
  view:
    svg width=16 height=16 viewBox="0 0 24 24" color=tint:
      path d="M2 2h20v20H2z" fill="currentColor"
"##;
    let (dynamic, inline) = accepted(src);
    assert_eq!(dynamic.encode(), inline.encode());
    let literal = src.replace("tint = color", r##"tint = "#ef4444""##);
    let (shared, _) = accepted(&literal);
    assert_eq!(shared.component_uses.len(), 2);
}
