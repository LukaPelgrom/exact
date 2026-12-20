//! JSON text to values, as serde_json 1.0 reads it: its grammar, its errors
//! and the line and column it reports them at, and its recursion limit of
//! 128 — except that a number with a fraction or an exponent (or past 64
//! bits) is correctly rounded (`exact_num`), so a value JavaScript wrote
//! arrives as exactly JavaScript's value. serde_json's parser can land one
//! unit in the last place away for 16–17 digit numbers.

use crate::json::{Json, Number, Object};
use exact_plan::{value::scan_plain_json_bytes, Value};
use std::fmt;
use std::sync::Arc;

/// Why text is not JSON, and where: serde_json's message and position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    code: Code,
    line: usize,
    column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    EofWhileParsingList,
    EofWhileParsingObject,
    EofWhileParsingString,
    EofWhileParsingValue,
    ExpectedColon,
    ExpectedListCommaOrEnd,
    ExpectedObjectCommaOrEnd,
    ExpectedSomeIdent,
    ExpectedSomeValue,
    InvalidEscape,
    InvalidNumber,
    NumberOutOfRange,
    InvalidUnicodeCodePoint,
    ControlCharacterWhileParsingString,
    KeyMustBeAString,
    LoneLeadingSurrogateInHexEscape,
    TrailingComma,
    TrailingCharacters,
    UnexpectedEndOfHexEscape,
    RecursionLimitExceeded,
}

impl Code {
    fn text(self) -> &'static str {
        match self {
            Code::EofWhileParsingList => "EOF while parsing a list",
            Code::EofWhileParsingObject => "EOF while parsing an object",
            Code::EofWhileParsingString => "EOF while parsing a string",
            Code::EofWhileParsingValue => "EOF while parsing a value",
            Code::ExpectedColon => "expected `:`",
            Code::ExpectedListCommaOrEnd => "expected `,` or `]`",
            Code::ExpectedObjectCommaOrEnd => "expected `,` or `}`",
            Code::ExpectedSomeIdent => "expected ident",
            Code::ExpectedSomeValue => "expected value",
            Code::InvalidEscape => "invalid escape",
            Code::InvalidNumber => "invalid number",
            Code::NumberOutOfRange => "number out of range",
            Code::InvalidUnicodeCodePoint => "invalid unicode code point",
            Code::ControlCharacterWhileParsingString => {
                "control character (\\u0000-\\u001F) found while parsing a string"
            }
            Code::KeyMustBeAString => "key must be a string",
            Code::LoneLeadingSurrogateInHexEscape => "lone leading surrogate in hex escape",
            Code::TrailingComma => "trailing comma",
            Code::TrailingCharacters => "trailing characters",
            Code::UnexpectedEndOfHexEscape => "unexpected end of hex escape",
            Code::RecursionLimitExceeded => "recursion limit exceeded",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at line {} column {}",
            self.code.text(),
            self.line,
            self.column
        )
    }
}

impl std::error::Error for Error {}

/// `bytes` as one JSON value, with nothing but whitespace after it.
pub fn parse(bytes: &[u8]) -> Result<Json, Error> {
    let mut parser = Parser::new(bytes);
    let value = parser.value(Tree)?;
    parser.end()?;
    Ok(value)
}

/// What a caller makes of each kind of value, as the parser reaches it.
pub(crate) trait Visit: Sized {
    type Out;
    const READ_FLOAT: fn(&str) -> Option<f64> = |text| exact_num::parse_f64(text).ok();
    fn null(self) -> Self::Out;
    fn bool(self, value: bool) -> Self::Out;
    fn number(self, value: Number) -> Self::Out;
    fn string(self, value: &str) -> Self::Out;
    /// Pull every element through `items` (until it answers `None`).
    fn array(self, items: &mut Items<'_, '_>) -> Result<Self::Out, Error>;
    /// Pull every member through `members` (until its key is `None`).
    fn object(self, members: &mut Members<'_, '_>) -> Result<Self::Out, Error>;
}

/// The value tree.
pub(crate) struct Tree;

