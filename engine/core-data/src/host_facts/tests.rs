use super::*;
use exact_plan::builder::PlanBuilder;

#[test]
fn surface_validation_and_projection_agree_on_nested_and_ignored_fields() {
    let mut b = PlanBuilder::new(0, 0);
    let mode = b.string_enum(&["on".into(), "off".into()]);
    let row = b.record("Row", &[("mode", mode)]);
    let rows = b.list_with_maximum(row, core::num::NonZeroU32::new(1));
    let ty = b.record("Hud", &[("rows", rows)]);
    let name = b.constant(&Value::str("world"));
    b.resource("hud", "exactSurface", &[name], ty, None);
    let plan = b.plan();
    let valid = r#"{"\u0072ows":[{}],"ignored":[{"a":1,"b":"\uD83D\uDE80"}]}"#;
    assert!(validate_surface_record(plan, "world", valid));
    let row = Value::record(vec![Value::str("on")]);
    assert_eq!(
        project_surface(plan, ty, Some(valid)),
        Some(Value::record(vec![Value::list(vec![row])]))
    );
    for text in [
        r#"{"rows":[{},{}]}"#,
        r#"{"rows":[{"mode":"other"}]}"#,
        r#"{"rows":[],"\u0072ows":[]}"#,
        r#"{"ignored":{"b":1,"a":2,"\u0062":3}}"#,
        r#"{"ignored":"\u+041"}"#,
    ] {
        assert!(!validate_surface_record(plan, "world", text), "{text}");
        assert!(project_surface(plan, ty, Some(text)).is_none(), "{text}");
    }
}

#[test]
fn activities_require_the_declared_fields_and_take_linkage_from_the_host() {
    let mut b = PlanBuilder::new(0, 0);
    let flag = b.primitive(TypeKind::Bool);
    let ty = b.record(
        "Facts",
        &[("linked", flag), ("frequentPushesEnabled", flag)],
    );
    let mut facts = HostFacts {
        activities_linked: true,
        ..HostFacts::default()
    };
    let expected = Some(Value::record(vec![Value::Bool(true), Value::Bool(false)]));
    assert_eq!(project_activities(b.plan(), ty, &facts), expected);
    facts.activities_json = Some(r#"{"frequentPushesEnabled":false,"linked":false}"#.into());
    assert_eq!(project_activities(b.plan(), ty, &facts), expected);
    facts.activities_json = Some("{}".into());
    assert_eq!(project_activities(b.plan(), ty, &facts), None);
}

#[test]
fn visibility_selection_checks_the_source_and_every_page_row() {
    let mut b = PlanBuilder::new(0, 0);
    let flag = b.primitive(TypeKind::Bool);
    let focus = b.record("Focus", &[("hasFocus", flag)]);
    let history = b.record("History", &[("persisted", flag)]);
    b.resource("other", "otherSource", &[], focus, None);
    b.resource("history", "exactPage", &[], history, None);
    assert!(!reads_window_visibility(b.plan()));
    b.resource("focus", "exactPage", &[], focus, None);
    assert!(reads_window_visibility(b.plan()));
}
