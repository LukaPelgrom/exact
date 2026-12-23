//! Typing and app writes meet in one field (LLP 1271.002 D3).
use exact_windows_editor::draft::{Draft, Ledger, Published, Sent};
use exact_windows_editor::Field;

const FIELD: Field = Field {
    session: 1,
    generation: 1,
    node: 4,
};

/// An editor whose answers arrive when the test says so.
struct Editor(Draft);

impl Editor {
    fn open(ledger: &Ledger) -> Self {
        Self(Draft::new(FIELD, &ledger.publish()))
    }

    fn append(&mut self, inserted: &str) -> Sent {
        let end = self.0.text().encode_utf16().count();
        self.0.edit(end..end, inserted)
    }

    fn receive(&mut self, published: &Published) -> Option<Sent> {
        self.0.receive(published, 100)?.sent
    }
}

#[test]
fn seeded_a_late_answer_never_rewinds_typing() {
    let mut ledger = Ledger::new(Some(""));
    let mut editor = Editor::open(&ledger);
    let mut answers = Vec::new();
    for ch in ["a", "b", "c"] {
        let sent = editor.append(ch);
        assert!(ledger.take(&sent));
        assert!(!ledger.take(&sent), "one edit counts once");
        ledger.observe(Some(&sent.text));
        answers.push(ledger.publish());
    }
    for answer in &answers {
        assert!(editor.receive(answer).is_none());
    }
    assert_eq!((editor.0.text().as_str(), ledger.text()), ("abc", "abc"));
}

#[test]
fn seeded_typing_after_a_submit_survives_the_clear() {
    let mut ledger = Ledger::new(Some(""));
    let mut editor = Editor::open(&ledger);
    let hello = editor.append("hello");
    // The person types on before the app's clear reaches the editor.
    let next = editor.append("w");
    assert!(ledger.take(&hello));
    ledger.observe(Some("hello"));
    ledger.observe(Some(""));
    assert!(!ledger.take(&next));
    assert_eq!(ledger.text(), "");
    let again = editor.receive(&ledger.publish()).unwrap();
    assert_eq!(editor.0.text(), "w");
    assert!(ledger.take(&again));
    ledger.observe(Some("w"));
    assert!(editor.receive(&ledger.publish()).is_none());
    assert_eq!((editor.0.text().as_str(), ledger.text()), ("w", "w"));
}

#[test]
fn seeded_a_loaded_value_keeps_an_edit_the_app_had_not_seen() {
    let mut ledger = Ledger::new(Some("old"));
    let mut editor = Editor::open(&ledger);
    let sent = editor.append("!");
    ledger.observe(Some("狐🦊 loaded"));
    assert!(!ledger.take(&sent));
    let again = editor.receive(&ledger.publish()).unwrap();
    assert_eq!(editor.0.text(), "狐🦊 loaded!");
    // A second write can arrive before the repeated edit does.
    ledger.observe(Some("newer"));
    assert!(!ledger.take(&again));
    let again = editor.receive(&ledger.publish()).unwrap();
    assert!(ledger.take(&again));
    assert_eq!(
        (editor.0.text().as_str(), ledger.text()),
        ("newer!", "newer!")
    );
}

#[test]
fn seeded_a_repeated_deletion_stays_on_whole_characters() {
    let mut ledger = Ledger::new(Some("abc"));
    let mut editor = Editor::open(&ledger);
    editor.0.edit(1..2, "");
    ledger.observe(Some("🦊🦊"));
    let again = editor.receive(&ledger.publish()).unwrap();
    assert_eq!(editor.0.text(), "🦊");
    assert!(ledger.take(&again));
    // Nothing is left to delete from an empty text.
    editor.0.edit(0..2, "");
    ledger.observe(Some(""));
    assert!(editor.receive(&ledger.publish()).is_some());
    assert_eq!(editor.0.text(), "");
}

#[test]
fn seeded_an_app_that_ignores_its_input_does_not_undo_it() {
    let mut ledger = Ledger::new(Some("fixed"));
    let mut editor = Editor::open(&ledger);
    let sent = editor.append("?");
    assert!(ledger.take(&sent));
    ledger.observe(Some("fixed"));
    assert!(editor.receive(&ledger.publish()).is_none());
    assert_eq!(
        (editor.0.text().as_str(), ledger.text()),
        ("fixed?", "fixed?")
    );
}

#[test]
fn seeded_a_rewritten_input_reaches_the_editor() {
    let mut ledger = Ledger::new(Some(""));
    let mut editor = Editor::open(&ledger);
    let first = editor.append("a");
    let second = editor.append("b");
    assert!(ledger.take(&first));
    ledger.observe(Some("A"));
    assert!(!ledger.take(&second));
    let again = editor.receive(&ledger.publish()).unwrap();
    assert_eq!(again.text, "Ab");
    assert!(ledger.take(&again));
    ledger.observe(Some("AB"));
    assert!(editor.receive(&ledger.publish()).is_none());
    assert_eq!(editor.0.text(), "AB");
}