impl Visit for Tree {
    type Out = Json;
    fn null(self) -> Json {
        Json::Null
    }
    fn bool(self, value: bool) -> Json {
        Json::Bool(value)
    }
    fn number(self, value: Number) -> Json {
        Json::Number(value)
    }
    fn string(self, value: &str) -> Json {
        Json::String(value.to_owned())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Json, Error> {
        let base = items.parser.json_scratch.len();
        while let Some(item) = items.next(Tree)? {
            items.parser.json_scratch.push(item);
        }
        Ok(Json::Array(take_tail(&mut items.parser.json_scratch, base)))
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Json, Error> {
        let base = members.member_scratch_len();
        while let Some(key) = members.key_shared()? {
            let value = members.value(Tree)?;
            members.push_member(key, value);
        }
        Ok(Json::Object(members.finish_object(base)))
    }
}

// Small siblings share scratch space. Give a large outer container its
// buffer directly so finishing it never needs a second full-size allocation.
fn take_tail<T>(scratch: &mut Vec<T>, base: usize) -> Vec<T> {
    if base == scratch.len() {
        Vec::new()
    } else if base == 0 && scratch.len() >= 64 {
        let mut out = std::mem::take(scratch);
        out.shrink_to_fit();
        out
    } else {
        scratch.drain(base..).collect()
    }
}

#[derive(Default)]
struct KeyInterner {
    slots: Vec<(u64, Option<Arc<String>>)>,
}

impl KeyInterner {
    const MASK: usize = 127;

    #[inline]
    fn probe(&self, bytes: &[u8], h: u64) -> Result<Arc<String>, usize> {
        let base = (h as usize) & Self::MASK;
        let mut empty = None;
        for step in 0..4 {
            let idx = (base + step) & Self::MASK;
            let (slot_hash, slot_key) = &self.slots[idx];
            match slot_key {
                Some(existing) if *slot_hash == h && existing.as_bytes() == bytes => {
                    return Ok(Arc::clone(existing));
                }
                Some(_) => {}
                None => {
                    empty = Some(idx);
                    break;
                }
            }
        }
        Err(empty.unwrap_or(base))
    }

    #[inline]
    fn insert_at(&mut self, idx: usize, h: u64, key: &str) -> Arc<String> {
        let arc = Arc::new(key.to_owned());
        self.slots[idx] = (h, Some(Arc::clone(&arc)));
        arc
    }

    /// Look up raw unescaped key bytes before UTF-8 validation: any cached `Arc<String>`
    /// is valid UTF-8, so a byte match proves validity without rescanning.
    #[inline]
    fn lookup_raw(&mut self, bytes: &[u8]) -> Result<Arc<String>, (u64, usize)> {
        if self.slots.is_empty() {
            self.slots.resize_with(Self::MASK + 1, || (0, None));
            let h = hash_key(bytes);
            return Err((h, (h as usize) & Self::MASK));
        }
        let h = hash_key(bytes);
        self.probe(bytes, h).map_err(|idx| (h, idx))
    }
}

#[inline]
fn hash_key(bytes: &[u8]) -> u64 {
    let mut h = (bytes.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut i = 0;
    while i + 8 <= bytes.len() {
        let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
        h = (h ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
        i += 8;
    }
    if i + 4 <= bytes.len() {
        let w = u64::from(u32::from_ne_bytes(bytes[i..i + 4].try_into().unwrap()));
        h = (h ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
        i += 4;
    }
    if i < bytes.len() {
        let mut tail = 0u64;
        for (shift, &b) in bytes[i..].iter().enumerate() {
            tail |= u64::from(b) << (shift * 8);
        }
        h = (h ^ tail).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h ^ (h >> 32) ^ (h >> 16)
}

pub(crate) struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    /// serde_json's `remaining_depth`.
    depth: u8,
    scratch: Vec<u8>,
    json_scratch: Vec<Json>,
    member_scratch: Vec<(Arc<String>, Json)>,
    value_scratch: Vec<Value>,
    keys: KeyInterner,
}

/// An array's elements, pulled one at a time.
pub(crate) struct Items<'p, 'a> {
    parser: &'p mut Parser<'a>,
    first: bool,
}

/// An object's members, pulled a key and then its value at a time.
pub(crate) struct Members<'p, 'a> {
    parser: &'p mut Parser<'a>,
    first: bool,
}

impl<'a> Parser<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Parser {
            bytes,
            at: 0,
            depth: 128,
            scratch: Vec::new(),
            json_scratch: Vec::new(),
            member_scratch: Vec::new(),
            value_scratch: Vec::new(),
            keys: KeyInterner::default(),
        }
    }

    /// serde_json's line (from 1) and column (bytes since the line began).
    fn error_at(&self, at: usize, code: Code) -> Error {
        let line_start = self.bytes[..at]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |p| p + 1);
        let line = 1 + self.bytes[..line_start]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        Error {
            code,
            line,
            column: at - line_start,
        }
    }

    /// An error caused by a byte already consumed.
    fn error(&self, code: Code) -> Error {
        self.error_at(self.at, code)
    }

    /// An error caused by the byte not yet consumed.
    fn peek_error(&self, code: Code) -> Error {
        self.error_at((self.at + 1).min(self.bytes.len()), code)
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    #[inline]
    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    /// The next byte after whitespace, not consumed.
    #[inline]
    fn whitespace(&mut self) -> Option<u8> {
        let bytes = self.bytes;
        let mut at = self.at;
        if at < bytes.len() {
            let b = bytes[at];
            if b > b' ' {
                return Some(b);
            }
        }
        while at < bytes.len() {
            let b = bytes[at];
            if b > b' ' || !matches!(b, b' ' | b'\n' | b'\t' | b'\r') {
                self.at = at;
                return Some(b);
            }
            at += 1;
        }
        self.at = at;
        None
    }

    /// Only whitespace remains.
    pub(crate) fn end(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Ok(()),
        }
    }

    pub(crate) fn value<V: Visit>(&mut self, visit: V) -> Result<V::Out, Error> {
        let Some(peek) = self.whitespace() else {
            return Err(self.peek_error(Code::EofWhileParsingValue));
        };
        match peek {
            b'n' => {
                self.at += 1;
                self.ident(b"ull")?;
                Ok(visit.null())
            }
            b't' => {
                self.at += 1;
                self.ident(b"rue")?;
                Ok(visit.bool(true))
            }
            b'f' => {
                self.at += 1;
                self.ident(b"alse")?;
                Ok(visit.bool(false))
            }
            b'-' => {
                let start = self.at;
                self.at += 1;
                Ok(visit.number(self.number(start, false, V::READ_FLOAT)?))
            }
            b'0'..=b'9' => {
                let start = self.at;
                Ok(visit.number(self.number(start, true, V::READ_FLOAT)?))
            }
            b'"' => {
                self.at += 1;
                let (text, _) = self.string()?;
                Ok(visit.string(text))
            }
            b'[' => {
                self.enter()?;
                self.at += 1;
                let out = visit.array(&mut Items {
                    parser: self,
                    first: true,
                });
                self.depth += 1;
                let out = out?;
                self.end_array()?;
                Ok(out)
            }
            b'{' => {
                self.enter()?;
                self.at += 1;
                let out = visit.object(&mut Members {
                    parser: self,
                    first: true,
                });
                self.depth += 1;
                let out = out?;
                self.end_object()?;
                Ok(out)
            }
            _ => Err(self.peek_error(Code::ExpectedSomeValue)),
        }
    }

    #[inline]
    fn enter(&mut self) -> Result<(), Error> {
        self.depth -= 1;
        if self.depth == 0 {
            return Err(self.peek_error(Code::RecursionLimitExceeded));
        }
        Ok(())
    }

    /// Validate and discard one JSON value without populating string or container scratch buffers.
    fn skip_value(&mut self, read_float: fn(&str) -> Option<f64>) -> Result<(), Error> {
        let Some(peek) = self.whitespace() else {
            return Err(self.peek_error(Code::EofWhileParsingValue));
        };
        match peek {
            b'n' => {
                self.at += 1;
                self.ident(b"ull")
            }
            b't' => {
                self.at += 1;
                self.ident(b"rue")
            }
            b'f' => {
                self.at += 1;
                self.ident(b"alse")
            }
            b'-' => {
                let start = self.at;
                self.at += 1;
                self.number(start, false, read_float).map(drop)
            }
            b'0'..=b'9' => {
                let start = self.at;
                self.number(start, true, read_float).map(drop)
            }
            b'"' => {
                self.at += 1;
                self.skip_string()
            }
            b'[' => {
                self.enter()?;
                self.at += 1;
                let res = Items {
                    parser: self,
                    first: true,
                }
                .skip_remaining(read_float);
                self.depth += 1;
                res?;
                self.end_array()
            }
            b'{' => {
                self.enter()?;
                self.at += 1;
                let res = Members {
                    parser: self,
                    first: true,
                }
                .skip_remaining(read_float);
                self.depth += 1;
                res?;
                self.end_object()
            }
            _ => Err(self.peek_error(Code::ExpectedSomeValue)),
        }
    }

    fn skip_string(&mut self) -> Result<(), Error> {
        loop {
            let start = self.at;
            self.at = scan_plain_json_bytes(self.bytes, start);
            if let Err(err) = std::str::from_utf8(&self.bytes[start..self.at]) {
                return Err(
                    self.error_at(start + err.valid_up_to() + 1, Code::InvalidUnicodeCodePoint)
                );
            }
            match self.next() {
                None => return Err(self.error(Code::EofWhileParsingString)),
                Some(b'"') => return Ok(()),
                Some(b'\\') => {
                    self.escape()?;
                }
                Some(_) => return Err(self.error(Code::ControlCharacterWhileParsingString)),
            }
        }
    }

    fn end_array(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(b']') => {
                self.at += 1;
                Ok(())
            }
            Some(b',') => {
                self.at += 1;
                match self.whitespace() {
                    Some(b']') => Err(self.peek_error(Code::TrailingComma)),
                    _ => Err(self.peek_error(Code::TrailingCharacters)),
                }
            }
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Err(self.peek_error(Code::EofWhileParsingList)),
        }
    }

