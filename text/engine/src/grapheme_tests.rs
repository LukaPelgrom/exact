use super::*;

#[test]
fn ascii_controls_across_chunks() {
    let text = "x".repeat(255) + "\r\n\r\t\n\r\n";
    let expected: Vec<_> = (0..=text.len()).filter(|&i| i != 256 && i != 261).collect();
    assert_eq!(boundaries(&text), expected);
}

#[test]
fn printable_ascii_matches_unicode_grapheme_tables() {
    for b in 0x20u8..=0x7E {
        let ch = b as char;
        assert_eq!(grapheme_break_class(ch), G::Other, "byte {b:#x}");
        assert_eq!(indic_conjunct_break(ch), I::None, "byte {b:#x}");
        assert!(!is_extended_pictographic(ch), "byte {b:#x}");
    }
}

#[test]
fn compact_bounds_match_explicit_across_ascii_crlf_and_unicode() {
    let chunk_crlf = format!("{}\r\n{}", "a".repeat(255), "b".repeat(260));
    let long_ascii = "hello world 0123456789\n\t".repeat(20);
    let cases = [
        ("", true, true),
        ("plain ascii\nline two\t", true, true),
        (long_ascii.as_str(), true, true),
        ("\r\n", true, false),
        ("a\rb", true, false),
        (chunk_crlf.as_str(), true, false),
        ("café 👨‍👩‍👧‍👦 한국어", false, false),
    ];
    for (text, is_ascii, expect_every_byte) in cases {
        let compact = crate::work::finish(boundary_steps_compact(
            text,
            text.chars().count(),
            Some(is_ascii),
            &mut Default::default(),
        ));
        assert_eq!(
            matches!(compact, GraphemeBounds::EveryByte(_)),
            expect_every_byte,
            "variant for {text:?}"
        );
        let mut state = GraphemeState::default();
        let mut expected: Vec<usize> = text
            .char_indices()
            .filter_map(|(i, c)| state.advance(c).then_some(i))
            .collect();
        expected.push(text.len());
        assert_eq!(compact.len(), expected.len());
        for byte in 0..=text.len() {
            assert_eq!(
                compact.contains(byte),
                expected.binary_search(&byte).is_ok(),
                "contains({byte}) for {text:?}"
            );
        }
        assert_eq!(boundaries(text), expected);
    }
}
