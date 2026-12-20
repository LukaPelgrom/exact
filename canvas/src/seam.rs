//! The TypeScript seam's reply (LLP 1056 D1): what `canvasSeam(draw).draw`
//! in `canvas/recorder.js` returns, `{"lists":[base64…],"frame":bool,
//! "error":null|string,"notes":[string…]}`, read without a JSON library so
//! the web's wasm and native hosts share it.

use std::borrow::Cow;

/// A draw's reply from a TypeScript module.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeamReply {
    /// The recorded lists, decoded.
    pub lists: Vec<Vec<u8>>,
    /// Whether it asked for another frame.
    pub frame: bool,
    /// What it threw.
    pub error: Option<String>,
    /// Development notes.
    pub notes: Vec<String>,
}

struct Cursor<'a> {
    src: &'a str,
    s: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn slice_lossy(&self, start: usize, end: usize) -> Cow<'a, str> {
        if self.src.is_char_boundary(start) && self.src.is_char_boundary(end) {
            Cow::Borrowed(&self.src[start..end])
        } else {
            String::from_utf8_lossy(&self.s[start..end])
        }
    }
    fn ws(&mut self) {
        while self.at < self.s.len() && self.s[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }
    fn eat(&mut self, b: u8) -> Result<(), String> {
        self.ws();
        if self.s.get(self.at) == Some(&b) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!(
                "seam reply: expected `{}` at {}",
                b as char, self.at
            ))
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.at).copied()
    }
    fn word(&mut self, w: &str) -> bool {
        self.ws();
        if self.s[self.at..].starts_with(w.as_bytes()) {
            self.at += w.len();
            true
        } else {
            false
        }
    }
    fn string(&mut self) -> Result<Cow<'a, str>, String> {
        self.eat(b'"')?;
        let mut out = String::new();
        let mut plain_start = self.at;
        loop {
            let Some(&c) = self.s.get(self.at) else {
                return Err("seam reply: unterminated string".into());
            };
            match c {
                b'"' => {
                    let end = self.at;
                    self.at += 1;
                    let chunk = self.slice_lossy(plain_start, end);
                    if out.is_empty() {
                        return Ok(chunk);
                    }
                    out.push_str(&chunk);
                    return Ok(Cow::Owned(out));
                }
                b'\\' => {
                    out.push_str(&self.slice_lossy(plain_start, self.at));
                    self.at += 1;
                    let e = *self.s.get(self.at).ok_or("seam reply: bad escape")?;
                    self.at += 1;
                    match e {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' => {
                            let hex = std::str::from_utf8(
                                self.s
                                    .get(self.at..self.at + 4)
                                    .ok_or("seam reply: bad \\u")?,
                            )
                            .map_err(|e| e.to_string())?;
                            let mut code =
                                u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
                            self.at += 4;
                            // A high surrogate pairs only with a low one; any other
                            // escape after it is read on its own (RFC 8259 §7).
                            let low = (0xD800..0xDC00)
                                .contains(&code)
                                .then(|| self.s[self.at..].strip_prefix(b"\\u"))
                                .flatten()
                                .and_then(|r| r.get(..4))
                                .and_then(|h| std::str::from_utf8(h).ok())
                                .and_then(|h| u32::from_str_radix(h, 16).ok())
                                .filter(|low| (0xDC00..0xE000).contains(low));
                            if let Some(low) = low {
                                code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                                self.at += 6;
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        other => out.push(other as char),
                    }
                    plain_start = self.at;
                }
                _ => {
                    self.at += 1;
                }
            }
        }
    }

    fn strings<T>(
        &mut self,
        read: impl Fn(Cow<'a, str>) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        self.eat(b'[')?;
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Vec::new());
        }
        let first = read(self.string()?)?;
        match self.peek() {
            Some(b']') => {
                self.at += 1;
                return Ok(vec![first]);
            }
            Some(b',') => self.at += 1,
            _ => return Err("seam reply: bad array".into()),
        }
        let mut out = Vec::with_capacity(4);
        out.push(first);
        loop {
            out.push(read(self.string()?)?);
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(out);
                }
                _ => return Err("seam reply: bad array".into()),
            }
        }
    }
}

const B64_INVALID: u8 = 0xff;
const B64_TABLE: [u8; 256] = {
    let mut t = [B64_INVALID; 256];
    let mut i = 0u8;
    while i < 26 {
        t[(b'A' + i) as usize] = i;
        t[(b'a' + i) as usize] = i + 26;
        i += 1;
    }
    let mut d = 0u8;
    while d < 10 {
        t[(b'0' + d) as usize] = d + 52;
        d += 1;
    }
    t[b'+' as usize] = 62;
    t[b'/' as usize] = 63;
    t
};

