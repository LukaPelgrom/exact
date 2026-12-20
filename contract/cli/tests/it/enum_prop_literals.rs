//! A literal passed through an inline enum prop has the same style as through a string prop.

use crate::style_snapshot::{project, style};

fn through(ty: &str, view: &str, value: &str) -> String {
    argument(ty, view, &format!("\"{value}\""))
}

fn argument(ty: &str, view: &str, value: &str) -> String {
    format!(
        r#"component App
  state calls = 0
  action seen
    calls = calls + 1
  view
    T(p={value}, seen=seen)
component T
  props
    p: {ty}
    seen: action
  view
    {view}
"#
    )
}

fn inline(value: &str) -> String {
    format!("enum<\"{value}\", \"zz\">")
}

#[test]
fn a_shorthand_splits_the_literal_of_an_inline_enum_prop() {
    for (attr, value) in [
        ("padding", "4px 8px"),
        ("margin", "1px 2px 3px"),
        ("border-radius", "4px 8px"),
        ("gap", "4px 8px"),
        ("border", "1px solid red"),
        ("outline", "2px solid red"),
        ("column-rule-width", "thin"),
        ("flex", "2 0 10px"),
        ("transform", "scale(1.2)"),
    ] {
        let view = format!("view testId=\"t\" {attr}=p width=100 height=50");
        let want = project(&through("string", &view, value));
        let got = project(&through(&inline(value), &view, value));
        assert_eq!(style(&got, "t"), style(&want, "t"), "{attr}");
    }
}

#[test]
fn an_enum_literal_emits_the_same_plan_as_a_string() {
    for (view, value) in [("text \"t\" font=p", "unset"), ("view width=p", "4px")] {
        let plan = |ty| {
            contract::compile(&through(ty, view, value))
                .unwrap()
                .encode()
        };
        assert_eq!(plan(&inline(value)), plan("string"), "{view}");
    }
}

#[test]
fn the_literal_of_an_inline_enum_prop_is_checked_as_written() {
    for (view, value, want) in [
        ("view padding=p", "nonsense", Some("lower-attr-value")),
        ("view gap=p", "1px 2px 3px", Some("lower-attr-value")),
        ("view user-select=p", "none", None),
        (
            "view user-select=p",
            "contain",
            Some("lower-css-user-select"),
        ),
        ("view content-visibility=p", "auto", None),
        ("view contain-intrinsic-height=p", "auto 100px", None),
        ("view -exact-safe-area-ignore=p", "none", None),
        ("view font-family=p", "serif", None),
        ("view list-style=p", "none", None),
        ("view intersect=seen intersect-margin=p", "200px 0px", None),
        (
            "view intersect=seen intersect-margin=p",
            "two px",
            Some("lower-intersect-margin"),
        ),
    ] {
        for ty in ["string", &inline(value)] {
            let got = contract::compile(&through(ty, view, value))
                .err()
                .map(|e| e.id);
            assert_eq!(got.as_deref(), want, "{view} with {value:?} as {ty}");
        }
    }
    let choice = argument(
        r#"enum<"serif", "monospace">"#,
        "view font-family=p",
        r#"(calls == 0 ? "serif" : "monospace")"#,
    );
    contract::compile(&choice).unwrap();
    let bad_width = through(&inline("nonsense"), "view width=p", "nonsense");
    let error = contract::compile(&bad_width).unwrap_err();
    assert_eq!(error.id, "lower-attr-value");
    assert_eq!(error.span.line, 6, "the argument at the call site");
    let bad = through(&inline("0"), "view padding=p", "4px 8px");
    assert_eq!(contract::compile(&bad).unwrap_err().id, "type-prop");
}
