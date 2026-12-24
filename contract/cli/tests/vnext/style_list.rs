//! `class=Base, style=[on ? Arm : none]`: which values of `Base` hold where the style is off
//! (LLP 1223.001 D2).

use super::{boot, view_id, EmptySource};
use contract_syntax::{Attr, Expr};

/// The properties a class keeps, with a value for the class and one for the conditional style.
const KEPT: [(&str, &str, &str); 10] = [
    ("background-color", "\"#0000ff\"", "\"#ff0000\""),
    ("box-sizing", "\"border-box\"", "\"content-box\""),
    ("color", "\"#0000ff\"", "\"#ff0000\""),
    ("height", "40", "30"),
    ("max-height", "40", "30"),
    ("max-width", "40", "30"),
    ("min-height", "40", "30"),
    ("min-width", "40", "30"),
    ("opacity", "0.5", "0.2"),
    ("width", "40", "30"),
];

fn page(styles: &str, view: &str, on: bool) -> String {
    let view = view.replace('\n', "\n    ");
    format!("{styles}component App:\n  state on = {on}\n  state more = true\n  view:\n    {view}\n")
}

/// The computed style of node `n`, without the record of who wrote each row.
fn style(source: &str) -> String {
    let (_, r) = boot(source, EmptySource);
    let style = format!("{:?}", r.kernel().node(view_id(&r, "n")).unwrap().style);
    style.split_once(", relative: ").unwrap().1.to_owned()
}

#[test]
fn a_class_keeps_its_value_where_a_conditional_style_omits_it() {
    for (name, class, arm) in KEPT {
        let styles = format!(
            "style Base:\n  {name}={class} z-index=1\nstyle Arm:\n  {name}={arm}\nstyle Other:\n  order=2\n"
        );
        let node = |attrs: &str, on| {
            style(&page(
                &styles,
                &format!("column(class=Base, {attrs}testId=\"n\")"),
                on,
            ))
        };
        for (list, with, without) in [
            ("on ? Arm : none", "none, Arm", "none"),
            ("!on ? none : Arm", "none, Arm", "none"),
            ("on ? Arm : Other", "none, Arm", "none, Other"),
            ("on ? (more ? Arm : none) : none", "none, Arm", "none"),
            ("Other, on ? Arm : none", "Other, Arm", "none, Other"),
            (
                "on ? Arm : none, more ? Other : Arm",
                "Arm, Other",
                "none, Other",
            ),
        ] {
            for (on, plain) in [(true, with), (false, without)] {
                assert_eq!(
                    node(&format!("style=[{list}], "), on),
                    node(&format!("style=[{plain}], "), on),
                    "{name} in [{list}] with on={on}"
                );
            }
        }
        let own = node(&format!("style=[on ? Arm : none], {name}={arm}, "), false);
        assert_eq!(
            own,
            node(&format!("{name}={arm}, "), false),
            "{name} of its own"
        );
    }
}