    fn end_object(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(b'}') => {
                self.at += 1;
                Ok(())
            }
            Some(b',') => Err(self.peek_error(Code::TrailingComma)),
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Err(self.peek_error(Code::EofWhileParsingObject)),
        }
    }

    #[inline]
    fn ident(&mut self, rest: &[u8]) -> Result<(), Error> {
        if self.bytes.get(self.at..self.at + rest.len()) == Some(rest) {
            self.at += rest.len();
            return Ok(());
        }
        for &expected in rest {
            match self.next() {
                None => return Err(self.error(Code::EofWhileParsingValue)),
                Some(byte) if byte != expected => return Err(self.error(Code::ExpectedSomeIdent)),
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// A number whose text began at `start` (its `-`, if negative, already
    /// consumed). The visitor selects the conversion for floats beyond the exact fast path.
    fn number(
        &mut self,
        start: usize,
        positive: bool,
        read_float: fn(&str) -> Option<f64>,
    ) -> Result<Number, Error> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut significand = 0u64;
        let mut overflowed = false;
        let mut zero = true;
        match self.next() {
            None => return Err(self.error(Code::EofWhileParsingValue)),
            Some(b'0') => {
                if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    return Err(self.peek_error(Code::InvalidNumber));
                }
            }
            Some(first @ b'1'..=b'9') => {
                significand = u64::from(first - b'0');
                zero = false;
                let mut at = self.at;
                // Any 19 decimal digits fit in a u64, including the first.
                let safe_end = len.min(at + 18);
                while at < safe_end {
                    let d = bytes[at].wrapping_sub(b'0');
                    if d >= 10 {
                        break;
                    }
                    significand = significand * 10 + u64::from(d);
                    at += 1;
                }
                if at == safe_end {
                    while at < len {
                        let d = bytes[at].wrapping_sub(b'0');
                        if d >= 10 {
                            break;
                        }
                        at += 1;
                        match significand
                            .checked_mul(10)
                            .and_then(|n| n.checked_add(u64::from(d)))
                        {
                            Some(n) if !overflowed => significand = n,
                            _ => overflowed = true,
                        }
                    }
                }
                self.at = at;
            }
            Some(_) => return Err(self.error(Code::InvalidNumber)),
        }
        if !overflowed && !matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return Ok(if positive {
                Number::PosInt(significand)
            } else if zero {
                Number::Float(-0.0)
            } else if significand <= 1 << 63 {
                Number::NegInt((significand as i64).wrapping_neg())
            } else {
                Number::Float(-(significand as f64))
            });
        }
        let mut frac_digits = 0;
        if self.at < len && bytes[self.at] == b'.' {
            let mut at = self.at + 1;
            let frac_start = at;
            while at < len {
                let d = bytes[at].wrapping_sub(b'0');
                if d >= 10 {
                    break;
                }
                if d != 0 {
                    zero = false;
                }
                if !overflowed {
                    if significand <= (u64::MAX - 9) / 10 {
                        significand = significand * 10 + u64::from(d);
                    } else {
                        overflowed = true;
                    }
                }
                at += 1;
            }
            self.at = at;
            frac_digits = (at - frac_start) as i64;
            if at == frac_start {
                return Err(match self.peek() {
                    Some(_) => self.peek_error(Code::InvalidNumber),
                    None => self.peek_error(Code::EofWhileParsingValue),
                });
            }
        }
        let mut signed_exponent = 0i32;
        if self.at < len && matches!(bytes[self.at], b'e' | b'E') {
            self.at += 1;
            let positive_exponent = match self.peek() {
                Some(b'+') => {
                    self.at += 1;
                    true
                }
                Some(b'-') => {
                    self.at += 1;
                    false
                }
                _ => true,
            };
            let mut exponent = match self.next() {
                None => return Err(self.error(Code::EofWhileParsingValue)),
                Some(d @ b'0'..=b'9') => i32::from(d - b'0'),
                Some(_) => return Err(self.error(Code::InvalidNumber)),
            };
            while self.at < len && bytes[self.at].is_ascii_digit() {
                let d = i32::from(bytes[self.at] - b'0');
                self.at += 1;
                if exponent > (i32::MAX - d) / 10 {
                    // serde_json stops here: a nonzero number is out of
                    // range, the rest (a zero, or a vanishing negative
                    // exponent) is a zero of the number's sign.
                    if !zero && positive_exponent {
                        return Err(self.error(Code::NumberOutOfRange));
                    }
                    while self.at < len && bytes[self.at].is_ascii_digit() {
                        self.at += 1;
                    }
                    return Ok(Number::Float(if positive { 0.0 } else { -0.0 }));
                }
                exponent = exponent * 10 + d;
            }
            signed_exponent = if positive_exponent {
                exponent
            } else {
                -exponent
            };
        }
        if zero {
            return Ok(Number::Float(if positive { 0.0 } else { -0.0 }));
        }
        // Both operands are exact in this range. Let the visitor handle larger exponents.
        let exp10 = i64::from(signed_exponent) - frac_digits;
        if !overflowed && significand <= (1u64 << 53) && signed_exponent <= 22 && exp10 >= -22 {
            let mut value = significand as f64;
            if exp10 > 0 {
                value *= POW10[exp10 as usize];
            } else if exp10 < 0 {
                value /= POW10[(-exp10) as usize];
            }
            return Ok(Number::Float(if positive { value } else { -value }));
        }
        // The text is JSON number syntax, which is ASCII and which the
        // decimal reader accepts.
        let text = std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or_default();
        match read_float(text) {
            Some(value) if value.is_finite() => Ok(Number::Float(value)),
            _ => Err(self.error(Code::NumberOutOfRange)),
        }
    }

    /// Intern an object key after its opening quote, skipping UTF-8 revalidation on cache hits.
    fn interned_key(&mut self) -> Result<Arc<String>, Error> {
        let start = self.at;
        let end = scan_plain_json_bytes(self.bytes, start);
        if self.bytes.get(end) == Some(&b'"') {
            let raw = &self.bytes[start..end];
            self.at = end + 1;
            return match self.keys.lookup_raw(raw) {
                Ok(arc) => Ok(arc),
                Err((h, idx)) => {
                    let text = std::str::from_utf8(raw).map_err(|err| {
                        let mut error = self.error_at(self.at, Code::InvalidUnicodeCodePoint);
                        error.column = error.column.saturating_sub(raw.len() - err.valid_up_to());
                        error
                    })?;
                    Ok(self.keys.insert_at(idx, h, text))
                }
            };
        }
        let (text, keys) = self.string()?;
        Ok(match keys.lookup_raw(text.as_bytes()) {
            Ok(arc) => arc,
            Err((h, idx)) => keys.insert_at(idx, h, text),
        })
    }

    /// A string after its opening quote: borrowed from the input when it has
    /// no escapes. Its UTF-8 is checked; escapes must pair their surrogates.
    /// Split the borrow so object keys can be interned even when text uses scratch space.
    #[inline]
    fn string(&mut self) -> Result<(&str, &mut KeyInterner), Error> {
        let start = self.at;
        let end = scan_plain_json_bytes(self.bytes, start);
        if self.bytes.get(end) == Some(&b'"') {
            self.at = end + 1;
            let raw = &self.bytes[start..end];
            let text = std::str::from_utf8(raw).map_err(|err| {
                let mut error = self.error_at(self.at, Code::InvalidUnicodeCodePoint);
                error.column = error.column.saturating_sub(raw.len() - err.valid_up_to());
                error
            })?;
            return Ok((text, &mut self.keys));
        }
        self.string_slow(start, end)
    }

    #[cold]
    fn string_slow(
        &mut self,
        mut start: usize,
        mut end: usize,
    ) -> Result<(&str, &mut KeyInterner), Error> {
        self.scratch.clear();
        loop {
            self.at = end;
            match self.peek() {
                None => return Err(self.error(Code::EofWhileParsingString)),
                Some(b'"') => {
                    let text: &[u8] = if self.scratch.is_empty() {
                        &self.bytes[start..self.at]
                    } else {
                        self.scratch.extend_from_slice(&self.bytes[start..self.at]);
                        &self.scratch
                    };
                    self.at += 1;
                    let text = std::str::from_utf8(text).map_err(|err| {
                        let mut error = self.error_at(self.at, Code::InvalidUnicodeCodePoint);
                        error.column = error.column.saturating_sub(text.len() - err.valid_up_to());
                        error
                    })?;
                    return Ok((text, &mut self.keys));
                }
                Some(b'\\') => {
                    self.scratch.extend_from_slice(&self.bytes[start..self.at]);
                    self.at += 1;
                    let c = self.escape()?;
                    self.scratch
                        .extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    start = self.at;
                    end = scan_plain_json_bytes(self.bytes, start);
                }
                Some(_) => {
                    self.at += 1;
                    return Err(self.error(Code::ControlCharacterWhileParsingString));
                }
            }
        }
    }

    fn escape(&mut self) -> Result<char, Error> {
        let byte = match self.next() {
            None => return Err(self.error(Code::EofWhileParsingString)),
            Some(b'"') => b'"',
            Some(b'\\') => b'\\',
            Some(b'/') => b'/',
            Some(b'b') => 0x08,
            Some(b'f') => 0x0c,
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'u') => return self.unicode_escape(),
            Some(_) => return Err(self.error(Code::InvalidEscape)),
        };
        Ok(char::from(byte))
    }

    fn hex4(&mut self) -> Result<u16, Error> {
        let Some(four) = self.bytes.get(self.at..self.at + 4) else {
            self.at = self.bytes.len();
            return Err(self.error(Code::EofWhileParsingString));
        };
        self.at += 4;
        let d0 = HEX_LUT[four[0] as usize];
        let d1 = HEX_LUT[four[1] as usize];
        let d2 = HEX_LUT[four[2] as usize];
        let d3 = HEX_LUT[four[3] as usize];
        if (d0 | d1 | d2 | d3) & 0x80 != 0 {
            return Err(self.error(Code::InvalidEscape));
        }
        Ok((u16::from(d0) << 12) | (u16::from(d1) << 8) | (u16::from(d2) << 4) | u16::from(d3))
    }

    fn unicode_escape(&mut self) -> Result<char, Error> {
        let n = self.hex4()?;
        let code = match n {
            0xDC00..=0xDFFF => return Err(self.error(Code::LoneLeadingSurrogateInHexEscape)),
            0xD800..=0xDBFF => {
                for expected in *b"\\u" {
                    match self.peek() {
                        None => return Err(self.error(Code::EofWhileParsingString)),
                        Some(byte) => {
                            self.at += 1;
                            if byte != expected {
                                return Err(self.error(Code::UnexpectedEndOfHexEscape));
                            }
                        }
                    }
                }
                let low = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return Err(self.error(Code::LoneLeadingSurrogateInHexEscape));
                }
                0x1_0000 + ((u32::from(n - 0xD800) << 10) | u32::from(low - 0xDC00))
            }
            _ => u32::from(n),
        };
        // Every code here is a scalar value: surrogates were paired above.
        Ok(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
    }
}

