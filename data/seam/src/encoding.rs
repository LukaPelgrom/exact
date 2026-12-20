//! Pure JSON and base64 encoding helpers shared by the data seam and hosts.

use exact_plan::Value;

const B64_ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64_DEC: [u8; 256] = {
    let (mut t, mut i) = ([0xFFu8; 256], 0);
    while i < 64 {
        t[B64_ENC[i] as usize] = i as u8;
        i += 1;
    }
    t
};

/// Standard base64 (with padding) — a request or reply body in a batch.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = ((c[0] as u32) << 16)
            | ((c.get(1).copied().unwrap_or(0) as u32) << 8)
            | c.get(2).copied().unwrap_or(0) as u32;
        out.extend_from_slice(&[
            B64_ENC[(n >> 18) as usize & 63],
            B64_ENC[(n >> 12) as usize & 63],
            if c.len() > 1 {
                B64_ENC[(n >> 6) as usize & 63]
            } else {
                b'='
            },
            if c.len() > 2 {
                B64_ENC[n as usize & 63]
            } else {
                b'='
            },
        ]);
    }
    String::from_utf8(out).expect("base64 is ASCII")
}

/// The inverse of [`base64`]; `None` for anything that is not strict RFC 4648 base64
/// (valid length, at most 2 `=` pad bytes only at the end, and canonical zero trailing bits).
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    let raw = text.as_bytes();
    let pad = raw.iter().rev().take_while(|&&b| b == b'=').count();
    let body = &raw[..raw.len() - pad];
    if pad > 2 || (pad > 0 && raw.len() % 4 != 0) || body.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() * 3 / 4);
    let mut chunks = body.chunks_exact(4);
    for c in &mut chunks {
        let [a, b, d, e] = [0, 1, 2, 3].map(|i| B64_DEC[c[i] as usize]);
        if (a | b | d | e) & 0x80 != 0 {
            return None;
        }
        let n = ((a as u32) << 18) | ((b as u32) << 12) | ((d as u32) << 6) | e as u32;
        out.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let (a, b) = (B64_DEC[rem[0] as usize], B64_DEC[rem[1] as usize]);
        let d = rem.get(2).map_or(0, |&c| B64_DEC[c as usize]);
        if (a | b | d) & 0x80 != 0 || if rem.len() == 2 { b & 0x0F } else { d & 0x03 } != 0 {
            return None;
        }
        out.push((a << 2) | (b >> 4));
        if rem.len() == 3 {
            out.push((b << 4) | (d >> 2));
        }
    }
    Some(out)
}

/// A plan value as JSON with no type to hand: records positional.
pub fn untyped_json(v: &Value, out: &mut String) {
    exact_plan::value::untyped_json(v, out);
}

/// A value as the JSON a surface's arguments cross in: numbers shortest,
/// records and lists as arrays, `none` as `null`.
pub fn value_json(value: &Value, out: &mut String) {
    match value {
        Value::Number(n) if n.is_finite() => {
            exact_num::push_text!(out, "{}", exact_num::Shortest(*n))
        }
        Value::Number(_) | Value::Unit | Value::Option(None) => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        v @ exact_plan::str_value!() => quote(v.text(), out),
        Value::Option(Some(v)) => value_json(v, out),
        Value::List(items) | Value::Record(items) => {
            out.push('[');
            for (i, value) in items.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                value_json(value, out);
            }
            out.push(']');
        }
    }
}

/// Format a finite number as JSON, or `null`, without a temporary string.
pub fn num(n: f64) -> Num {
    Num(n)
}

/// [`num`]'s number: a piece of `exact_num::text!` for journal lines,
/// which skip `core::fmt`, and `Display` (the same text) for JSON replies.
pub struct Num(f64);

impl std::fmt::Display for Num {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use exact_num::Piece;
        let mut text = String::new();
        self.push_to(&mut text);
        f.write_str(&text)
    }
}

impl exact_num::Piece for Num {
    fn push_to(&self, out: &mut String) {
        exact_plan::value::push_json_number(self.0, out);
    }
}

/// A JSON string.
pub fn quote(s: &str, out: &mut String) {
    exact_plan::value::quote_json(s, out);
}

