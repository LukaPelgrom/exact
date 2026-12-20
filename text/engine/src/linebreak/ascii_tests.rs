use super::*;

#[test]
fn ascii_line_break_table_matches_unicode_table() {
    for b in 0u8..128 {
        let ch = b as char;
        assert_eq!(
            ASCII_LINE_BREAK[b as usize],
            line_break_class(ch),
            "byte {b:#x}"
        );
        assert!(
            !matches!(east_asian_width(ch), Width::W | Width::F | Width::H),
            "eaw byte {b:#x}"
        );
        assert!(!is_pi_or_pf(ch), "pi/pf byte {b:#x}");
    }
}
