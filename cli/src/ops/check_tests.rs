use super::*;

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
            |_| None,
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
