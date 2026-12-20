use super::*;

#[test]
fn elapsed_ms_serializes_displays_and_strips_cleanly() {
    let record = BuildRecord {
        target: "ios/publication".into(),
        key: "a".repeat(64),
        previous_key: None,
        steps: vec![BuildStep {
            name: "hello.plan".into(),
            status: BuildStatus::Rebuilt,
            inputs: vec![],
            reason: Some("compiled".into()),
            elapsed_ms: Some(42),
        }],
        publication: None,
    };
    let json = serde_json::to_value(&record).unwrap();
    assert_eq!(json["steps"][0]["elapsed_ms"], 42);
    let rendered = record.to_string();
    assert!(rendered.contains("  step hello.plan rebuilt\n    compiled\n    elapsed 42 ms\n"));

    let stripped = record.without_timings();
    let stripped_json = serde_json::to_value(&stripped).unwrap();
    assert!(stripped_json["steps"][0].get("elapsed_ms").is_none());
    assert!(!stripped.to_string().contains("elapsed"));
}
