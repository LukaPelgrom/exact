use super::*;
use std::fs;

#[test]
fn build_prepares_the_rust_sources_selected_in_each_publication_mode() {
    let directory = tempfile::tempdir().unwrap();
    let app = directory.path().canonicalize().unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Mode selection","app":{"id":"org.exact.test.mode","name":"Mode selection"},"rust":{"module":{"package":"mode-data"}}}"#,
    )
    .unwrap();
    let entry = app.join("app.contract");
    let no_data = "component App\n  view\n    main\n      text \"No data\"\n";
    fs::write(&entry, no_data).unwrap();
    let source = |name| {
        format!(
            "component App\n  resource answer = {name}(\"b\") as shape number\n  view\n    main\n      text \"${{answer}}\"\n",
        )
    };

    for release in [None, Some("releaseAnswer")] {
        let mut selections = Vec::new();
        build_app(
            [app.to_str().unwrap().to_owned()].into_iter(),
            |path, development| {
                assert_eq!(path, entry);
                let selected = if development {
                    Some("developmentAnswer")
                } else {
                    release
                };
                let text = selected.map_or_else(|| no_data.to_owned(), source);
                let mut session = contract::CompileSession::new();
                session.set_contract_overlay(path, text);
                session
                    .compile_path_mapped_with_omissions(path, development)
                    .map(|(plan, _)| plan)
                    .map_err(|errors| protocol(contract::format_compile_errors(&errors)))
            },
            |path, package, names| {
                assert_eq!(path, app);
                assert_eq!(package, "mode-data");
                selections.push(names.clone());
                Ok(())
            },
        )
        .unwrap();
        let expected: Vec<_> = release
            .into_iter()
            .chain(["developmentAnswer"])
            .map(|name| BTreeSet::from([name.to_owned()]))
            .collect();
        assert_eq!(selections, expected);
    }
}

#[test]
fn snapshot_queries_do_not_require_a_linux_view_provider() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Guide","app":{"id":"org.exact.guide","name":"Guide"},"packages":["local/guide"],"host":{"ios":{},"web":{}}}"#,
    ).unwrap();
    let module = app.join("modules/guide");
    fs::create_dir_all(module.join("ios")).unwrap();
    fs::write(module.join("ios/Guide.swift"), "").unwrap();
    fs::create_dir(module.join("web")).unwrap();
    fs::write(module.join("web/index.js"), "").unwrap();
    fs::write(
        module.join("module.contract"),
        "module:\n  view guide-list:\n    prop page: string\n",
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"use guide-list from "local/guide"
component App:
  resource page = lookup() as shape string
  view:
    guide-list(page=page)
"#,
    )
    .unwrap();
    let plan = snapshot_plan(app).unwrap();
    let entry = RustBakeEntry::new(&plan).unwrap();
    assert!(entry.names().eq(["lookup"]));
}