const POW10: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

const HEX_LUT: [u8; 256] = {
    let mut table = [0xFFu8; 256];
    let mut i = 0u8;
    while i < 10 {
        table[(b'0' + i) as usize] = i;
        i += 1;
    }
    let mut j = 0u8;
    while j < 6 {
        table[(b'a' + j) as usize] = 10 + j;
        table[(b'A' + j) as usize] = 10 + j;
        j += 1;
    }
    table
};

impl Items<'_, '_> {
    #[inline]
    pub(crate) fn value_scratch_len(&self) -> usize {
        self.parser.value_scratch.len()
    }

    #[inline]
    pub(crate) fn push_value(&mut self, value: Value) {
        self.parser.value_scratch.push(value);
    }

    #[inline]
    pub(crate) fn truncate_values(&mut self, base: usize) {
        self.parser.value_scratch.truncate(base);
    }

    #[inline]
    pub(crate) fn finish_value_array(&mut self, base: usize) -> Vec<Value> {
        take_tail(&mut self.parser.value_scratch, base)
    }

    #[inline]
    pub(crate) fn finish_value_items(&mut self, base: usize) -> exact_plan::Items {
        if base == self.parser.value_scratch.len() {
            exact_plan::Items::default()
        } else {
            exact_plan::Items::from(self.parser.value_scratch.drain(base..))
        }
    }

