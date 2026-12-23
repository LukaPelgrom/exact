use super::*;

fn snapshot_root() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("rust/src")).unwrap();
    fs::write(root.join("rust/Cargo.toml"), "").unwrap();
    fs::write(root.join("rust/src/lib.rs"), "").unwrap();
    dir
}

#[test]
fn seeded_snapshot_ignores_unrelated_plan_properties() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/data");
    let source = include_str!("../../apps/web-fixture/data/app.contract");
    let changed = source.replace("main:", "main id=\"letters\":");
    assert_ne!(source, changed);
    let plan = contract::compile(&changed).unwrap();
    apply(&root, "web-fixture-rust-data", &plan).unwrap();
}

#[test]
fn seeded_snapshot_binds_query_parameters_and_nested_result_fields() {
    let dir = snapshot_root();
    let source = r#"type Key = { first: string, last: string }
type Row = { title: string, note: string, status: enum<"draft", "published"> }
type Page = { rows: Row[2] }
component App:
  resource page = lookup(Key(first="a", last="a")) as shape Page
  view:
    text page.rows.length.toString()
"#;
    let identity = |source: &str| {
        let plan = contract::compile(source).unwrap();
        inputs(dir.path(), "pages", &Entry::new(&plan).unwrap()).unwrap()
    };
    let original = identity(source);
    for (before, after) in [
        ("first: string, last: string", "last: string, first: string"),
        ("title: string, note: string", "note: string, title: string"),
        ("note: string", "note: number"),
        ("published", "archived"),
        ("Row[2]", "Row[3]"),
    ] {
        assert_ne!(
            original,
            identity(&source.replace(before, after)),
            "{after}"
        );
    }
}

#[test]
fn seeded_snapshot_binds_rust_files_and_value_encoding() {
    let dir = snapshot_root();
    let root = dir.path();
    let plan = contract::compile(include_str!("../../apps/web-fixture/data/app.contract")).unwrap();
    let entry = Entry::new(&plan).unwrap();
    let original = inputs(root, "letters", &entry).unwrap();
    for file in ["rust/Cargo.toml", "rust/src/lib.rs"] {
        fs::write(root.join(file), "changed").unwrap();
        assert_ne!(original, inputs(root, "letters", &entry).unwrap(), "{file}");
        fs::write(root.join(file), "").unwrap();
    }
    let next = inputs_with_encoding(root, "letters", &entry, Value::ENCODING_VERSION + 1).unwrap();
    assert_ne!(original, next);
}

#[test]
fn seeded_snapshot_requires_exact_coverage_and_preserves_live_resources() {
    let dir = snapshot_root();
    let root = dir.path();
    let path = root.join("rust/answers.json");
    let source = r#"type Viewport = { width: number }
component App:
  resource viewport = exactViewport() as shape Viewport
  resource word = label("a") as shape string
  view:
    column:
      text word
      text viewport.width.toString()
"#;
    let plan = contract::compile(source).unwrap();
    let entry = Entry::new(&plan).unwrap();
    let data = prepare(
        &entry,
        inputs(root, "letters", &entry).unwrap(),
        b"module",
        |_| Ok(Value::str("A").to_bytes()),
    )
    .unwrap();
    fs::write(&path, &data).unwrap();
    let replay = || apply(root, "letters", &plan);
    let result = replay().unwrap();
    assert_eq!(result.resources.len(), 1);
    assert_eq!(result.sources.len(), 1);
    assert_eq!(result.str(result.sources[0].name), "exactViewport");
    let resized =
        contract::compile(&source.replace("width: number", "width: number, height: number"))
            .unwrap();
    apply(root, "letters", &resized).unwrap();
    assert!(apply(root, "other", &plan).is_err());
    let changed = contract::compile(&source.replace("\"a\"", "\"b\"")).unwrap();
    assert_eq!(
        apply(root, "letters", &changed).unwrap_err().detail,
        "Missing Rust answer for these arguments"
    );
    let (hash, mut answers): (String, Answers) = serde_json::from_slice(&data).unwrap();
    let (key, answer) = answers.calls.pop().unwrap();
    for calls in [
        vec![],
        vec![(key.clone(), answer.clone()); 2],
        vec![(key.clone(), answer.clone()), ("zz".into(), answer.clone())],
        vec![(key.clone(), STANDARD.encode(Value::Bool(false).to_bytes()))],
        vec![(key.clone(), STANDARD.encode([255]))],
    ] {
        answers.calls = calls;
        fs::write(
            &path,
            serde_json::to_vec(&(answers.checksum(), &answers)).unwrap(),
        )
        .unwrap();
        assert!(replay().is_err());
    }
    answers.calls = vec![(key, STANDARD.encode(Value::str("B").to_bytes()))];
    fs::write(&path, serde_json::to_vec(&(hash, answers)).unwrap()).unwrap();
    assert!(replay().is_err());
    for text in [
        source.replace("  view:", "  action reload:\n    refresh word\n  view:"),
        source.replace("label(\"a\")", "label(viewport.width.toString())"),
    ] {
        let dynamic = contract::compile(&text).unwrap();
        assert!(Entry::new(&dynamic).is_err())
    }
}
