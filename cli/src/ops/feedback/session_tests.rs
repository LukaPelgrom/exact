use super::*;

#[test]
fn note_sequence_counts_only_readable_notes() {
    let project = tempfile::tempdir().unwrap();
    let dir = session_dir(project.path(), "probe");
    fs::create_dir_all(&dir).unwrap();
    let valid = r#"{"id":"n-007","ts":"","component":"cli","kind":"win","summary":"ok"}"#;
    fs::write(
        dir.join("notes.jsonl"),
        format!("{valid}\n{{\"id\":\"n-099\"}}\n"),
    )
    .unwrap();
    let note = append_note(
        project.path(),
        "probe",
        serde_json::from_str(valid).unwrap(),
    )
    .unwrap();
    assert_eq!(note.id, "n-008");
}
