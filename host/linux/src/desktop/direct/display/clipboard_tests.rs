use super::*;

#[test]
fn seeded_clipboard_refuses_changed_fields_and_bad_text() {
    let intent = Intent {
        session: 1,
        sent: 2,
        selection: (5, 1),
    };
    assert!(intent.current(1, 2, 5, 1));
    assert!(!intent.current(3, 2, 5, 1));
    assert!(!intent.current(1, 3, 5, 1));
    assert!(!intent.current(1, 2, 0, 1));
    assert!(!intent.current(1, 2, 5, 2));
    assert_eq!(line("💡é\r\nmore".as_bytes(), 1), Some("💡é"));
    assert_eq!(line("é".as_bytes(), LIMIT / 2), Some("é"));
    assert_eq!(line("é".as_bytes(), LIMIT / 2 + 1), None);
    for bytes in [&b""[..], b"\xff", b"\r\n", b"a\0b"] {
        assert_eq!(line(bytes, 1), None);
    }
}
