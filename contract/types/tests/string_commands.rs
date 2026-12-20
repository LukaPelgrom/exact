//! Flat enums supply strings to host commands.

use contract_syntax::parse;
use contract_types::check;

const CALLS: &[(&str, &str)] = &[
    ("setRangeText(v, v)", "type-set-range-text"),
    (r#"setRangeText("field", v, 0, 1)"#, "type-set-range-text"),
    ("setRangeText(v, v, 0, 0, v)", "type-set-range-text"),
    (
        r#"setRangeText("field", "x", 0, 1, v)"#,
        "type-set-range-text",
    ),
    ("showPopover(v)", "type-popover-command"),
    (r#"showPopover("panel", source=v)"#, "type-popover-command"),
    ("togglePopover(v, source=v)", "type-popover-command"),
    ("hidePopover(v)", "type-popover-command"),
    ("setMode(v, v)", "type-set-mode"),
    (r#"setMode("density", v)"#, "type-set-mode"),
];

fn refusal(state: &str, call: &str) -> Option<&'static str> {
    let src = format!(
        "component App:\n  state v: {state}\n  action go:\n    {call}\n  view:\n    button(\"Go\", press=go)\n"
    );
    let file = parse(&src).unwrap();
    check(&file, |_| false).err().map(|e| e.id)
}

#[test]
fn an_enum_is_a_string_argument() {
    let mut refused = Vec::new();
    for &(call, _) in CALLS {
        for state in [r#"string = "end""#, r#"enum<"start", "end"> = "end""#] {
            if let Some(id) = refusal(state, call) {
                refused.push(format!("{call} with {state}: {id}"));
            }
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
}

#[test]
fn another_type_is_still_refused() {
    for &(call, id) in CALLS {
        assert_eq!(refusal("bool = true", call), Some(id), "{call}");
    }
}

#[test]
fn every_enum_member_must_be_a_root_font_size() {
    let call = "setRootFontSize(v)";
    for state in [
        r#"string = "medium""#,
        r#"enum<"medium", "125%"> = "medium""#,
    ] {
        assert_eq!(refusal(state, call), None, "{state}");
    }
    for state in [
        "bool = true",
        r#"enum<"medium", "end"> = "medium""#,
        r#"enum<"medium", "0%"> = "medium""#,
    ] {
        assert_eq!(refusal(state, call), Some("type-root-font-size"), "{state}");
    }
}