fn decode_quad([a, b, c, d]: [u8; 4]) -> [u8; 3] {
    [(a << 2) | (b >> 4), (b << 4) | (c >> 2), (c << 6) | d]
}

/// Decode standard base64 (with or without padding).
pub fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let raw = text.as_bytes();
    let trimmed = raw
        .strip_suffix(b"==")
        .or_else(|| raw.strip_suffix(b"="))
        .unwrap_or(raw);
    let len = trimmed.len();
    let mut out = Vec::with_capacity(len / 4 * 3 + (len % 4).div_ceil(2));
    let mut rest = trimmed;
    while let Some(([a, b, c, d], tail)) = rest.split_first_chunk::<4>() {
        let a = B64_TABLE[*a as usize];
        let b = B64_TABLE[*b as usize];
        let c = B64_TABLE[*c as usize];
        let d = B64_TABLE[*d as usize];
        if (a | b | c | d) == B64_INVALID {
            break;
        }
        out.extend_from_slice(&decode_quad([a, b, c, d]));
        rest = tail;
    }
    // A short tail or an embedded padding byte needs the scalar decoder.
    let mut quad = [0; 4];
    let mut len = 0usize;
    for &byte in rest {
        if byte == b'=' {
            continue;
        }
        let v = B64_TABLE[byte as usize];
        if v == B64_INVALID {
            return Err(format!("base64: `{}`", byte as char));
        }
        quad[len] = v;
        len += 1;
        if len == 4 {
            out.extend_from_slice(&decode_quad(quad));
            quad = [0; 4];
            len = 0;
        }
    }
    out.extend_from_slice(&decode_quad(quad)[..len.div_ceil(2)]);
    Ok(out)
}

/// Read a seam reply.
pub fn reply(json: &str) -> Result<SeamReply, String> {
    let mut c = Cursor {
        src: json,
        s: json.as_bytes(),
        at: 0,
    };
    let mut out = SeamReply::default();
    c.eat(b'{')?;
    if c.peek() == Some(b'}') {
        return Ok(out);
    }
    loop {
        let key = c.string()?;
        c.eat(b':')?;
        match key.as_ref() {
            "lists" => out.lists = c.strings(|s| base64_decode(&s))?,
            "notes" => out.notes = c.strings(|s| Ok(s.into_owned()))?,
            "frame" => out.frame = c.word("true") || !c.word("false"),
            "error" => {
                out.error = if c.word("null") {
                    None
                } else {
                    Some(c.string()?.into_owned())
                }
            }
            other => return Err(format!("seam reply: unknown field `{other}`")),
        }
        match c.peek() {
            Some(b',') => c.at += 1,
            Some(b'}') => return Ok(out),
            _ => return Err("seam reply: bad object".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_blocks_keep_the_tail_and_report_the_first_bad_byte() {
        for input in [
            "YWJjZGVmZ2hpamtsbW5vcA==",
            "YWJjZGVmZ2hpamtsbW5vcA",
            "YWJj=ZGVmZ2hpamtsbW5vcA==",
        ] {
            assert_eq!(base64_decode(input).unwrap(), b"abcdefghijklmnop");
        }
        for input in ["YWJjZGVmZ2hpamt!bW5vcA==", "YWJjZGVmZ2hpamts!W5vcA=="] {
            assert_eq!(base64_decode(input).unwrap_err(), "base64: `!`");
        }
    }

    #[test]
    fn a_reply_reads_back() {
        let r = reply(
            r#"{"lists":["RUMyRAEAAAA="],"frame":true,"error":"TypeError: \"x\" é é","notes":[]}"#,
        )
        .unwrap();
        assert_eq!(r.lists, vec![b"EC2D\x01\0\0\0".to_vec()]);
        assert!(r.frame);
        assert_eq!(r.error.as_deref(), Some("TypeError: \"x\" é é"));
        assert_eq!(
            reply(r#"{"lists":[],"frame":false,"error":null,"notes":["n"]}"#)
                .unwrap()
                .notes,
            ["n"]
        );
        assert_eq!(base64_decode("YWI").unwrap(), b"ab");
    }

    #[test]
    fn a_lone_high_surrogate_is_not_paired_with_the_escape_after_it() {
        let error = |s: &str| {
            reply(&format!(
                r#"{{"lists":[],"frame":false,"error":"{s}","notes":[]}}"#
            ))
            .unwrap()
            .error
            .unwrap()
        };
        assert_eq!(error(r"😀"), "\u{1f600}");
        assert_eq!(error(r"\ud83d\ud83d"), "\u{fffd}\u{fffd}");
        assert_eq!(error(r"\ud83d\u0001 tail"), "\u{fffd}\u{1} tail");
        assert_eq!(error(r"\ud83dA"), "\u{fffd}A");
    }
}
