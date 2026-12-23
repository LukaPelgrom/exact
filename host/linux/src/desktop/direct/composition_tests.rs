use super::*;

#[test]
fn seeded_delayed_commit_cannot_cross_editors_at_wrap() {
    assert!(!in_session(7, 9, 5));
    assert!(in_session(7, 9, 7));
    assert!(!in_session(u32::MAX, 1, u32::MAX - 1));
    assert!(in_session(u32::MAX, 1, 0));
    assert!(!in_session(u32::MAX, 1, 2));
}

#[test]
fn seeded_composition_preserves_character_boundaries_and_selection() {
    let mut e = editor("a界xéz");
    e.select(4, 5);
    assert!(!e.replace((1, 2), Some("東"), None));
    assert!(!e.replace((3, 1), Some("東"), None));
    assert_eq!((&*e.value, e.cursor, e.anchor), ("a界xéz", 5, 4));
    assert!(e.replace((3, 2), Some("東"), None));
    assert_eq!((&*e.value, e.cursor, e.anchor), ("a東z", 4, 4));
    e.select(1, 4);
    assert!(e.replace((1, 1), None, None));
    assert_eq!((&*e.value, e.cursor, e.anchor), ("東", 3, 0));
    assert!(!e.replace((0, 0), None, None));
    assert_eq!((&*e.value, e.cursor, e.anchor), ("東", 3, 0));
}

#[test]
fn seeded_surrounding_window_contains_the_selection_in_utf8() {
    let value = "字".repeat(3000);
    for (a, b) in [(0, 0), (30, 3), (4500, 4545), (8997, 9000), (9000, 9000)] {
        let (text, cursor, anchor) = surrounding(&value, a, b);
        assert!((3900..=4000).contains(&text.len()));
        assert_eq!(cursor - anchor, a as i32 - b as i32);
        assert!(text.is_char_boundary(cursor as usize));
        assert!(text.is_char_boundary(anchor as usize));
    }
    assert_eq!(surrounding(&value, 0, 9000), ("", 0, 0));
    assert_eq!(surrounding("a\0b", 1, 1), ("", 0, 0));
}

#[test]
fn seeded_input_stays_in_the_published_window_and_first_line() {
    let mut e = editor(&"a".repeat(8000));
    e.select(4000, 4000);
    assert!(!e.replace((2001, 0), Some("x"), None));
    assert_eq!(e.value.len(), 8000);
    e.select(0, e.value.len());
    assert!(e.replace((0, 0), Some("é\r\nx"), None));
    assert_eq!((&*e.value, e.cursor, e.anchor), ("é", 2, 2));
}

fn editor(value: &str) -> Editor {
    Editor {
        target: Target {
            visit: 1,
            node: 2,
            generation: 3,
        },
        session: 1,
        sent: 0,
        value: value.into(),
        anchor: value.len(),
        cursor: value.len(),
        scroll: Default::default(),
        history: Default::default(),
        compose: Default::default(),
        mark: None,
        reset: false,
        caret: Default::default(),
    }
}

#[test]
fn seeded_history_restores_the_edit_and_breaks_the_redo_branch() {
    let mut e = editor("Ideas");
    for c in ["a", "é", "界"] {
        let caret = (e.anchor, e.cursor);
        assert!(e.replace((0, 0), Some(c), Some(caret)));
    }
    assert!(e.replay(false));
    assert_eq!(e.value, "Ideas");
    assert!(!e.replay(false));
    assert!(e.replay(true));
    assert_eq!(e.value, "Ideasaé界");
    e.select(e.value.len(), 1);
    assert!(e.replace((0, 0), Some("x"), None));
    assert!(e.replay(false));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("Ideasaé界", 11, 1));
    assert!(e.replay(true));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("Ix", 2, 2));
    assert!(e.replay(false));
    assert!(e.replace((0, 0), Some("new"), None));
    assert!(!e.replay(true));
    assert_eq!(e.value, "Inew");
}

#[test]
fn seeded_history_uses_original_caret_and_validated_input_method_batch() {
    let mut e = editor("a界xéz");
    e.select(4, 4);
    assert!(e.replace((0, 0), Some(""), Some((1, 4))));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("axéz", 1, 1));
    assert!(e.replay(false));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("a界xéz", 4, 4));
    e.select(5, 4);
    assert!(!e.replace((1, 2), Some("bad"), None));
    assert!(e.replay(true));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("axéz", 1, 1));
    assert!(e.replay(false));
    e.select(5, 4);
    assert!(e.replace((3, 2), None, None));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("axz", 2, 1));
    assert!(e.replay(false));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("a界xéz", 5, 4));
    assert!(e.replace((3, 2), Some("東\nline"), None));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("a東z", 4, 4));
    assert!(e.replay(false));
    assert_eq!((&*e.value, e.anchor, e.cursor), ("a界xéz", 5, 4));
}

#[test]
fn seeded_history_bounds_retention_and_separates_paste() {
    let mut e = editor("");
    for _ in 0..65 {
        assert!(e.replace((0, 0), Some("p"), None));
    }
    for _ in 0..64 {
        assert!(e.replay(false));
    }
    assert_eq!(e.value, "p");
    assert!(!e.replay(false));
    assert!(e.replace((0, 0), Some("q"), Some((1, 1))));
    assert!(e.replace((0, 0), Some("p"), None));
    assert!(e.replace((0, 0), Some("x"), Some((3, 3))));
    assert!(e.replay(false));
    assert_eq!(e.value, "pqp");
    assert!(e.replay(false));
    assert_eq!(e.value, "pq");
    assert!(e.replace((0, 0), Some(&"a".repeat(8 * 1024 * 1024)), None));
    assert!(e.replay(false));
    assert_eq!(e.value, "pq");
    assert!(!e.replay(false));
}
