//! Class choices and unwritten style rows (LLP 1172.013 E2).
use crate::exact_runner::{Event, Kernel, Runner};
use exact_kernel_style::Dimension;

#[test]
fn a_class_chooses_among_several_styles_and_none_by_state() {
    let src = r#"style Small
  padding-top=4
  opacity=0.25
style Medium
  padding-top=8
  opacity=0.5
style Large
  padding-top=16
  font-family="serif"
  margin-top=2

component App
  state n = 0
  action next
    n = n + 1
  view
    column
      button "Next" press=next testId="next"
      text "a" class=(n == 0 ? Small : n == 1 ? Medium : n == 2 ? Large : none) testId="a"
      Label(size="md")
      text "plain" class=none testId="plain"
      text "large" class=Large testId="large"

component Label
  props
    size: string
  view
    text "b" class=(size == "sm" ? Small : size == "md" ? Medium : Large) testId="b"
"#;
    let plan = contract::bake(contract::compile(src).unwrap(), ()).unwrap();
    let mut r = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let style = |r: &Runner, id: &str| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .clone()
    };
    let next = {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("next")[0]).unwrap().id
    };
    let plain = style(&r, "plain");
    let large = style(&r, "large");
    assert_ne!(large.font_family, plain.font_family);
    for (i, (padding, opacity)) in [(4., 0.25), (8., 0.5), (16., 1.), (0., 1.)]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            r.dispatch(next, Event::Press).unwrap();
        }
        let a = style(&r, "a");
        assert_eq!(a.padding_top, Dimension::Points(padding));
        assert_eq!(a.opacity, opacity);
        let expected = if i == 2 { &large } else { &plain };
        assert_eq!(a.font_family, expected.font_family);
        assert_eq!(a.margin_top, expected.margin_top);
    }
    assert_eq!(style(&r, "b").padding_top, Dimension::Points(8.0));
    let dead = src.replace("? Medium : Large", "? Medium : Missing");
    assert_eq!(
        contract::compile(&dead).unwrap_err().id,
        "lower-unknown-class"
    );
}

#[test]
fn class_limit_counts_arms_before_folding_or_deduplication() {
    let source = |n| {
        format!(
            "style A\n  opacity=0.5\ncomponent App\n  view\n    text \"x\" class=({}none)\n",
            "false ? A : ".repeat(n)
        )
    };
    contract::compile(&source(15)).unwrap();
    let error = contract::compile(&source(16)).unwrap_err();
    assert_eq!(error.id, "type-class-limit");
    assert!(error.message.contains("17"), "{error}");
}