/// Append `s` as a compact JSON string matching `serde_json::to_string` byte-for-byte.
pub(crate) fn push_json_str(s: &str, out: &mut String) {
    // The plan uses long escapes for backspace and form feed. Request JSON uses \b and \f.
    if s.bytes().any(|b| matches!(b, 8 | 12)) {
        out.push_str(&serde_json::to_string(s).expect("a JSON string"));
    } else {
        quote(s, out);
    }
}

/// The string value of a top-level `"key":"…"` field in a JSON object, with
/// JSON's escapes decoded (surrogate pairs included). `None` when the key is
/// absent at the top level, the value is not a string, or the string never
/// ends.
pub fn field_str(json: &str, key: &str) -> Option<String> {
    let rest = after_key(json, key)?.strip_prefix('"')?;
    let stop = rest.bytes().position(|b| b == b'"' || b == b'\\')?;
    if rest.as_bytes()[stop] == b'"' {
        return Some(rest[..stop].to_owned());
    }
    let mut out = String::with_capacity(stop + 16);
    out.push_str(&rest[..stop]);
    let mut chars = rest[stop..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => out.push(exact_plan::value::json_unicode_escape(&mut chars)?),
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// The numeric value of a top-level `"key":N` field.
pub fn field_num(json: &str, key: &str) -> Option<f64> {
    let rest = after_key(json, key)?;
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')))
        .unwrap_or(rest.len());
    exact_num::parse_f64(&rest[..end]).ok()
}

/// Whether a top-level `"key":true` field is set.
pub fn field_bool(json: &str, key: &str) -> bool {
    after_key(json, key).is_some_and(|rest| rest.starts_with("true"))
}

fn scan_json_str(b: &[u8], quote: usize) -> Option<(usize, bool)> {
    let (mut j, mut plain) = (quote + 1, true);
    while let Some(&c) = b.get(j) {
        if c == b'\\' {
            plain = false;
            j = j.saturating_add(2);
        } else if c == b'"' {
            return Some((j, plain));
        } else {
            plain &= c >= 0x20;
            j += 1;
        }
    }
    None
}

/// What follows `"key":` at the top level of a JSON object.
/// Returns `None` if the key is absent or appears more than once at the top level,
/// preventing duplicate-key parser differentials against last-wins JSON parsers.
#[doc(hidden)]
pub fn after_key<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let b = json.as_bytes();
    let (mut i, mut depth, mut found) = (0, 0i32, None);
    while i < b.len() {
        if b[i] != b'"' {
            depth +=
                i32::from(matches!(b[i], b'{' | b'[')) - i32::from(matches!(b[i], b'}' | b']'));
            i += 1;
            continue;
        }
        let (j, _) = scan_json_str(b, i)?;
        let token = json.get(i + 1..j)?;
        i = j + 1;
        if depth == 1 && token == key {
            if let Some(rest) = json.get(i..)?.trim_start().strip_prefix(':') {
                if found.is_some() {
                    return None;
                }
                found = Some(rest.trim_start());
            }
        }
    }
    found
}

/// Whether a top-level JSON object declares any key more than once (including escaped key spellings).
pub fn has_duplicate_top_level_key(json: &str) -> bool {
    use std::borrow::Cow;
    let b = json.as_bytes();
    let (mut i, mut depth) = (0, 0i32);
    let mut seen: std::collections::BTreeSet<Cow<'_, str>> = std::collections::BTreeSet::new();
    while i < b.len() {
        if b[i] != b'"' {
            depth +=
                i32::from(matches!(b[i], b'{' | b'[')) - i32::from(matches!(b[i], b'}' | b']'));
            i += 1;
            continue;
        }
        let Some((j, plain)) = scan_json_str(b, i) else {
            return true;
        };
        let raw = &json[i..=j];
        i = j + 1;
        if depth == 1 && json[i..].trim_start().starts_with(':') {
            let key = if plain {
                Cow::Borrowed(&raw[1..raw.len() - 1])
            } else if let Ok(decoded) = serde_json::from_str::<String>(raw) {
                Cow::Owned(decoded)
            } else {
                return true;
            };
            if !seen.insert(key) {
                return true;
            }
        }
    }
    false
}
