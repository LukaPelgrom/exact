//! CSS `font-feature-settings` (CSS Fonts 4 §6.12).

use alloc::string::String;
use core::fmt::Write as _;

/// `normal`, or up to [`Self::MAX`] OpenType features by four-letter tag,
/// each set to a value: 1 turns a feature on, 0 off, and a larger one picks
/// an alternate. A tag named twice keeps its last value, in the place of its
/// first. It applies after `font-variant-numeric` and
/// `font-variant-ligatures`, and wins for the same feature (CSS Fonts 4 §7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FontFeatures {
    len: u8,
    features: [(u32, u32); FontFeatures::MAX],
}

impl FontFeatures {
    /// Default empty (`normal`) feature list.
    pub const DEFAULT: Self = Self {
        len: 0,
        features: [(0, 0); Self::MAX],
    };

    /// The most features one value names. A run carries these by value
    /// (`TextStyle`, the hosts' runs), so the list is bounded; sixteen is
    /// more than an app picks from a face's character variants, stylistic
    /// sets and figure styles together.
    pub const MAX: usize = 16;

    /// The largest value kept, the most any host's shaper takes (HarfRust's
    /// is 16 bits); a larger one is this, which picks no alternate a face
    /// can have.
    pub const MAX_VALUE: u32 = u16::MAX as u32;

    /// The features as (tag, value), the tag big-endian (`'tnum'` is
    /// `0x746e756d`).
    pub fn features(&self) -> &[(u32, u32)] {
        &self.features[..self.len as usize]
    }

    /// Whether it is `normal`: no feature named.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The row's parse; `None` where [`Self::check`] refuses.
    pub fn parse(css: &str) -> Option<Self> {
        Self::check(css).ok()
    }

    /// `normal`, or a comma-separated list of a quoted four-character tag
    /// (U+0020–U+007E, read as a CSS string: escapes decoded) and an
    /// optional value: a non-negative integer, `on` (1) or `off` (0); a tag
    /// alone is 1. Anything else is refused, as CSS refuses it, and so are
    /// more than [`Self::MAX`] distinct tags. A value past [`Self::MAX_VALUE`]
    /// is that.
    pub fn check(css: &str) -> Result<Self, &'static str> {
        let mut out = Self::default();
        let mut t = Tokens { s: css, i: 0 };
        t.space();
        let word = t.word();
        if word.eq_ascii_ci(b"normal") {
            t.space();
            return if t.is_eof() { Ok(out) } else { Err(SHAPE) };
        }
        t.i = 0;
        loop {
            t.space();
            let tag = t.tag()?;
            t.space();
            let value = t.value()?;
            t.space();
            if let Some(f) = out.features[..out.len as usize]
                .iter_mut()
                .find(|(t, _)| *t == tag)
            {
                f.1 = value;
            } else {
                if out.len as usize == Self::MAX {
                    return Err("at most 16 distinct features in one font-feature-settings");
                }
                out.features[out.len as usize] = (tag, value);
                out.len += 1;
            }
            match t.next_char() {
                None => return Ok(out),
                Some(',') => {}
                Some(_) => return Err(SHAPE),
            }
        }
    }

    /// As CSS serializes it (a value of 1 left unsaid, a tag a CSS string),
    /// what [`Self::parse`] reads back.
    pub fn css(&self) -> String {
        if self.is_empty() {
            return String::from("normal");
        }
        let mut out = String::with_capacity(self.len as usize * 10);
        for (idx, &(tag, value)) in self.features().iter().enumerate() {
            if idx > 0 {
                out.push_str(", ");
            }
            write_css_tag(tag, &mut out);
            if value != 1 {
                let _ = write!(out, " {value}");
            }
        }
        out
    }

    /// The value set for `tag`, if any.
    pub fn get(&self, tag: &[u8; 4]) -> Option<u32> {
        let tag = u32::from_be_bytes(*tag);
        self.features()
            .iter()
            .find(|(t, _)| *t == tag)
            .map(|(_, v)| *v)
    }
}