/// An element takes the class's value in a condition wherever it takes the class and the style.
#[test]
fn a_kept_value_is_no_reason_to_refuse_an_element() {
    const ELEMENTS: [&str; 16] = [
        "column(ATTRS)",
        "view(ATTRS)",
        "scroll(ATTRS)",
        "text(\"a\", ATTRS)",
        "h2(\"a\", ATTRS)",
        "text:\n  text(\"a\", href=\"/a\", ATTRS)",
        "text:\n  image(\"a.png\", alt=\"a\", width=9, height=9, ATTRS)",
        "image(\"a.png\", alt=\"a\", ATTRS)",
        "button(\"a\", ATTRS)",
        "button(appearance=\"auto\", ATTRS):\n  text(\"a\")",
        "input(aria-label=\"a\", ATTRS)",
        "box(glassGroup=4, ATTRS)",
        "svg(ATTRS):\n  path(d=\"M0 0L1 1\")",
        "svg(width=9, height=9):\n  path(d=\"M0 0L1 1\", ATTRS)",
        "list(listStyle=\"inset-grouped\", ATTRS):\n  section:\n    button(\"a\")",
        "list(listStyle=\"inset-grouped\"):\n  section:\n    button(\"a\", ATTRS)",
    ];
    type Compile = fn(&str) -> Result<exact_plan::Plan, contract::CompileError>;
    let hosts: [(&str, Compile); 2] = [
        ("pixels", contract::compile),
        ("terminal", contract::compile_terminal),
    ];
    let mut checked = 0;
    for (host, compile) in hosts {
        for (name, class, arm) in KEPT {
            // Values that some elements or hosts take in fewer places than a literal one.
            for class in [
                class,
                "0",
                "\"light-dark(#000000, #ffffff)\"",
                "\"transparent\"",
            ] {
                for state in ["", "  :disabled:\n    opacity=0.1\n"] {
                    let styles = format!(
                        "style Base:\n  {name}={class}\nstyle Arm:\n  {name}={arm}\n{state}"
                    );
                    for element in ELEMENTS {
                        let compiles = |attrs: &str| {
                            compile(&page(&styles, &element.replace("ATTRS", attrs), false))
                        };
                        let alone = "style=[on ? Arm : none]";
                        if compiles("class=Base").is_err() || compiles(alone).is_err() {
                            continue;
                        }
                        checked += 1;
                        if let Err(e) = compiles(&format!("class=Base, {alone}")) {
                            panic!(
                                "{host}: {name}={class} on {element}: {} {}",
                                e.id, e.message
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 300, "{checked}");
}

/// Everywhere else the style's own condition decides alone, as if written on the element.
#[test]
fn a_conditional_style_clears_every_other_value_of_a_class() {
    let column = "column(ATTRS)";
    let mut kept = Vec::new();
    for (shape, class, name, arm, element) in [
        (
            "a choice of classes",
            "(on ? Base : Other)",
            "opacity=0.5",
            "0.2",
            column,
        ),
        (
            "a class with a state",
            "Stated",
            "opacity=0.5",
            "0.2",
            column,
        ),
        (
            "a class with a shorthand",
            "Spaced",
            "opacity=0.5",
            "0.2",
            column,
        ),
        (
            "a value that `@media` changes",
            "Base",
            "opacity=0.5\n  @media (min-width: 600px):\n    opacity=0.8",
            "0.2",
            column,
        ),
        ("a size with a unit", "Base", "width=\"50%\"", "30", column),
        (
            "a longhand that a shorthand writes",
            "Base",
            "padding-top=4",
            "3",
            column,
        ),
        (
            "a shorthand",
            "Base",
            "outline=\"6px solid #ff0000\"",
            "\"none\"",
            column,
        ),
        (
            "the weight of a heading",
            "Base",
            "font-weight=700",
            "300",
            "text(\"a\", ATTRS, role=\"heading\", aria-level=(on ? 1 : 3))",
        ),
        (
            "the overflow of a glass group",
            "Base",
            "overflow=\"scroll\"",
            "\"hidden\"",
            "box(ATTRS, glassGroup=4, height=40)",
        ),
        (
            "a module tag",
            "Base",
            "width=320",
            "200",
            "ghostty-terminal(ATTRS, mode=\"x\")",
        ),
    ] {
        let property = name.split('=').next().unwrap();
        let styles = format!(
            "style Base:\n  {name}\nstyle Other:\n  {name}\nstyle Stated:\n  {name}\n  :disabled:\n    color=\"#cccccc\"\nstyle Spaced:\n  {name} padding=4\nstyle Arm:\n  {property}={arm}\n"
        );
        let plan = |attrs: &str| {
            let source = page(&styles, &element.replace("ATTRS", attrs), false);
            contract::compile(&source).map(|plan| plan.encode())
        };
        let own = plan(&format!("{property}=(on ? {arm} : none), class={class}"));
        let own = own.unwrap_or_else(|e| panic!("{shape}: {} {}", e.id, e.message));
        let conditional = plan(&format!("class={class}, style=[on ? Arm : none]"));
        if conditional.ok() != Some(own) {
            kept.push(shape);
        }
    }
    assert!(kept.is_empty(), "{kept:?}");
}

#[test]
fn every_attribute_that_writes_several_rows_is_a_shorthand() {
    for (name, ..) in contract_lower::style_names::STYLE_NAMES {
        let rows = contract_lower::tags::rows(&Attr {
            name: (*name).into(),
            value: Expr::Str("x".into(), Default::default()),
            span: Default::default(),
            written: true,
        });
        assert!(
            rows.len() < 2 || contract_syntax::STYLE_SHORTHANDS.contains(name),
            "{name}"
        );
    }
}