    #[inline]
    pub(crate) fn skip_next(&mut self, read_float: fn(&str) -> Option<f64>) -> Result<bool, Error> {
        if !self.separator()? {
            return Ok(false);
        }
        self.parser.skip_value(read_float)?;
        Ok(true)
    }

    #[inline]
    pub(crate) fn skip_remaining(
        &mut self,
        read_float: fn(&str) -> Option<f64>,
    ) -> Result<(), Error> {
        while self.skip_next(read_float)? {}
        Ok(())
    }

    /// The next element, visited; `None` at the closing bracket.
    pub(crate) fn next<V: Visit>(&mut self, visit: V) -> Result<Option<V::Out>, Error> {
        if !self.separator()? {
            return Ok(None);
        }
        self.parser.value(visit).map(Some)
    }

    /// The next element's first byte, with the parser at it; `None` at the
    /// closing bracket. The caller visits it (`visit_at`) or, holding bytes
    /// a full decode accepted that it begins with, moves past them (`skip_to`).
    pub(crate) fn next_start(&mut self) -> Result<Option<usize>, Error> {
        Ok(self.separator()?.then_some(self.parser.at))
    }

    /// The input from `start` to its end.
    pub(crate) fn rest(&self, start: usize) -> &[u8] {
        &self.parser.bytes[start..]
    }

