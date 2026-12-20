//! A list call can widen a member literal to `string` during inference.

use contract_syntax::parse;
use contract_types::{check, TypeError};

const KIND: &str = r#"enum<"apple", "b">"#;

fn check_app(body: &str) -> Result<(), TypeError> {
    let src = format!("{body}  view:\n    text(\"x\")\n");
    let file = parse(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    check(&file, |_| false).map(|_| ())
}

#[test]
fn a_list_call_that_keeps_member_literals_is_an_enum_list() {
    check_app(&format!(
        r#"component App:
  state ks: {KIND}[] = []
  state joined: {KIND}[] = ["apple"].concat(["b"])
  state tail: {KIND}[] = ["b", "apple"].slice(1)
  state filtered: {KIND}[] = ["apple", "b"].filter(x => x != "b")
  state sorted: {KIND}[] = sortBy(["b", "apple"], x => x)
  state items: {KIND}[] = [["apple"], ["b"]].flat()
  state head: {KIND}? = first(["apple", "b"])
  state second: {KIND}? = ["apple", "b"].at(1)
  action add:
    ks = ks.append("apple")
    ks = ks.prepend("apple")
    ks = ks.concat(["apple"])
"#
    ))
    .unwrap();
}

#[test]
fn a_list_call_that_keeps_another_string_is_refused() {
    for value in [
        r#"ks.append("aple")"#,
        r#"ks.prepend("aple")"#,
        "ks.append(name)",
        r#"ks.concat("a,b".split(","))"#,
        r#"["apple"].map(x => "aple")"#,
        r#"[["apple"], ["aple"]].flat()"#,
    ] {
        let body = format!(
            "component App:\n  state name = \"apple\"\n  state ks: {KIND}[] = []\n  action add:\n    ks = {value}\n"
        );
        assert_eq!(check_app(&body).unwrap_err().id, "type-assign", "{value}");
    }
}

#[test]
fn enum_membership_and_list_bounds_are_both_required() {
    let init = |items: &str| {
        check_app(&format!(
            "component App:\n  state ks: {KIND}[1] = {items}\n"
        ))
    };
    init(r#"["apple"].append("b").slice(0, 1)"#).unwrap();
    for items in [r#"["apple"].append("b")"#, r#"["aple"].slice(0, 1)"#] {
        let error = init(items).unwrap_err();
        assert_eq!(error.id, "type-state-initializer", "{items}");
    }
    let nested = |xs: &str| {
        check_app(&format!(
            r#"component App:
  state ks: {KIND}[1]? = first([sortBy({xs}, x => x, "desc")])
"#
        ))
    };
    nested(r#"["b"]"#).unwrap();
    for xs in [r#"["apple", "b"]"#, r#"["aple"]"#] {
        assert_eq!(nested(xs).unwrap_err().id, "type-state-initializer", "{xs}");
    }
}

#[test]
fn a_function_named_first_can_return_a_different_string() {
    let body = format!(
        r#"fn first(xs: string[]) -> string? = some("aple")
component App:
  state k: {KIND}? = first(["apple"])
"#
    );
    assert_eq!(check_app(&body).unwrap_err().id, "type-state-initializer");
}
