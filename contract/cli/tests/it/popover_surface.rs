//! A popover's default surface: the compiler marks a `popover` whose author wrote no
//! background, border, shadow or material, on it or its class, in any state
//! (`defaultSurface`), for a host that paints the popover to draw the platform's surface
//! under it.

use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Runner, Value};
use exact_kernel_style::PropId;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

const APP: &str = r##"style Card
  border-width=1
  border-style="solid"

component App
  view
    column
      button popovertarget="bare" testId="open"
        text "Open"
      column id="bare" popover="auto" padding=12 width="19rem" testId="bare"
        text "Popover text"
      column id="round" popover="auto" border-radius=12 testId="round"
        text "Rounded"
      column id="filled" popover="auto" background-color="white" testId="filled"
        text "Filled"
      column id="classed" popover="auto" class=Card testId="classed"
        text "Classed"
      column id="shadowed" popover="auto" box-shadow="0 2px 8px black" testId="shadowed"
        text "Shadowed"
      column id="glass" popover="auto" backgroundMaterial="glass" testId="glass"
        text "Glass"
      column id="hovered" popover="auto" testId="hovered"
        :hover
          background-color = "#dddddd"
        text "Hovered"
      column id="pressed" popover="auto" testId="pressed"
        :active
          background-color="#dddddd"
        text "Pressed"
      column id="clipped" popover="auto" background-clip="padding-box" testId="clipped"
        text "Clipped"
      column id="menu" popover="auto" role="menu" testId="menu"
        button testId="item"
          text "Item"
      column testId="plain"
        text "No popover"
"##;

#[test]
fn a_popover_whose_author_wrote_no_surface_is_marked_for_the_platforms() {
    let plan = contract::bake(
        contract::compile(APP).unwrap_or_else(|e| panic!("{e}")),
        NoData,
    )
    .unwrap();
    let r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let marked = |t: &str| {
        let node = k.node_by_key(k.find_by_test_id(t)[0]).unwrap();
        node.props.bool(PropId::DefaultSurface) == Some(true)
    };
    assert!(marked("bare"), "no surface: the platform's");
    assert!(marked("round"), "a corner draws no surface");
    assert!(marked("clipped"), "nor does a background's clip alone");
    for t in [
        "filled", "classed", "shadowed", "glass", "hovered", "pressed", "menu", "plain", "open",
    ] {
        assert!(!marked(t), "{t}");
    }
}

#[test]
fn default_surface_is_the_compilers() {
    let e = contract::compile(
        "component App\n  view\n    column popover=\"auto\" defaultSurface=true\n      text \"x\"\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "lower-default-surface", "{}", e.message);
}

#[test]
fn a_class_choices_active_arm_decides_whether_the_surface_is_authored() {
    for surface in [
        "background-color=\"transparent\"",
        "box-shadow=\"none\"",
        "border-width=0",
    ] {
        let source = format!(
            r#"style Card
  {surface}
style Plain
  border-radius=12
component App
  state on = false
  action flip
    on = !on
  view
    column
      button testId="flip" press=flip
        text "Flip"
      column popover="auto" testId="yes" class=(on ? Card : Plain)
      column popover="auto" testId="no" class=(on ? Plain : Card)
      column popover="auto" testId="nested" class=(on ? none : !on ? Card : Plain)
      column popover="auto" testId="own" class=(on ? Card : Plain) background-color="transparent"
      column popover="auto" testId="both" class=(on ? Card : Card)
"#
        );
        let plan = contract::bake(
            contract::compile(&source).unwrap_or_else(|e| panic!("{surface}: {e}")),
            NoData,
        )
        .unwrap();
        let mut r = Runner::boot(
            plan,
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        for on in [false, true, false] {
            for (id, expected) in [
                ("yes", !on),
                ("no", on),
                ("nested", on),
                ("own", false),
                ("both", false),
            ] {
                let k = r.kernel();
                let node = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
                assert_eq!(
                    node.props.bool(PropId::DefaultSurface) == Some(true),
                    expected,
                    "{surface}: {id}, on={on}"
                );
            }
            let k = r.kernel();
            let flip = k.node_by_key(k.find_by_test_id("flip")[0]).unwrap().id;
            r.dispatch(flip, crate::exact_runner::Event::Press).unwrap();
        }
    }
}

#[test]
fn interestfor_resolves_each_match_arm_separately() {
    let app = r#"enum Mode = Edit | View
component App:
  state mode: Mode = Mode.Edit
  view:
    main:
      match mode:
        Edit:
          column:
            button "Edit" interestfor="tip"
            text "Change" id="tip" popover="hint"
        View:
          column:
            button "View" interestfor="tip"
            text "Inspect" id="tip" popover="hint"
"#;
    contract::compile(app).unwrap();
    let sibling = app.replace(r#""Inspect" id="tip""#, r#""Inspect" id="other""#);
    let error = contract::compile(&sibling).unwrap_err();
    assert!(error.message.contains("interestfor"), "{error}");
}

#[test]
fn interestfor_names_a_tooltip_in_the_same_row() {
    let app = r#"component App:
  view:
    column:
      for label in ["a", "b"] key=label:
        Row(label=label)
component Row(label: string):
  view:
    column:
      button label interestfor="tip"
      text label id="tip" popover="hint"
"#;
    for trigger in [
        "button",
        "a href=\"https://example.org\"",
        "link href=\"/save\"",
    ] {
        contract::compile(&app.replace(
            "button label",
            &format!("{trigger} aria-label=label width=100 height=24"),
        ))
        .unwrap_or_else(|why| panic!("{trigger}: {why}"));
    }
    contract::compile(&app.replace("popover=\"hint\"", "role=\"tooltip\" popover=\"manual\""))
        .unwrap();
    for bad in [
        app.replace("button label", "view"),
        app.replace("id=\"tip\"", "id=\"other\""),
        app.replace("popover=\"hint\"", ""),
        app.replace("popover=\"hint\"", "popover=\"auto\""),
        app.replace("interestfor=\"tip\"", "interestfor=label"),
        app.replace("      text label id=\"tip\" popover=\"hint\"", "")
            .replace(
                "      for label",
                "      text \"Other\" id=\"tip\" popover=\"hint\"\n      for label",
            ),
    ] {
        let err = contract::compile(&bad).unwrap_err();
        assert!(
            err.message.contains("interestfor") && err.message.contains("hint"),
            "{err}"
        );
    }
}
