//! Pages whose turns compare or hold lists, records and options.
use super::standalone_actions::{compare_in_browser, press};

#[test]
#[ignore = "Chrome presses a page whose state starts from a comparison of lists."]
fn standalone_action_runs_where_state_starts_from_a_comparison() {
    compare_in_browser(press(
        "comparison",
        crate::output::tests::COMPARED,
        &["same", "picked", "seen"],
    ));
}