pub(crate) fn split_tag(css: &str) -> Option<(u32, &str)> {
    let mut tokens = Tokens { s: css, i: 0 };
    Some((tokens.tag().ok()?, &tokens.s[tokens.i..]))
}

pub(crate) fn write_css_tag(tag: u32, out: &mut String) {
    out.push('"');
    for b in tag.to_be_bytes() {
        if matches!(b, b'"' | b'\\') {
            out.push('\\');
        }
        out.push(b as char);
    }
    out.push('"');
}

const SHAPE: &str = "each feature is a quoted tag, as `\"cv05\"`, then an optional value; features are separated by commas";

#[inline]
fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

#[inline]
fn hex_val(b: u8) -> Option<u32> {
    match b {
        b'0'..=b'9' => Some((b - b'0') as u32),
        b'a'..=b'f' => Some((b - b'a' + 10) as u32),
        b'A'..=b'F' => Some((b - b'A' + 10) as u32),
        _ => None,
    }
}

struct WordBuf {
    buf: [u8; 8],
    len: usize,
    total_chars: usize,
    escaped: bool,
    all_ascii_digits: bool,
    has_digits: bool,
    sat_num: u32,
}

impl WordBuf {
    fn eq_ascii_ci(&self, target: &[u8]) -> bool {
        self.total_chars == target.len()
            && self.len == target.len()
            && self.buf[..self.len].eq_ignore_ascii_case(target)
    }
}

