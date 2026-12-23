//! `Opcode::NativeProps` serialization matching `exact_runner::stdlib::native_props`,
//! implemented without `std` or `serde_json` so `exact-core-eval` remains `#![no_std]`.
use alloc::{borrow::Cow, string::String, vec::Vec};
use exact_plan::value::quote_json as quote;
use exact_plan::Value;

const MAX_SCHEMA_DEPTH: usize = 64;

/// Read a serialized property by its decoded key. The last value of a repeated key wins.
pub fn string_property(input: &str, key: &str) -> Option<String> {
    if !input.contains('\\') && !input.contains(key) {
        return None;
    }
    let mut p = Parser { s: input, pos: 0 };
    p.ws();
    let mut found = None;
    p.delimited(b'{', b'}', |p| {
        let k = p.field::<true>()?;
        if k == key && p.peek() == Some(b'"') {
            found = Some(p.str_cow::<true>()?);
        } else {
            p.value::<false>(1)?;
            if k == key {
                found = None;
            }
        }
        Some(())
    })?;
    p.ws();
    (p.pos == p.s.len()).then_some(found)?.map(Cow::into_owned)
}

pub fn serialize(pairs: &[Value]) -> Option<String> {
    let est = pairs
        .iter()
        .fold(2usize, |n, v| n.saturating_add(v.text_len().max(8) + 4));
    let mut out = String::with_capacity(est.min(4096));
    out.push('{');
    let mut typed_buf = String::new();
    for pair in pairs.chunks(2) {
        let [key, value] = pair else { return None };
        let value = match value {
            Value::Option(None) => continue,
            Value::Option(Some(inner)) => inner.as_ref(),
            v => v,
        };
        let (key, schema) = match key {
            Value::List(k) => {
                let [name, schema] = &k[..] else {
                    return None;
                };
                let parsed = parse_json(schema.as_str()?)?;
                (name.as_str()?, Some(parsed))
            }
            k => (k.as_str()?, None),
        };
        if out.len() > 1 {
            out.push(',');
        }
        quote(key, &mut out);
        out.push(':');
        match (value, schema) {
            (v, Some(schema)) => {
                typed_buf.clear();
                typed_json(v, &schema, &mut typed_buf)?;
                quote(&typed_buf, &mut out);
            }
            (v, None) if v.is_str() => quote(v.text(), &mut out),
            (Value::Number(n), None) => {
                out.push('"');
                exact_num::push_js(*n, &mut out);
                out.push('"');
            }
            (Value::Bool(b), None) => out.push_str(if *b { "\"true\"" } else { "\"false\"" }),
            _ => return None,
        }
    }
    out.push('}');
    Some(out)
}

fn typed_json(v: &Value, schema: &Json<'_>, out: &mut String) -> Option<()> {
    match v {
        Value::Option(None) => out.push_str("null"),
        Value::Option(Some(inner)) => {
            typed_json(inner, schema.get("o").unwrap_or(schema), out)?;
        }
        Value::List(items) => {
            let item = schema.get("l")?;
            out.push('[');
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                typed_json(x, item, out)?;
            }
            out.push(']');
        }
        Value::Record(fields) => {
            let Json::Array(names) = schema.get("r")? else {
                return None;
            };
            out.push('{');
            let mut first = true;
            for (field, x) in names.iter().zip(fields.iter()) {
                if matches!(x, Value::Option(None)) {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                let Json::Array(pair) = field else {
                    return None;
                };
                let Json::Str(name) = pair.first()? else {
                    return None;
                };
                quote(name, out);
                out.push(':');
                typed_json(x, pair.get(1)?, out)?;
            }
            out.push('}');
        }
        v if v.is_str() => quote(v.as_str()?, out),
        Value::Number(n) if n.is_finite() => exact_num::push_js(*n, out),
        Value::Number(_) => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        _ => return None,
    }
    Some(())
}

