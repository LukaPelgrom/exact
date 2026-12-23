use super::*;

#[test]
fn an_unattached_filter_does_not_borrow_a_valid_siblings_range() {
    let source = r#"component App:
  view:
    column:
      text "First" filter="blur(65px)"
      text "Second" filter="blur(2px)"
"#;
    let app = tempfile::tempdir().unwrap();
    let path = app.path().join("app.contract");
    let (mut plan, map) = contract::compile_path_source_mapped(&path, source).unwrap();
    plan.nodes.to_mut()[1].bindings.len = 0;
    let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let errors = ios::check_ios_plan(&plan, app.path(), false, true).unwrap_err();
    let [error] = errors.as_slice() else {
        panic!("{errors:?}")
    };
    assert_eq!(error.key.as_deref(), Some("value.style.filter"));
    let ctx = admit::AdmissionContext {
        plan: &plan,
        map: &map,
        cwd: app.path(),
        host: "ios",
    };
    let ranges = admit::refusal_ranges(&ctx, error.key.as_deref(), &error.sites().collect());
    assert!(ranges.is_empty(), "{ranges:?}");
}

#[test]
fn a_shared_filter_keeps_the_repair_on_the_supported_label() {
    use exact_plan::NodesId;
    let mut plan = contract::compile(
        r#"component App:
  state query = "none"
  view:
    column:
      text "Lake" filter=(query.trim())
"#,
    )
    .unwrap();
    let label = NodesId(1);
    let bindings = plan.node(label).bindings;
    plan.nodes.to_mut()[0].bindings = bindings;
    let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let mut sites = admit::Sites::new();
    let mut missing = exact_core_link::ios_target()
        .admit_on(AdmissionHost::UIKit, &plan, |site, key| {
            sites.entry(key.into()).or_default().insert(site);
        })
        .unwrap()
        .missing;
    let key = "style-binding.computed";
    let AdmissionSite::Binding(id) = *sites[key].first().unwrap() else {
        panic!("{sites:?}");
    };
    let rejected = AdmissionSite::NodeBinding(NodesId(0), id);
    let supported = AdmissionSite::NodeBinding(label, id);
    assert_eq!(sites["value.style.filter"], [rejected].into());
    let mut refusals = Vec::new();
    admit::prefer_style_refusals(&plan, &mut missing, &mut sites, &mut refusals);
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].sites().collect::<Vec<_>>(), [rejected]);
    assert!(!missing.contains_key("value.style.filter"));
    assert_eq!(missing[key], 1);
    assert_eq!(sites[key], [supported].into());
    let refusal = ios::IosAdmissionRefusal {
        key: Some("host.ios.node.0.style.filter".into()),
        nodes: vec![NodesId(0)],
        binding: Some(id),
        ..Default::default()
    };
    sites.remove("value.style.filter");
    for group in [vec![AdmissionSite::Binding(id)], vec![rejected, supported]] {
        missing.insert(key.into(), group.len());
        sites.insert(key.into(), group.into_iter().collect());
        let mut refusals = vec![refusal.clone()];
        admit::prefer_style_refusals(&plan, &mut missing, &mut sites, &mut refusals);
        assert_eq!(refusals, [refusal.clone()]);
        assert_eq!(missing[key], 1);
        assert_eq!(sites[key], [supported].into());
    }
}

#[test]
fn read_bounded_stdin_enforces_limit() {
    assert_eq!(read_bounded_stdin(&b"ok"[..], 2).unwrap(), "ok");
    let err = read_bounded_stdin(&b"too"[..], 2).expect_err("must reject oversized stdin");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn locale_admission_points_to_the_translation_calls_and_catalog_files() {
    let source = r#"use Caption from "./ui/caption.contract"
component App:
  view:
    column:
      text t("note")
      text "t is a translation function"
      Caption()
      Caption()
"#;
    let child = "component Caption:\n  view:\n    text t(\"save\")\n";
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("ui")).unwrap();
    std::fs::create_dir(root.join("strings")).unwrap();
    std::fs::write(root.join("ui/caption.contract"), child).unwrap();
    std::fs::write(
        root.join("strings/en.json"),
        r#"{"note":"Note","save":"Save"}"#,
    )
    .unwrap();
    std::fs::write(
        root.join("strings/fr.json"),
        r#"{"note":"Note","save":"Enregistrer"}"#,
    )
    .unwrap();

    // Preview admits translations. Supply the refusals directly to test their locations.
    let check = |entry: &str, calls: &[(&str, usize, usize)]| {
        let path = root.join("app.contract");
        let mut session = contract::CompileSession::new();
        session.set_contract_overlay(&path, entry);
        let Ordinary(plan, map) = session.compile_path_ported(&path).unwrap() else {
            panic!("expected a plan without a collection");
        };
        let ctx = admit::AdmissionContext {
            plan: &plan,
            map: &map,
            cwd: root,
            host: "test",
        };
        let missing = ["stdlib.t", "table.texts", "header.locale", "table.locales"]
            .map(|key| (key.to_string(), 1))
            .into();
        let mut findings = Vec::new();
        admit::push_admission_missing(
            &ctx,
            &missing,
            &admit::Sites::new(),
            |_, _, _| None,
            &mut findings,
        );
        let sites = |key: &str| {
            let finding = findings
                .iter()
                .find(|d| d.actual.as_deref() == Some(key))
                .unwrap();
            finding
                .range
                .iter()
                .chain(finding.related.iter().map(|r| &r.range))
                .map(|r| (r.file.as_str(), r.line, r.column))
                .collect::<Vec<_>>()
        };
        for key in ["stdlib.t", "table.texts"] {
            assert_eq!(sites(key), calls, "{key}");
        }
        for key in ["header.locale", "table.locales"] {
            assert_eq!(
                sites(key),
                [("strings/en.json", 1, 1), ("strings/fr.json", 1, 1)],
                "{key}"
            );
        }
    };
    check(
        source,
        &[("app.contract", 5, 12), ("ui/caption.contract", 3, 10)],
    );
    check("component App:\n  view:\n    text \"Hello\"\n", &[]);
}
