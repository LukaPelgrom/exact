use crate::admit::*;

#[test]
fn macos_presents_refresh_with_and_without_other_native_hints() {
    let source = r#"component App
  state count = 0
  action tick
    count = count + 1
  view
    scroll refresh=tick opacity=0.9 height=200
      text `${count}`
"#;
    for view in [source.to_string(), source.replace(" opacity=0.9", "")] {
        let plan = contract::compile(&view).unwrap();
        let dir = tempfile::tempdir().unwrap();
        admit_plan(&plan, dir.path(), false).unwrap();
        let config = crate::MacosAppConfig::defaults_for("refresh");
        let selected = crate::build::select_for_plan(&plan, &config, true);
        assert!(selected.native_hints && selected.native_events && selected.scroll);
        let (_, links) = crate::build::emit_links(&selected);
        assert!(links.contains("class MacRefreshControl"));
        assert!(!links.contains("postAppNativeEvent(_ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ kind: UInt32, _ value: String, _ snapshot: Snapshot) -> Bool { false }"));
    }
    let plain = contract::compile("component App\n  view\n    scroll height=120\n").unwrap();
    let cfg = crate::MacosAppConfig::defaults_for("scroll");
    let (_, links) = crate::build::emit_links(&crate::build::select_for_plan(&plain, &cfg, true));
    assert!(!links.contains("class MacRefreshControl"));
}

/// A standalone AppKit product links the placement consumer and admits a list that opens at
/// its end; a shared host has no consumer and refuses it. Following needs no consumer
/// (LLP 1172.002.001).
#[test]
fn macos_admits_an_end_start_only_where_the_placement_consumer_is_linked() {
    let source = |option: &str| {
        format!(
            "component App\n  view\n    list virtualized=true listStyle=\"none\" height=200 {option}\n      for i in range(40) key=i\n        row height=40\n          text `Row ${{i}}`\n"
        )
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let refused = |refusals: &[MacosAdmissionRefusal]| {
        refusals
            .iter()
            .any(|r| r.key.as_deref() == Some("list.window-policy"))
    };
    let end = contract::compile(&source("scroll-start=\"end\"")).unwrap();
    let follow = contract::compile(&source("scrollFollowEnd=true")).unwrap();
    admit_plan(&end, dir.path(), false).expect("a standalone product links the consumer");
    let shared = admit_plan(&end, dir.path(), true).expect_err("a shared host has no consumer");
    assert!(refused(&shared), "{shared:?}");
    admit_plan(&follow, dir.path(), false).expect("following needs no consumer");
    if let Err(refusals) = admit_plan(&follow, dir.path(), true) {
        assert!(!refused(&refusals), "{refusals:?}");
    }
    // `exact check macos` and `exact build macos` decide on the same selection.
    for release in [false, true] {
        let config = crate::MacosAppConfig::defaults_for("End");
        let mut selected = crate::build::select_for_plan(&end, &config, release);
        assert!(crate::links_optional::list_placement_prefix(&selected).is_some());
        selected.origin = true;
        assert!(crate::links_optional::list_placement_prefix(&selected).is_none());
    }
    assert!(check_list_placement(&end, true).is_ok());
    let refusal = check_list_placement(&end, false).unwrap_err();
    assert!(refusal.message.contains("scroll-start=\"start\""));
    assert!(check_list_placement(&follow, false).is_ok());
}

#[test]
fn appkit_accent_paint_uses_the_same_catalogue_as_a_literal() {
    let cfg = crate::MacosAppConfig::defaults_for("hello");
    let catalogue = |colour: &str| {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    view background-color=\"{colour}\"\n"
        ))
        .unwrap();
        crate::build::select_for_plan(&plan, &cfg, true)
            .archive_plan
            .catalogue
    };
    assert_eq!(catalogue("AccentColor"), catalogue("#0088ff"));
}

#[test]
fn seeded_text_export_needs_a_document_grant_and_a_standalone_window() {
    let dir = tempfile::tempdir().unwrap();
    let plan = |args: &str| {
        contract::compile(&format!(
            "component App:\n  action save:\n    saveFile(\"export\", {args})\n  view:\n    button \"Export\" press=save\n"
        ))
        .unwrap()
    };
    let text = plan(r#"text="茶", suggestedName="Tea.tsv""#);
    let manifest = |grant: &str| {
        let value = serde_json::json!({
            "app": {"id":"org.example.export","name":"Export"}, "grants":[grant]
        });
        std::fs::write(dir.path().join("app.json"), value.to_string()).unwrap();
    };
    let missing = admit_plan(&text, dir.path(), false).unwrap_err();
    assert!(missing.iter().any(|r| r.message.contains("fs.write doc:/")));
    manifest("fs.write doc:/");
    admit_plan(&text, dir.path(), false).unwrap();
    for (plan, shared) in [
        (&plan(r#""app:/data/tea.tsv", "Tea.tsv""#), false),
        (&text, true),
    ] {
        let refusals = admit_plan(plan, dir.path(), shared).unwrap_err();
        assert!(
            refusals.iter().any(|r| r.message.contains("saveFile")),
            "{refusals:?}"
        );
    }
    for grant in ["fs.write app:/", "fs.read doc:/", "fs.write doc:/nested"] {
        manifest(grant);
        let refusals = admit_plan(&text, dir.path(), false).unwrap_err();
        assert!(
            refusals
                .iter()
                .any(|r| r.message.contains("fs.write doc:/")),
            "{refusals:?}"
        );
    }
}