enum Json<'a> {
    Null,
    Bool,
    Num,
    Str(Cow<'a, str>),
    Array(Vec<Json<'a>>),
    Object(Vec<(Cow<'a, str>, Json<'a>)>),
}

impl<'a> Json<'a> {
    fn get(&self, key: &str) -> Option<&Json<'a>> {
        match self {
            Json::Object(entries) => entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

struct Parser<'a> {
    s: &'a str,
    pos: usize,
}

fn parse_json(input: &str) -> Option<Json<'_>> {
    let mut p = Parser { s: input, pos: 0 };
    let value = p.value::<true>(0)?;
    p.ws();
    (p.pos == p.s.len()).then_some(value)
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self
            .peek()
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.pos).copied()
    }

    fn field<const COLLECT: bool>(&mut self) -> Option<Cow<'a, str>> {
        let k = self.str_cow::<COLLECT>()?;
        self.ws();
        self.eat(b':').then_some(())?;
        self.ws();
        Some(k)
    }

    fn value<const COLLECT: bool>(&mut self, depth: usize) -> Option<Json<'a>> {
        if depth > MAX_SCHEMA_DEPTH {
            return None;
        }
        let keep = |v: Json<'a>| if COLLECT { v } else { Json::Null };
        self.ws();
        match self.peek()? {
            b'"' => Some(keep(Json::Str(self.str_cow::<COLLECT>()?))),
            b'[' => {
                let mut items = Vec::new();
                self.delimited(b'[', b']', |p| {
                    let v = p.value::<COLLECT>(depth + 1)?;
                    if COLLECT {
                        items.push(v);
                    }
                    Some(())
                })?;
                Some(keep(Json::Array(items)))
            }
            b'{' => {
                let mut entries = Vec::new();
                self.delimited(b'{', b'}', |p| {
                    let k = p.field::<COLLECT>()?;
                    let v = p.value::<COLLECT>(depth + 1)?;
                    if COLLECT {
                        entries.push((k, v));
                    }
                    Some(())
                })?;
                Some(keep(Json::Object(entries)))
            }
            b't' => self.lit(b"true").map(|()| Json::Bool),
            b'f' => self.lit(b"false").map(|()| Json::Bool),
            b'n' => self.lit(b"null").map(|()| Json::Null),
            b'-' | b'0'..=b'9' => self.number().map(|()| Json::Num),
            _ => None,
        }
    }

    fn delimited(
        &mut self,
        open: u8,
        close: u8,
        mut item: impl FnMut(&mut Self) -> Option<()>,
    ) -> Option<()> {
        self.eat(open).then_some(())?;
        self.ws();
        if self.eat(close) {
            return Some(());
        }
        loop {
            self.ws();
            item(self)?;
            self.ws();
            if self.eat(close) {
                return Some(());
            }
            self.eat(b',').then_some(())?;
        }
    }

    fn lit(&mut self, word: &[u8]) -> Option<()> {
        (self.s.as_bytes().get(self.pos..self.pos + word.len()) == Some(word))
            .then(|| self.pos += word.len())
    }

    fn eat(&mut self, b: u8) -> bool {
        let hit = self.peek() == Some(b);
        self.pos += usize::from(hit);
        hit
    }

    fn digits(&mut self) -> Option<()> {
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        (self.pos > start).then_some(())
    }

    fn number(&mut self) -> Option<()> {
        self.eat(b'-');
        match self.peek()? {
            b'0' => self.pos += 1,
            b'1'..=b'9' => self.digits()?,
            _ => return None,
        }
        if self.eat(b'.') {
            self.digits()?;
        }
        if self.eat(b'e') || self.eat(b'E') {
            let _ = self.eat(b'+') || self.eat(b'-');
            self.digits()?;
        }
        Some(())
    }

    fn str_cow<const COLLECT: bool>(&mut self) -> Option<Cow<'a, str>> {
        let mut scratch = String::new();
        let plain = json_string::<COLLECT>(self.s, &mut self.pos, &mut scratch)?;
        Some(match plain {
            _ if !COLLECT => Cow::Borrowed(""),
            Some(s) => Cow::Borrowed(s),
            None => Cow::Owned(scratch),
        })
    }
}

/// Read one quoted JSON string or return `None` for malformed input.
/// The inner option borrows plain text. For escaped text it is empty,
/// and only callers that set `COLLECT` get the decoded value in scratch.
#[inline]
pub fn json_string<'a, const COLLECT: bool>(
    text: &'a str,
    at: &mut usize,
    scratch: &mut String,
) -> Option<Option<&'a str>> {
    let bytes = text.as_bytes();
    if *bytes.get(*at)? != b'"' {
        return None;
    }
    let start = *at + 1;
    let mut pos = exact_plan::value::scan_plain_json_bytes(bytes, start);
    if *bytes.get(pos)? == b'"' {
        *at = pos + 1;
        return Some(Some(&text[start..pos]));
    }
    if COLLECT {
        scratch.clear();
        scratch.push_str(&text[start..pos]);
    }
    loop {
        match *bytes.get(pos)? {
            b'"' => {
                *at = pos + 1;
                return Some(None);
            }
            b'\\' => {
                let esc = *bytes.get(pos + 1)?;
                pos += 2;
                let ch = match esc {
                    b'"' | b'\\' | b'/' => esc as char,
                    b'b' => '\u{0008}',
                    b'f' => '\u{000c}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'u' => {
                        let mut chars = bytes[pos..].iter().copied().map(char::from);
                        let ch = exact_plan::value::json_unicode_escape(&mut chars)?;
                        pos = bytes.len() - chars.len();
                        ch
                    }
                    _ => return None,
                };
                if COLLECT {
                    scratch.push(ch);
                }
            }
            0..=0x1f => return None,
            _ => {
                let run = pos;
                pos = exact_plan::value::scan_plain_json_bytes(bytes, run);
                if COLLECT {
                    scratch.push_str(&text[run..pos]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::string_property;

    #[test]
    fn string_property_unicode_escape_refuses_a_sign() {
        assert_eq!(
            string_property(r#"{"a":"\u0041\uD83D\uDE80!"}"#, "a").as_deref(),
            Some("A\u{1f680}!")
        );
        assert_eq!(string_property(r#"{"a":"\u+041"}"#, "a"), None);
    }
}