    /// The parser's place, just past what it last read.
    pub(crate) fn at(&self) -> usize {
        self.parser.at
    }

    /// Past an element the caller knows ends at `end`.
    pub(crate) fn skip_to(&mut self, end: usize) {
        self.parser.at = end;
    }

    /// Visit the element `next_start` found at `start`, from its first byte.
    pub(crate) fn visit_at<V: Visit>(&mut self, start: usize, visit: V) -> Result<V::Out, Error> {
        self.parser.at = start;
        self.parser.value(visit)
    }

    /// Past the separator before the next element: false at the closing bracket.
    fn separator(&mut self) -> Result<bool, Error> {
        let parser = &mut *self.parser;
        let Some(peek) = parser.whitespace() else {
            return Err(parser.peek_error(Code::EofWhileParsingList));
        };
        if peek == b']' {
            return Ok(false);
        }
        if self.first {
            self.first = false;
        } else if peek == b',' {
            parser.at += 1;
            match parser.whitespace() {
                Some(b']') => return Err(parser.peek_error(Code::TrailingComma)),
                Some(_) => {}
                None => return Err(parser.peek_error(Code::EofWhileParsingValue)),
            }
        } else {
            return Err(parser.peek_error(Code::ExpectedListCommaOrEnd));
        }
        Ok(true)
    }
}

