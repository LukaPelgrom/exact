use super::{build, fs, json, root, walk_with_capture, Options, Result, Simulator};

#[test]
#[ignore = "runs the TypeScript guide counter in two sessions on an iOS simulator"]
fn typescript_guide() -> Result<()> {
    let guide = fs::read_to_string(root().join("docs/site/pages/typescript.md")).unwrap();
    let section = guide
        .split("\n## ")
        .find(|part| part.starts_with("Keep a client for one iOS session\n"))
        .expect("missing session client example");
    let app = tempfile::tempdir().unwrap();
    for (lang, file) in [
        ("json", "app.json"),
        ("text", "modules/counter/module.contract"),
        ("swift", "modules/counter/ios/Counter.swift"),
        ("ts", "app.ts"),
        ("contract", "app.contract"),
    ] {
        let (_, code) = section
            .split_once(&format!("```{lang} {file}\n"))
            .expect(file);
        let (code, _) = code.split_once("\n```").expect(file);
        let path = app.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, code).unwrap();
    }
    let product = build::build_app_core_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "session-client",
        &app.path().join("app.contract"),
    )?;
    let mut device = Simulator::named(&format!("session-client-{}", std::process::id()))?;
    let steps = [
        json!({"wait-for-label": "Count 0"}),
        json!({"press": "Add", "wait-for-label": "Count 1"}),
        json!({"press": "Add", "wait-for-label": "Count 2"}),
    ];
    let result = walk_with_capture(
        &mut device,
        &product,
        "/",
        &steps,
        "",
        &["--two"],
        |_, _, _, _, _| Ok(None),
    );
    device.delete()?;
    let tree = result?;
    for (index, expected) in ["Count 2", "Count 0"].iter().enumerate() {
        let session = &tree["sessions"][index];
        assert_eq!(session["refusal"], "");
        assert!(
            session["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["text"] == *expected),
            "{session}"
        );
    }
    Ok(())
}
