//! Single-source Contract grammar tables (`P11`, `P15`, `LLP 1223.000` D1).
//!
//! Consumed by `lex_raw`, `lexer`, `parser`, `cst`, and `contract_lower::editor_grammar`
//! so keywords, physical units, operators, and pseudo-names never drift.

/// The identity suffix on a `for` or a component call.
pub(crate) const VIEW_KEY: &str = "key";

/// Authoritative Contract Slate v1 structural, declaration, and expression keywords (`LLP 1248`).
///
/// Excludes non-keywords (`null`) and retired keywords (`out`, `shape`, `and`, `or`, `not`).
pub const KEYWORDS: &[&str] = &[
    "action",
    "after",
    "always",
    "api",
    "app",
    "as",
    "assert",
    "atom",
    "by",
    "case",
    "chrome",
    "collection",
    "component",
    "data",
    "decoration",
    "derive",
    "do",
    "elif",
    "else",
    "empty",
    "enum",
    "event",
    "expect",
    "false",
    "fn",
    "font",
    "for",
    "fragment",
    "from",
    "if",
    "in",
    "inject",
    "is",
    VIEW_KEY,
    "keyframes",
    "let",
    "limit",
    "match",
    "more",
    "mutation",
    "never",
    "next",
    "none",
    "order",
    "pages",
    "parts",
    "preview",
    "props",
    "provide",
    "query",
    "redirect",
    "resource",
    "retry",
    "routes",
    "slot",
    "some",
    "source",
    "state",
    "style",
    "task",
    "test",
    "theme",
    "true",
    "type",
    "use",
    "uses",
    "view",
    "when",
    "where",
    "with",
];

/// Top-level declaration starter keywords (column-0 recovery table).
pub const TOP_LEVEL_KEYWORDS: &[&str] = &[
    "after",
    "always",
    "api",
    "app",
    "assert",
    "atom",
    "collection",
    "component",
    "data",
    "decoration",
    "enum",
    "fn",
    "font",
    "keyframes",
    "never",
    "preview",
    "routes",
    "source",
    "style",
    "test",
    "theme",
    "type",
    "use",
];

macro_rules! known_units {
    ($($unit:literal),* $(,)?) => {
        /// Physical unit suffixes lexed atomically when directly touching a number (`14px`, `300ms`).
        ///
        /// `%` stays a separate punctuation token so `50 % 3` vs. `50%` remains contextually exact.
        pub const KNOWN_UNITS: &[&str] = &[$($unit),*];

        /// Canonical `&'static str` slice for a known unit suffix, if admitted.
        #[inline]
        pub fn known_unit_static(word: &str) -> Option<&'static str> {
            match word {
                $($unit => Some($unit),)*
                _ => None,
            }
        }
    };
}

known_units!["px", "ms", "s", "deg", "rem", "em", "vh", "vw", "dvh", "dvw", "fr", "ch",];

/// Inclusive pixel bounds admitted in a style or element `@media` block.
pub(crate) const WIDTH_FEATURES: &[(&str, crate::BinOp)] = &[
    ("min-width", crate::BinOp::Ge),
    ("max-width", crate::BinOp::Le),
];

/// Compound and single-character punctuation/operators, ordered longest-first.
pub const OPERATORS: &[&str] = &[
    "===", "!==", "/-", "??", "?.", "::", "==", "!=", "<=", ">=", "&&", "||", "=>", "->", "..",
    "(", ")", "{", "}", "[", "]", ",", ":", ";", "?", ".", "=", "+", "-", "*", "/", "%", "<", ">",
    "!", "&", "|", "@",
];

/// Index the grammar by first byte. The lowest set bit names the longest
/// remaining candidate, since the table puts longer spellings first.
#[inline]
pub(crate) fn match_operator(rest: &str) -> Option<&'static str> {
    const BY_FIRST: [u64; 128] = {
        let mut masks = [0; 128];
        let mut i = 0;
        while i < OPERATORS.len() {
            masks[OPERATORS[i].as_bytes()[0] as usize] |= 1u64 << i;
            i += 1;
        }
        masks
    };
    let mut candidates = *BY_FIRST.get(*rest.as_bytes().first()? as usize)?;
    while candidates != 0 {
        let op = OPERATORS[candidates.trailing_zeros() as usize];
        if rest.starts_with(op) {
            return Some(op);
        }
        candidates &= candidates - 1;
    }
    None
}

/// Infix operators that continue an expression across a newline at the end of a line (`LLP 1254.000` D2).
/// Explicitly excludes `:`, `?`, `<`, `>`, and `%` so block headers, option types, generics, and units stay unambiguous.
pub const CONTINUATION_OPERATORS: &[&str] =
    &["||", "&&", "??", "+", "-", "*", "/", "==", "!=", "<=", ">="];

/// Interactive pseudo-state names admitted in `style` and element blocks.
pub const STATE_PSEUDOS: &[&str] = &[
    "hover",
    "active",
    "focus",
    "focus-visible",
    "disabled",
    "checked",
];

/// Pseudo-element part names admitted in `style` and element blocks.
pub const PART_PSEUDOS: &[&str] = &[
    "placeholder",
    "selection",
    "backdrop",
    "color-swatch",
    "slider-track",
    "slider-fill",
    "slider-thumb",
];

/// Whether `word` is an admitted physical unit suffix (excluding `%`).
#[inline]
pub fn is_known_unit(word: &str) -> bool {
    known_unit_static(word).is_some()
}

/// Whether `word` begins a top-level declaration at column 0.
pub fn is_top_level_keyword(word: &str) -> bool {
    TOP_LEVEL_KEYWORDS.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_operator_matches_longest_first_table() {
        for &op in OPERATORS {
            assert_eq!(match_operator(op), Some(op));
            let with_tail = format!("{op}x");
            assert_eq!(match_operator(&with_tail), Some(op));
        }
        assert_eq!(match_operator("===x"), Some("==="));
        assert_eq!(match_operator("==x"), Some("=="));
        assert_eq!(match_operator("!==x"), Some("!=="));
        assert_eq!(match_operator("!=x"), Some("!="));
        assert_eq!(match_operator("abc"), None);
        assert_eq!(match_operator(""), None);
        for &unit in KNOWN_UNITS {
            assert_eq!(known_unit_static(unit), Some(unit));
            assert!(is_known_unit(unit));
        }
        assert_eq!(known_unit_static("pt"), None);
    }
}
