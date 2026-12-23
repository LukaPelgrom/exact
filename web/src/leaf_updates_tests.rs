use super::*;
fn fixture(source: &str) -> exact_plan::Plan {
    contract::compile(source).unwrap()
}
#[test]
fn leaf_updates_require_direct_leaf_reads_and_refuse_every_missing_hook() {
    let compiled = fixture(include_str!(
        "../../apps/web-fixture/turn-shop/app.contract"
    ));
    let plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    assert_eq!(slots(&plan).len(), 1);
    assert!(enabled(&plan));
    plan.facts.binding_graph.set(false);
    assert!(!enabled(&plan));
    plan.facts.binding_graph.set(true);
    let source = include_str!("mutation.js");
    assert!(turn(&plan, source.into()).is_ok());
    for seed in [String::new(), "/*turn.validate*/prepared=view();".repeat(2)] {
        assert!(turn(
            &plan,
            source.replace("/*turn.validate*/prepared=view();", &seed)
        )
        .is_err());
    }
    for flat in [false, true] {
        plan.facts.flat_view.set(flat);
        let region = crate::bindings::region_store(flat);
        let anchors = HOOKS.iter().map(|(from, _)| *from).chain([region.as_str()]);
        let source = anchors.clone().collect::<Vec<_>>().join("\n");
        assert!(wire(&plan, source.clone()).is_ok());
        for from in anchors {
            for to in [String::new(), from.repeat(2)] {
                assert!(wire(&plan, source.replace(from, &to)).is_err(), "{from}");
            }
        }
    }
    let caches = crate::bindings::cache_declarations(&plan);
    assert!(runtime(&plan, caches.into()).is_ok());
    assert!(runtime(&plan, String::new()).is_err());
    assert!(runtime(&plan, caches.repeat(2)).is_err());
    for expression in ["quantity.trim()", "quantity + \"x\""] {
        let source = include_str!("../../apps/web-fixture/turn-shop/app.contract").replace(
            "text quantity testId=",
            &format!("text ({expression}) testId="),
        );
        let compiled = fixture(&source);
        let plan = Plan::new(&compiled);
        plan.facts.binding_graph.set(true);
        assert!(!enabled(&plan), "{expression}");
        assert_eq!(wire(&plan, "unselected".into()).unwrap(), "unselected");
    }
}

#[test]
fn leaf_work_counts_every_iteration_and_refuses_missing_hooks() {
    let source = include_str!("leaf-updates.js");
    assert!(instrument(source).is_ok());
    for from in WORK {
        for to in [String::new(), from.repeat(2)] {
            assert!(instrument(&source.replace(from, &to)).is_err(), "{from}");
        }
    }
}

#[test]
fn nonrepeated_scalar_readers_select_no_leaf_runtime() {
    let compiled = fixture(include_str!("../../apps/web-fixture/saves/app.contract"));
    let plan = Plan::new(&compiled);
    plan.facts.binding_graph.set(true);
    assert!(!enabled(&plan));
    assert_eq!(wire(&plan, "unselected".into()).unwrap(), "unselected");
}

#[test]
fn only_passive_resource_items_elide_scopes_in_release() {
    let source = include_str!("../../apps/web-fixture/saves/app.contract");
    for (from, to, scoped) in [
        ("text note.title", "text note.title", false),
        ("text note.title", "text title", true),
        (
            "text note.title",
            "button width=60 height=40 press=save aria-label=note.title",
            true,
        ),
        ("key=note.id", "key=currentId", true),
    ] {
        let compiled = fixture(&source.replacen(from, to, 1));
        let mut plan = Plan::new(&compiled);
        plan.facts.binding_graph.set(true);
        assert!(crate::bindings::scoped(&plan));
        plan.facts.release_single_session = true;
        assert_eq!(crate::bindings::scoped(&plan), scoped, "{to}");
    }
}

#[test]
fn only_the_row_of_a_component_depends_on_its_arguments() {
    // Two uses keep the component. The compiler inlines one.
    let rows = |label: &str| {
        let compiled = fixture(&format!(
            "component App:\n  state word = \"a\"\n  derive loud = `${{word}}!`\n  action next:\n    word = `${{word}}b`\n  view:\n    column:\n      button \"Next\" press=next\n      column:\n        Badge(label={label})\n        Badge(label=\"fixed\")\n      column:\n        for i in range(3) key=i:\n          text word\ncomponent Badge(label: string):\n  view:\n    text label\n"
        ));
        let plan = Plan::new(&compiled);
        plan.facts.binding_graph.set(true);
        assert!(enabled(&plan), "{label}");
        let rows = plan.nodes_at(Some(NodesId(0)), None).map(|(id, _)| {
            let scope = Default::default();
            let row = crate::bindings::row_plan(&plan, id, &scope, false).unwrap();
            let reads = row.deps.contains(&"s0".into());
            // A pane that can be covered has a cache of its own.
            let mut census = crate::census::Census::default();
            let pane = crate::bindings::hidden(
                &plan,
                id,
                &scope,
                ",inert:covered",
                false,
                "rows".into(),
                &mut census,
            );
            assert_eq!(pane.unwrap().contains("s0"), reads, "{label}");
            reads
        });
        rows.collect::<Vec<_>>()
    };
    // The button, the badges and the list.
    assert_eq!(rows("\"fixed\""), [false, false, false]);
    assert_eq!(rows("word"), [false, true, false]);
    assert_eq!(rows("loud"), [false, true, false]);
}
