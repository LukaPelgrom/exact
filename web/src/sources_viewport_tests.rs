use super::*;
#[test]
fn seeded_unread_filter_and_resource_remapping_are_required() {
    let source = r#"type Window = { width: number }
source load() -> string:
  url "https://viewport.example/value"
component App:
  resource viewport = exactViewport() as shape Window
  resource answer = load() as shape string
  resource feed = read(cursor)
    pages cursor: string
    next page => some(page)
    limit 3
    as shape string
  mutation save as shape string refreshes answer
  view:
    text answer
"#;
    for seed in ["", "keep", "index", "page"] {
        let mut plan = contract::compile(source).unwrap();
        if seed != "keep" {
            omit_unread_viewport(&mut plan);
        }
        if seed == "index" {
            plan.mutation_refreshes[0].resource.0 += 1;
        }
        if seed == "page" {
            plan.resource_pages[0].resource.0 += 1;
        }
        let accepted = plan.resources.len() == 2
            && plan.resource_pages[0].resource.0 == 1
            && plan.mutation_refreshes[0].resource.0 == 0
            && plan.redecode().is_ok();
        assert_eq!(
            accepted,
            seed.is_empty(),
            "unread resource or stale reference: {seed}"
        );
    }
}
#[test]
fn seeded_scalar_gate_rows_require_both_insertion_points() {
    let compiled =
        contract::compile(include_str!("../tests/fixtures/viewport/data.contract")).unwrap();
    let plan = Plan::new(&compiled);
    let source = crate::mutation::full_transaction();
    assert!(scalar_gate_rows(&plan, &source).is_ok());
    for hook in ["/*gates.transition*/", "/*gates.request*/"] {
        for broken in [String::new(), hook.repeat(2)] {
            assert!(scalar_gate_rows(&plan, &source.replace(hook, &broken)).is_err());
        }
    }
}
#[test]
fn seeded_viewport_runtime_hooks_refuse_missing_or_duplicate_anchors() {
    let compiled =
        contract::compile(include_str!("../tests/fixtures/viewport/data.contract")).unwrap();
    let plan = Plan::new(&compiled);
    let runtime = crate::mutation::full_transaction();
    assert!(platform_wire(&plan, runtime.clone()).is_ok());
    for anchor in [
        "if(hidden)return 'OwnerGone';if(entry.status!==",
        "resources:resources.map(r=>({...r}))",
    ] {
        for replacement in [String::new(), format!("{anchor}{anchor}")] {
            assert!(
                platform_wire(&plan, runtime.replace(anchor, &replacement)).is_err(),
                "{anchor}"
            );
        }
    }
}
#[test]
fn viewport_paint_guard_is_a_standalone_script() {
    let compiled =
        contract::compile(include_str!("../tests/fixtures/viewport/data.contract")).unwrap();
    let plan = Plan::new(&compiled);
    let guarded = paint_guard(true, plan.viewport_reads(), false).unwrap();
    assert!(guarded.starts_with("<script>"));
    assert!(guarded.ends_with("</script>"));
    let seed = paint_guard(false, plan.viewport_reads(), false).unwrap_err();
    assert!(seed.contains("publish a standalone document"));
}
#[test]
fn viewport_mixed_reads_retain_comparisons_and_exclude_unread_fields() {
    let compiled=contract::compile("type Window = {\n  width: number,\n  height: number,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  view:\n    column:\n      text (viewport.width >= 640 ? \"Wide\" : \"Narrow\")\n      text `${viewport.height}`\n").unwrap();
    let plan = Plan::new(&compiled);
    let row = platform_row(&plan, &plan.resources[0]).unwrap();
    assert!(
        row.contains("key:v=>JSON.stringify([v[0]>=640,v[1]])"),
        "{row}"
    );
}
