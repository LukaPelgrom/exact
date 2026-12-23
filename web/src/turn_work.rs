//! Only development pages include turn diagnostics and work counters.
use crate::events::{replace_once, Template};

pub(crate) fn instrument(mut runtime: String) -> Result<String, String> {
    runtime.after("function turn(body){", "$work.turns++;")?;
    // The length guard reports its own error after rollback unless the app handles it.
    let report =
        "if(!error?.handleLength)console.error('exact: refused turn, changes undone.',error);";
    runtime.before("turn.error=error;", report)?;
    Ok(runtime)
}
#[test]
fn seeded_turn_instruments_require_one_hook_each() {
    let turn = "function turn(body){turn.error=error;}";
    for hook in ["function turn(body){", "turn.error=error;"] {
        assert!(instrument(turn.replace(hook, "")).is_err());
        assert!(instrument(turn.replace(hook, &hook.repeat(2))).is_err());
    }
    instrument(turn.into()).unwrap();
}

pub(crate) fn number(source: &str) -> Result<String, String> {
    replace_once(source, "$num=s=>{", "$num=s=>{$work.parses++;")
}
#[test]
fn seeded_number_counter_requires_one_hook() {
    assert!(number("missing").is_err());
    assert!(number("$num=s=>{$num=s=>{").is_err());
    assert!(number("const $num=s=>{return s};")
        .unwrap()
        .contains("$work.parses++"));
}

pub(crate) fn rows(source: &str) -> Result<String, String> {
    let counted = "rows.flatMap(v=>{$work.rowVisits++;";
    replace_once(source, "rows.flatMap(v=>{", counted)
}
#[test]
fn seeded_row_counter_requires_one_hook() {
    for source in ["absent", "rows.flatMap(v=>{rows.flatMap(v=>{"] {
        assert!(rows(source).is_err());
    }
    assert!(rows("rows.flatMap(v=>{")
        .unwrap()
        .contains("$work.rowVisits++"));
}
