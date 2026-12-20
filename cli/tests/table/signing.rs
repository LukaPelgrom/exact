use super::*;

pub fn offline_signing() -> [String; 2] {
    let config = br#"{"domain":"example.app","channel":"stable","origin":"https://example.org","target":"ios-arm64","runtime_abi":1,"plan_format":7,"schema_version":1}"#;
    let manifest = br#"{"target":"ios-arm64","runtime_abi":1,"plan_format":7,"grants":[],"linked_capabilities":[],"schema":{"min_read":1,"max_read":1,"writes":1},"assets":{}}"#;
    let dir = Scratch::new(&[("config.json", config), ("next/manifest.json", manifest)]);
    let invoke = |line: &str| {
        let args = line
            .split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>();
        let out = exact_cli::run(&args, &dir.0);
        assert_eq!(out.verdict, Verdict::Pass, "{:?}", out.findings);
        let verb = out.verb.clone().unwrap();
        let op = exact_cli::operation(&verb).unwrap();
        for (schema, value) in [
            (exact_cli::schema::input(op), out.receipt.input.clone()),
            (
                exact_cli::schema::output(op),
                serde_json::to_value(&out).unwrap(),
            ),
        ] {
            let errors = validate(&schema, &value);
            assert!(errors.is_empty(), "{errors:?}");
        }
        verb
    };
    let keys = invoke("keys config.json --out private");
    let root = dir.0.join("private/root.pk8");
    std::fs::remove_file(root).unwrap();
    let digest = format!("{:x}", Sha256::digest(manifest));
    let command = format!("sign next/manifest.json --keys private/release --bootstrap private/delivery.json --sha256 {digest} --sequence 1 --commit release-1");
    let sign = invoke(&command);
    let update = dir.0.join("next/update.json");
    let bytes = std::fs::read(&update).unwrap();
    let signed: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(signed["manifest"], std::str::from_utf8(manifest).unwrap());
    std::fs::remove_file(update).unwrap();
    let replay = exact_cli::run(
        &command
            .split_whitespace()
            .map(String::from)
            .collect::<Vec<_>>(),
        &dir.0,
    );
    assert_eq!(replay.findings[0].id, "sign.refused");
    assert!(!dir.0.join("next/update.json").exists());
    [keys, sign]
}