impl Members<'_, '_> {
    #[inline]
    pub(crate) fn value_scratch_len(&self) -> usize {
        self.parser.value_scratch.len()
    }

    #[inline]
    pub(crate) fn push_value(&mut self, value: Value) {
        self.parser.value_scratch.push(value);
    }

    #[inline]
    pub(crate) fn truncate_values(&mut self, base: usize) {
        self.parser.value_scratch.truncate(base);
    }

    #[inline]
    pub(crate) fn finish_value_items(&mut self, base: usize) -> exact_plan::Items {
        if base == self.parser.value_scratch.len() {
            exact_plan::Items::default()
        } else {
            exact_plan::Items::from(self.parser.value_scratch.drain(base..))
        }
    }

    #[inline]
    pub(crate) fn skip_value(&mut self, read_float: fn(&str) -> Option<f64>) -> Result<(), Error> {
        self.colon()?;
        self.parser.skip_value(read_float)
    }

    #[inline]
    pub(crate) fn skip_remaining(
        &mut self,
        read_float: fn(&str) -> Option<f64>,
    ) -> Result<(), Error> {
        while self.next_key_quote()? {
            self.parser.skip_string()?;
            self.skip_value(read_float)?;
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn member_scratch_len(&self) -> usize {
        self.parser.member_scratch.len()
    }

    #[inline]
    pub(crate) fn push_member(&mut self, key: Arc<String>, value: Json) {
        self.parser.member_scratch.push((key, value));
    }

    pub(crate) fn finish_object(&mut self, base: usize) -> Object {
        let scratch = &mut self.parser.member_scratch;
        let len = scratch.len() - base;
        if len == 0 {
            return Object::new();
        }
        // Deduplicate small objects before allocating their final buffer.
        if len > 1 && len <= 16 {
            let slice = &mut scratch[base..];
            if !slice.is_sorted_by(|a, b| a.0 < b.0) {
                slice.sort_by(|a, b| a.0.cmp(&b.0));
                let mut write = 0usize;
                for read in 1..len {
                    if slice[read].0 == slice[write].0 {
                        slice.swap(read, write);
                    } else {
                        write += 1;
                        if write != read {
                            slice.swap(write, read);
                        }
                    }
                }
                scratch.truncate(base + write + 1);
            }
        }
        Object::of(take_tail(scratch, base))
    }

    fn key_shared(&mut self) -> Result<Option<Arc<String>>, Error> {
        if !self.next_key_quote()? {
            return Ok(None);
        }
        if self.parser.bytes.len() >= 128 {
            self.parser.interned_key().map(Some)
        } else {
            let (key, _) = self.parser.string()?;
            Ok(Some(Arc::new(key.to_owned())))
        }
    }

    /// The next member's key, or `None` at the closing brace.
    pub(crate) fn key(&mut self) -> Result<Option<&str>, Error> {
        if !self.next_key_quote()? {
            return Ok(None);
        }
        Ok(Some(self.parser.string()?.0))
    }

    fn next_key_quote(&mut self) -> Result<bool, Error> {
        let parser = &mut *self.parser;
        let Some(peek) = parser.whitespace() else {
            return Err(parser.peek_error(Code::EofWhileParsingObject));
        };
        if peek == b'}' {
            return Ok(false);
        }
        if self.first {
            self.first = false;
            if peek != b'"' {
                return Err(parser.peek_error(Code::KeyMustBeAString));
            }
        } else if peek == b',' {
            parser.at += 1;
            match parser.whitespace() {
                Some(b'"') => {}
                Some(b'}') => return Err(parser.peek_error(Code::TrailingComma)),
                Some(_) => return Err(parser.peek_error(Code::KeyMustBeAString)),
                None => return Err(parser.peek_error(Code::EofWhileParsingValue)),
            }
        } else {
            return Err(parser.peek_error(Code::ExpectedObjectCommaOrEnd));
        }
        parser.at += 1;
        Ok(true)
    }

    /// The value of the key just read, visited.
    pub(crate) fn value<V: Visit>(&mut self, visit: V) -> Result<V::Out, Error> {
        self.colon()?;
        self.parser.value(visit)
    }

    fn colon(&mut self) -> Result<(), Error> {
        let parser = &mut *self.parser;
        match parser.whitespace() {
            Some(b':') => parser.at += 1,
            Some(_) => return Err(parser.peek_error(Code::ExpectedColon)),
            None => return Err(parser.peek_error(Code::EofWhileParsingObject)),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    use crate::json::Json;

    #[test]
    fn number_fast_paths_and_small_object_dedup_match_semantics() {
        let parsed = parse(
            br#"{"z":0,"a":-0,"b":12345678901234567890,"c":-9223372036854775808,"d":1.5e2,"a":42,"z":-1}"#,
        )
        .unwrap();
        let obj = parsed.as_object().unwrap();
        assert_eq!(obj.len(), 5);
        assert_eq!(obj.get("a").and_then(Json::as_f64), Some(42.0));
        assert_eq!(
            obj.get("b").and_then(Json::as_f64),
            Some(12345678901234567890.0)
        );
        assert_eq!(
            obj.get("c").and_then(Json::as_f64),
            Some(-9223372036854775808.0)
        );
        assert_eq!(obj.get("d").and_then(Json::as_f64), Some(150.0));
        assert_eq!(obj.get("z").and_then(Json::as_f64), Some(-1.0));

        let neg_zero = parse(b"-0").unwrap();
        assert!(neg_zero.as_f64().unwrap().is_sign_negative());
        assert_eq!(neg_zero.as_f64().unwrap(), 0.0);

        let mut rows = br#"[{"k":1,"v":"x"},{"k":2,"v":"y"}]"#.to_vec();
        rows.resize(128, b' ');
        let repeated = parse(&rows).unwrap();
        let arr = repeated.as_array().unwrap();
        assert_eq!(
            arr[0].as_object().unwrap().get("k").and_then(Json::as_f64),
            Some(1.0)
        );
        assert_eq!(
            arr[1].as_object().unwrap().get("v").and_then(Json::as_str),
            Some("y")
        );

        let mut invalid = b"{\"bad\xff\":1}".to_vec();
        let err = parse(&invalid).unwrap_err();
        invalid.resize(128, b' ');
        assert_eq!(parse(&invalid).unwrap_err(), err);
        assert!(parse(b"01").is_err());
        assert!(parse(b"-").is_err());
    }
}