/// The value's characters, read as CSS Syntax 3 §4 tokenizes them without allocating.
struct Tokens<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Tokens<'a> {
    #[inline]
    fn is_eof(&self) -> bool {
        self.i >= self.s.len()
    }

    #[inline]
    fn peek_byte(&self, ahead: usize) -> Option<u8> {
        self.s.as_bytes().get(self.i + ahead).copied()
    }

    #[inline]
    fn next_char(&mut self) -> Option<char> {
        let b = *self.s.as_bytes().get(self.i)?;
        if b < 0x80 {
            self.i += 1;
            return Some(b as char);
        }
        let c = self.s[self.i..].chars().next()?;
        self.i += c.len_utf8();
        Some(c)
    }

    /// Whitespace and comments.
    fn space(&mut self) {
        let bytes = self.s.as_bytes();
        loop {
            while self.i < bytes.len() && is_ws(bytes[self.i]) {
                self.i += 1;
            }
            if bytes.get(self.i) == Some(&b'/') && bytes.get(self.i + 1) == Some(&b'*') {
                self.i += 2;
                while self.i < bytes.len() {
                    if bytes[self.i] == b'*' && bytes.get(self.i + 1) == Some(&b'/') {
                        self.i += 2;
                        break;
                    }
                    self.i += 1;
                }
            } else {
                return;
            }
        }
    }

    /// A string token's value (§4.3.5): an escape is its character, an
    /// escaped newline nothing, and the end of the input closes it.
    fn tag(&mut self) -> Result<u32, &'static str> {
        const TAG: &str =
            "a feature's tag is exactly four printable ASCII characters, as `\"tnum\"`";
        let quote = match self.peek_byte(0) {
            Some(q @ (b'"' | b'\'')) => {
                self.i += 1;
                q as char
            }
            _ => return Err(SHAPE),
        };
        let mut bytes = [0u8; 4];
        let mut len = 0usize;
        while let Some(c) = self.next_char() {
            let c = match c {
                c if c == quote => break,
                '\n' | '\r' | '\u{c}' => return Err("a feature's tag is a string on one line"),
                '\\' => match self.peek_byte(0) {
                    None => break,
                    Some(b'\r') => {
                        self.i += 1;
                        if self.peek_byte(0) == Some(b'\n') {
                            self.i += 1;
                        }
                        continue;
                    }
                    Some(b'\n' | 0x0c) => {
                        self.i += 1;
                        continue;
                    }
                    Some(_) => self.escape(),
                },
                c => c,
            };
            if !(' '..='~').contains(&c) || len == bytes.len() {
                return Err(TAG);
            }
            bytes[len] = c as u8;
            len += 1;
        }
        (len == bytes.len())
            .then(|| u32::from_be_bytes(bytes))
            .ok_or(TAG)
    }

    /// An escape after its backslash (§4.3.7): up to six hex digits and one
    /// whitespace, or the character itself.
    fn escape(&mut self) -> char {
        let mut val = 0u32;
        let mut count = 0usize;
        while count < 6 {
            let Some(digit) = self.peek_byte(0).and_then(hex_val) else {
                break;
            };
            self.i += 1;
            val = (val << 4) | digit;
            count += 1;
        }
        if count == 0 {
            return self.next_char().unwrap_or(char::REPLACEMENT_CHARACTER);
        }
        if self.peek_byte(0) == Some(b'\r') && self.peek_byte(1) == Some(b'\n') {
            self.i += 2;
        } else if self.peek_byte(0).is_some_and(is_ws) {
            self.i += 1;
        }
        if val != 0 {
            char::from_u32(val).unwrap_or(char::REPLACEMENT_CHARACTER)
        } else {
            char::REPLACEMENT_CHARACTER
        }
    }

    /// The characters of an identifier or number token, an identifier's
    /// escapes decoded (§4.3.11), and whether there were any.
    fn word(&mut self) -> WordBuf {
        let mut out = WordBuf {
            buf: [0; 8],
            len: 0,
            total_chars: 0,
            escaped: false,
            all_ascii_digits: true,
            has_digits: false,
            sat_num: 0,
        };
        let mut push_char = |c: char| {
            let idx = out.total_chars;
            out.total_chars += 1;
            if c.is_ascii() {
                let b = c as u8;
                if out.len < out.buf.len() {
                    out.buf[out.len] = b;
                    out.len += 1;
                }
                if idx == 0 && b == b'+' {
                    return;
                }
                if b.is_ascii_digit() {
                    out.has_digits = true;
                    out.sat_num = out
                        .sat_num
                        .saturating_mul(10)
                        .saturating_add((b - b'0') as u32);
                } else {
                    out.all_ascii_digits = false;
                }
            } else {
                out.all_ascii_digits = false;
            }
        };
        loop {
            match self.peek_byte(0) {
                Some(b'\\')
                    if self
                        .peek_byte(1)
                        .is_some_and(|b| !matches!(b, b'\n' | b'\r' | 0x0c)) =>
                {
                    self.i += 1;
                    let c = self.escape();
                    push_char(c);
                    out.escaped = true;
                }
                Some(b) if b < 0x80 => {
                    if b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.' | b'_' | b'%') {
                        self.i += 1;
                        push_char(b as char);
                    } else {
                        return out;
                    }
                }
                Some(_) => {
                    if let Some(c) = self.next_char() {
                        push_char(c);
                    } else {
                        return out;
                    }
                }
                None => return out,
            }
        }
    }

    /// The optional value: `on`, `off`, or an integer token of zero or more,
    /// clamped to [`FontFeatures::MAX_VALUE`]; none is 1.
    fn value(&mut self) -> Result<u32, &'static str> {
        const WHY: &str = "a feature's value is a non-negative integer, `on` or `off`";
        let word = self.word();
        if word.total_chars == 0 {
            return Ok(1);
        }
        if word.eq_ascii_ci(b"on") {
            return Ok(1);
        }
        if word.eq_ascii_ci(b"off") {
            return Ok(0);
        }
        if word.escaped || !word.all_ascii_digits || !word.has_digits {
            return Err(WHY);
        }
        Ok(word.sat_num.min(FontFeatures::MAX_VALUE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, vec::Vec};

    #[test]
    fn parses_css_and_writes_it_back() {
        let f = FontFeatures::parse(r#""cv05" 1, 'cv11',"tnum" on, "liga" off, "salt" 3"#).unwrap();
        assert_eq!(f.get(b"cv05"), Some(1));
        assert_eq!(f.get(b"cv11"), Some(1));
        assert_eq!(f.get(b"tnum"), Some(1));
        assert_eq!(f.get(b"liga"), Some(0));
        assert_eq!(f.get(b"salt"), Some(3));
        assert_eq!(f.css(), r#""cv05", "cv11", "tnum", "liga" 0, "salt" 3"#);
        assert_eq!(FontFeatures::parse(&f.css()), Some(f));
        assert!(FontFeatures::parse("normal").unwrap().is_empty());
        assert!(FontFeatures::parse(" /* reset */ normal /* all */ ")
            .unwrap()
            .is_empty());
        assert!(FontFeatures::parse(r"nor\6d al").unwrap().is_empty());
        let escaped = FontFeatures::parse(r#""liga" o\66 f, "calt" \4fN"#).unwrap();
        assert_eq!(escaped.get(b"liga"), Some(0));
        assert_eq!(escaped.get(b"calt"), Some(1));
        assert_eq!(FontFeatures::parse("NORMAL").unwrap().css(), "normal");
        assert_eq!(
            FontFeatures::parse("'salt' 70000").unwrap().get(b"salt"),
            Some(FontFeatures::MAX_VALUE)
        );
    }

    /// A tag is a CSS string: escapes are decoded before the four characters
    /// are counted, a comma or quote inside it is part of it, and it is
    /// written back escaped, so the browser reads the same four.
    #[test]
    fn a_tag_is_read_and_written_as_a_css_string() {
        for (css, tag, written) in [
            (r#""\63 v05""#, b"cv05", r#""cv05""#),
            (r#"'\63v05'"#, b"cv05", r#""cv05""#),
            (r#""c\v05""#, b"cv05", r#""cv05""#),
            ("'a,bc' 2", b"a,bc", r#""a,bc" 2"#),
            (r#"'a"bc' +2"#, b"a\"bc", r#""a\"bc" 2"#),
            (r#"'a\\bc'"#, b"a\\bc", r#""a\\bc""#),
            (r#""cv05"/* tail */"#, b"cv05", r#""cv05""#),
            // The end of the input closes a string, as CSS Syntax 3 §4.3.5 has it.
            (r#""cv05"#, b"cv05", r#""cv05""#),
        ] {
            let f = FontFeatures::parse(css).unwrap_or_else(|| panic!("{css}"));
            assert_eq!(f.features()[0].0, u32::from_be_bytes(*tag), "{css}");
            assert_eq!(f.css(), written, "{css}");
            assert_eq!(FontFeatures::parse(&f.css()), Some(f), "{css}");
        }
    }

    #[test]
    fn a_repeated_tag_keeps_its_last_value_in_its_first_place() {
        let f = FontFeatures::parse(r#""tnum", "zero", "tnum" 0"#).unwrap();
        assert_eq!(
            f.features(),
            &[
                (u32::from_be_bytes(*b"tnum"), 0),
                (u32::from_be_bytes(*b"zero"), 1),
            ]
        );
    }

    #[test]
    fn refuses_what_css_refuses_and_more_than_sixteen_features() {
        for bad in [
            r#"tnum 1"#,
            r#""tnu" 1"#,
            r#""tnums" 1"#,
            r#""tnum" -1"#,
            r#""tnum" 1.5"#,
            r#""tnum" yes"#,
            r#""tnum" \31"#,
            r#""tnum","#,
            r#""tnum" 1 2"#,
            "normal, \"tnum\"",
            "",
            "\"tn\num\"",
            "\"\x1fnum\"",
            "\"\x7fnum\"",
            "\"t\u{00e9}m\"",
        ] {
            assert!(FontFeatures::check(bad).is_err(), "{bad}");
        }
        let list = |n| {
            (0..n)
                .map(|i| format!("\"ss{i:02}\""))
                .collect::<Vec<_>>()
                .join(", ")
        };
        assert_eq!(FontFeatures::parse(&list(16)).unwrap().features().len(), 16);
        assert_eq!(
            FontFeatures::check(&list(17)),
            Err("at most 16 distinct features in one font-feature-settings")
        );
        // Repeating a tag already in the sixteen updates it in place.
        assert!(FontFeatures::parse(&format!("{}, \"ss00\" 0", list(16))).is_some());
    }
}
