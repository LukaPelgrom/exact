//! The refusal and its semantic exemptions, through the compiler's diagnostic path.
use std::path::{Path, PathBuf};

// Both this module and behavior::read_after_write run in the same process.
fn scratch(name: &str) -> PathBuf {
    let suite = module_path!().replace("::", ".");
    std::env::temp_dir().join(format!(
        "read-after-write-{name}-{}-{suite}",
        std::process::id()
    ))
}

#[test]
fn every_read_after_write_shape_has_a_positive_and_negative_fixture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/read-after-write");
    let mut failures = Vec::new();
    let mut counts = [0; 2];
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        let refuse = name.contains(".refuse.");
        counts[usize::from(refuse)] += 1;
        let source = std::fs::read_to_string(&path).unwrap();
        let (result, warnings) = contract::compile_warned(&source);
        match (refuse, result) {
            (true, Err(e)) if e.id == "analyze-read-after-assign" => {
                assert!(!e.is_warning());
                if name == "field.refuse.contract" {
                    assert!(!e.message.contains("single `with`"), "{e}");
                }
                assert!(!e.related.is_empty(), "{name}: {e}");
                assert!(
                    e.message.contains("let next") && e.message.contains("let was"),
                    "{name}: {e}"
                );
            }
            (false, Ok(_)) => {}
            (_, result) => failures.push(format!("{name}: {result:?}; warnings={warnings:?}")),
        }
    }
    assert_eq!(counts, [19, 19]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_catalogue_fixture_matches_the_producer_without_guessing_intent() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../diag/fixtures/analyze-read-after-assign");
    let source = std::fs::read_to_string(root.join("input/app.contract")).unwrap();
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("record.json")).unwrap()).unwrap();
    let error = contract::compile(&source).unwrap_err();
    assert_eq!(error.id, record["id"]);
    assert_eq!(error.message, record["message"]);
    assert_eq!(error.span.line, record["range"]["line"]);
    assert_eq!(
        error.related[0].span.line,
        record["related"][0]["range"]["line"]
    );
    assert!(record["fixes"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["applicability"] == "none"));
}

#[test]
fn every_read_is_reported_beyond_the_ordinary_diagnostic_cap() {
    let mut source = String::from("component App\n  state count = 0\n  action go\n    count = 1\n");
    for i in 0..30 {
        source += &format!("    let value{i} = count\n");
    }
    source += "  view\n    text count\n";
    let dir = scratch("cap");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.contract");
    std::fs::write(&path, source).unwrap();
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(errors.len(), 30);
    assert!(errors
        .iter()
        .all(|e| e.id == "analyze-read-after-assign" && !e.is_warning()));
}

#[test]
fn both_intents_in_the_message_compile() {
    for body in [
        "let next = count + 1\n    count = next\n    label = `n=${next}`",
        "let was = count\n    count = count + 1\n    label = `n=${was}`",
    ] {
        let source = format!("component App\n  state count = 0\n  state label = \"\"\n  action go\n    {body}\n  view\n    text label\n");
        contract::compile(&source).unwrap();
    }
}

#[test]
fn the_message_names_transitive_derives_and_both_sides_of_calls() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/read-after-write");
    for (fixture, names) in [
        (
            "derive-chain.refuse.contract",
            &["derive `e`", "derive `d`"][..],
        ),
        (
            "callee-derive-condition.refuse.contract",
            &["action `show`", "derive `d`"][..],
        ),
        (
            "child-derive.refuse.contract",
            &["derive `Child.e`", "derive `Child.d`"][..],
        ),
        ("callee-write.refuse.contract", &["action `inc`"][..]),
    ] {
        let error =
            contract::compile(&std::fs::read_to_string(root.join(fixture)).unwrap()).unwrap_err();
        for name in names {
            assert!(error.message.contains(name), "{fixture}: {error}");
        }
    }
}

#[test]
fn a_read_in_another_file_names_its_write_and_call_in_the_root_file() {
    let dir = scratch("files");
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let helper = dir.join("helper.contract");
    let app = dir.join("app.contract");
    std::fs::write(&helper, "members App\n  action show\n    m = n\n").unwrap();
    std::fs::write(&app, "component App\n  state n = 0\n  state m = 0\n  members \"./helper.contract\"\n  action go\n    n = 1\n    show()\n  view\n    button \"go\" press=go\n").unwrap();
    let errors = contract::compile_path_all(&app, false)
        .err()
        .expect("refused");
    let error = &errors[0];
    assert_eq!(error.id, "analyze-read-after-assign");
    assert_eq!(error.file.as_deref(), Some(helper.as_path()));
    assert_eq!(error.related[0].file.as_deref(), Some(app.as_path()));
    assert_eq!(error.related[0].span.line, 6);
    assert!(error.message.contains("action `show`"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_named_prior_value_survives_a_write_and_an_action_call() {
    let source = r#"component App:
  state n = 0
  state m = 0
  derive doubled = n * 2
  action show(value: number):
    m = value
  action increment:
    let prior = doubled
    n = n + 1
    show(prior)
  view:
    button "go" press=increment
"#;
    contract::compile(source).unwrap();
    let reread = source.replace("show(prior)", "show(doubled)");
    assert_eq!(
        contract::compile(&reread).unwrap_err().id,
        "analyze-read-after-assign"
    );
    let unchecked = reread.replace("action increment:", "action increment snapshot:");
    assert!(contract::compile(&unchecked).is_err());
}

#[test]
fn self_updates_exempt_only_the_base_of_a_disjoint_write() {
    let source = r#"type Draft = { front: string, back: string }
component App:
  state draft = Draft(front=" Cat ", back=" 猫 ")
  derive label = draft.front
  action clean:
    draft = draft with { front: draft.front.trim() }
    draft = draft with { back: draft.back.trim() }
  view:
    button "Trim both" press=clean
"#;
    contract::compile(source).unwrap();
    for second in [
        r#"draft = draft with { front: "twice" }"#,
        "draft = draft with { back: draft.front }",
        "draft = draft with { back: label }",
        "let copy = draft",
        "let copy = draft with { back: draft.back.trim() }",
        "draft = draft with { back: draft.back }\n    let changed = draft.front",
    ] {
        let changed = source.replace("draft = draft with { back: draft.back.trim() }", second);
        let error = contract::compile(&changed).unwrap_err();
        assert_eq!(error.id, "analyze-read-after-assign", "{second}");
        assert_eq!(error.related[0].span.line, 6, "{second}");
    }
}
