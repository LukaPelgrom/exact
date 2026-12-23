use super::*;

#[test]
fn seeded_accents_are_opaque_and_unknown_names_keep_the_default() {
    for name in ["blue", "orange", "slate"] {
        assert_eq!(accent(name).unwrap() & 255, 255);
    }
    assert_eq!(accent("plaid"), None);
}
