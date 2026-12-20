//! Shared defense-in-depth secret redactor, high-entropy scanner, and `reproUrl` sanitizer
//! for `exact feedback` (conforms to `feedback_redaction.json`).

use std::borrow::Cow;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedactReport {
    pub redacted: String,
    pub secret_matches: usize,
    pub high_entropy_hits: usize,
}

pub fn redact_text(input: &str) -> RedactReport {
    let (mut s, mut secret_matches) = redact_private_pem_blocks(input);

    for pass in [
        redact_auth_headers,
        redact_url_userinfo,
        redact_cli_secret_flags,
        redact_kv_secrets,
        redact_known_tokens,
    ] {
        if let (Cow::Owned(next), n) = pass(&s) {
            s = Cow::Owned(next);
            secret_matches += n;
        }
    }

    let high_entropy_hits = count_high_entropy_tokens(&s);
    RedactReport {
        redacted: s.into_owned(),
        secret_matches,
        high_entropy_hits,
    }
}

pub fn sanitize_repro_url(raw: &str) -> Option<String> {
    let rest = raw.trim().strip_prefix("https://")?;
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return None;
    }
    let base = rest.split(['?', '#']).next()?.trim_end_matches('/');
    let (auth, path) = base.find('/').map_or((base, ""), |i| base.split_at(i));
    let host = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    (!base.is_empty() && !host.is_empty() && host.contains('.'))
        .then(|| format!("https://{host}{path}"))
}

struct Redactor<'a> {
    input: &'a str,
    out: Option<String>,
    emitted: usize,
    matches: usize,
}

impl<'a> Redactor<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            out: None,
            emitted: 0,
            matches: 0,
        }
    }
    fn replace(&mut self, start: usize, end: usize, with: &str) {
        let buf = self
            .out
            .get_or_insert_with(|| String::with_capacity(self.input.len()));
        buf.push_str(&self.input[self.emitted..start]);
        buf.push_str(with);
        self.emitted = end;
        self.matches += 1;
    }
    fn finish(self) -> (Cow<'a, str>, usize) {
        match self.out {
            Some(mut buf) => {
                buf.push_str(&self.input[self.emitted..]);
                (Cow::Owned(buf), self.matches)
            }
            None => (Cow::Borrowed(self.input), 0),
        }
    }
}

fn scan_value_with_quote(
    bytes: &[u8],
    mut j: usize,
    quote: Option<u8>,
    stop: &[u8],
    stop_cr: bool,
) -> (usize, usize) {
    let start = j;
    while j < bytes.len() {
        let b = bytes[j];
        let done = match quote {
            Some(q) => b == q || b == b'\n' || (stop_cr && b == b'\r'),
            None => b.is_ascii_whitespace() || stop.contains(&b),
        };
        if done {
            break;
        }
        j += 1;
    }
    (start, j)
}

fn scan_value(bytes: &[u8], mut j: usize, stop: &[u8], stop_cr: bool) -> (usize, usize) {
    let quote = bytes.get(j).copied().filter(|&b| b == b'"' || b == b'\'');
    if quote.is_some() {
        j += 1;
    }
    scan_value_with_quote(bytes, j, quote, stop, stop_cr)
}

#[inline]
fn starts_with_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    haystack.len() >= needle_lower.len()
        && haystack[..needle_lower.len()].eq_ignore_ascii_case(needle_lower)
}

fn find_ascii_ci(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    let end = haystack.len().checked_sub(needle.len())?;
    let (lo, hi) = (needle[0], needle[0].to_ascii_uppercase());
    (from..=end).find(|&i| {
        (haystack[i] == lo || haystack[i] == hi)
            && haystack[i..i + needle.len()].eq_ignore_ascii_case(needle)
    })
}

fn is_private_pem_label(label: &str) -> bool {
    [b"private key".as_slice(), b"rsa private", b"ec private"]
        .into_iter()
        .any(|p| find_ascii_ci(label.as_bytes(), 0, p).is_some())
}

fn find_pem_tag<'a>(input: &'a str, from: usize, prefix: &str) -> Option<(usize, &'a str, usize)> {
    input[from..].match_indices(prefix).find_map(|(offset, _)| {
        let start = from + offset;
        let after = start + prefix.len();
        let line = input[after..].split(['\n', '\r']).next()?;
        let (label, _) = line.split_once("-----")?;
        Some((start, label, after + label.len() + 5))
    })
}

fn redact_private_pem_blocks(input: &str) -> (Cow<'_, str>, usize) {
    if !input.contains("-----BEGIN ") {
        return (Cow::Borrowed(input), 0);
    }
    let (mut r, mut cursor) = (Redactor::new(input), 0usize);
    while let Some((start, label, header_end)) = find_pem_tag(input, cursor, "-----BEGIN ") {
        if !is_private_pem_label(label) {
            cursor = header_end;
            continue;
        }
        let exact_end = format!("-----END {label}-----");
        if let Some(end_rel) = input[header_end..].find(&exact_end) {
            cursor = header_end + end_rel + exact_end.len();
        } else {
            let mut search = header_end;
            cursor = input.len();
            while let Some((_, end_label, next)) = find_pem_tag(input, search, "-----END ") {
                search = next;
                if is_private_pem_label(end_label) {
                    cursor = next;
                    break;
                }
            }
        }
        r.replace(start, cursor, "[redacted]");
    }
    r.finish()
}

fn redact_auth_headers(input: &str) -> (Cow<'_, str>, usize) {
    const AUTH: &[u8] = b"authorization";
    let bytes = input.as_bytes();
    let mut r = Redactor::new(input);
    let mut pos = 0usize;
    while let Some(i) = find_ascii_ci(bytes, pos, AUTH) {
        let mut j = i + AUTH.len();
        if bytes.get(j).is_some_and(|&b| b == b'"' || b == b'\'') {
            j += 1;
        }
        while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
            j += 1;
        }
        if bytes.get(j).is_some_and(|&b| b == b':' || b == b'=') {
            j += 1;
            while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                j += 1;
            }
            let quote = bytes.get(j).copied().filter(|&b| b == b'"' || b == b'\'');
            if quote.is_some() {
                j += 1;
            }
            if let Some(len) = [b"bearer ".as_slice(), b"basic ", b"token "]
                .into_iter()
                .find_map(|s| starts_with_ascii_ci(&bytes[j..], s).then_some(s.len()))
            {
                let mut vs = j + len;
                while bytes.get(vs) == Some(&b' ') {
                    vs += 1;
                }
                let (_, ve) = scan_value_with_quote(bytes, vs, quote, b"\"',})", true);
                if ve > vs && &input[vs..ve] != "[redacted]" {
                    r.replace(vs, ve, "[redacted]");
                    pos = ve;
                    continue;
                }
            }
        }
        pos = i + 1;
    }
    r.finish()
}

fn redact_url_userinfo(input: &str) -> (Cow<'_, str>, usize) {
    if !input.contains("://") {
        return (Cow::Borrowed(input), 0);
    }
    let mut r = Redactor::new(input);
    let mut i = 0usize;
    while let Some(rel) = input[i..].find("://") {
        let scheme_end = i + rel + 3;
        let rest = &input[scheme_end..];
        let auth_end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | ')'))
            .unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        if let Some(at_pos) = authority.rfind('@') {
            let userinfo = &authority[..at_pos];
            if !userinfo.is_empty() && userinfo != "[redacted]" {
                r.replace(scheme_end, scheme_end + at_pos, "[redacted]");
                i = scheme_end + auth_end;
                continue;
            }
        }
        i = scheme_end;
    }
    r.finish()
}

fn redact_cli_secret_flags(input: &str) -> (Cow<'_, str>, usize) {
    const FLAGS: &[&[u8]] = &[
        b"--service-token",
        b"--auth-mail-token",
        b"--metrics-token",
        b"--studio-token",
        b"--dev-token",
        b"--worker-token",
        b"--api-key",
        b"--password",
        b"--secret",
        b"--token",
    ];
    let bytes = input.as_bytes();
    let mut r = Redactor::new(input);
    let mut pos = 0usize;
    while let Some(rel) = input[pos..].find("--") {
        let i = pos + rel;
        if let Some(flag) = FLAGS.iter().copied().find(|f| {
            starts_with_ascii_ci(&bytes[i..], f)
                && bytes
                    .get(i + f.len())
                    .is_some_and(|&b| b == b'=' || b.is_ascii_whitespace())
        }) {
            let mut j = i + flag.len();
            if bytes.get(j) == Some(&b'=') {
                j += 1;
            } else {
                while bytes.get(j).is_some_and(u8::is_ascii_whitespace) {
                    j += 1;
                }
            }
            let (vs, ve) = scan_value(bytes, j, b"\"'),;", false);
            if ve > vs && &input[vs..ve] != "[redacted]" {
                r.replace(vs, ve, "[redacted]");
                pos = ve;
                continue;
            }
        }
        pos = i + 1;
    }
    r.finish()
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_secret_key_name(key: &str) -> bool {
    let mut parts = key.rsplit(['_', '-']);
    let Some(last) = parts.next() else {
        return false;
    };
    ["apikey", "secret", "password", "passwd", "pwd", "token"]
        .into_iter()
        .any(|w| last.eq_ignore_ascii_case(w))
        || (last.eq_ignore_ascii_case("key")
            && parts.next().is_some_and(|p| {
                ["api", "private", "access"]
                    .into_iter()
                    .any(|w| p.eq_ignore_ascii_case(w))
            }))
}

fn is_ignored_kv_word(val: &str) -> bool {
    matches!(val.len(), 4..=8)
        && [
            "true", "false", "null", "none", "redacted", "required", "optional", "string",
        ]
        .into_iter()
        .any(|w| val.eq_ignore_ascii_case(w))
}

fn redact_kv_secrets(input: &str) -> (Cow<'_, str>, usize) {
    let bytes = input.as_bytes();
    let mut r = Redactor::new(input);
    let mut i = 0usize;
    while i < bytes.len() {
        if !is_ident_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let ks = i;
        while i < bytes.len() && is_ident_byte(bytes[i]) {
            i += 1;
        }
        if !is_secret_key_name(&input[ks..i]) {
            continue;
        }
        let mut j = i;
        if bytes.get(j).is_some_and(|&b| b == b'"' || b == b'\'') {
            j += 1;
        }
        while bytes.get(j).is_some_and(|&b| b == b' ' || b == b'\t') {
            j += 1;
        }
        if bytes.get(j).is_some_and(|&b| b == b'=' || b == b':') {
            j += 1;
            while bytes.get(j).is_some_and(|&b| b == b' ' || b == b'\t') {
                j += 1;
            }
            const STOP: &[u8] = b")]},;\"'";
            let (vs, mut ve) = scan_value(bytes, j, STOP, true);
            // Only the closing bracket of an existing mask belongs to the value.
            if &input[vs..ve] == "[redacted" && bytes.get(ve) == Some(&b']') {
                ve = scan_value_with_quote(bytes, ve + 1, None, STOP, true).1;
            }
            let val = &input[vs..ve];
            if val.len() >= 4 && val != "[redacted]" && !is_ignored_kv_word(val) {
                r.replace(vs, ve, "[redacted]");
                i = ve;
            }
        }
    }
    r.finish()
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn looks_like_known_secret_token(tok: &str) -> bool {
    if tok.starts_with("eyJ") {
        let mut p = tok.split('.');
        if let (Some(a), Some(b), Some(c), None) = (p.next(), p.next(), p.next(), p.next()) {
            if a.len() >= 10 && b.len() >= 10 && c.len() >= 8 {
                return true;
            }
        }
    }
    if (tok.starts_with("AKIA") || tok.starts_with("ASIA"))
        && tok.len() == 20
        && tok[4..]
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return true;
    }
    [
        (
            16,
            &[
                "sk_live_",
                "sk_test_",
                "pk_live_",
                "pk_test_",
                "sb6_live_",
                "sb6_svc_",
            ][..],
        ),
        (
            20,
            &[
                "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "sk-proj-", "sk-ant-", "xoxb-", "xoxp-",
                "xoxa-", "xoxr-", "npm_", "expo_",
            ][..],
        ),
        (24, &["github_pat_", "sk-"][..]),
    ]
    .iter()
    .any(|(min, ps)| tok.len() >= *min && ps.iter().any(|p| tok.starts_with(p)))
}

fn redact_known_tokens(input: &str) -> (Cow<'_, str>, usize) {
    let bytes = input.as_bytes();
    let mut r = Redactor::new(input);
    let mut i = 0usize;
    while i < bytes.len() {
        if is_token_char(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_token_char(bytes[i]) {
                i += 1;
            }
            let tok = input[start..i].trim_end_matches('.');
            if tok.len() >= 16 && looks_like_known_secret_token(tok) {
                r.replace(start, start + tok.len(), "[redacted]");
            }
        } else {
            i += 1;
        }
    }
    r.finish()
}

fn count_high_entropy_tokens(input: &str) -> usize {
    let is_he = |b: u8| b.is_ascii_alphanumeric() || b"_-+/".contains(&b);
    let cls = |b: u8| match b {
        b'A'..=b'Z' => 1u8,
        b'a'..=b'z' => 2,
        b'0'..=b'9' => 3,
        _ => 4,
    };
    let (bytes, mut count, mut i) = (input.as_bytes(), 0usize, 0usize);
    while i < bytes.len() {
        if !is_he(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_he(bytes[i]) {
            i += 1;
        }
        let tok = &input[start..i];
        if tok.len() >= 32
            && !tok.contains('/')
            && !tok.starts_with("SB6-")
            && !tok.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let tb = tok.as_bytes();
            if tb.iter().any(u8::is_ascii_uppercase)
                && tb.iter().any(u8::is_ascii_lowercase)
                && tb.iter().any(u8::is_ascii_digit)
            {
                let (mut seen, mut uniq, mut transitions) = ([false; 128], 0usize, 0usize);
                for (idx, &b) in tb.iter().enumerate() {
                    if (b as usize) < 128 && !std::mem::replace(&mut seen[b as usize], true) {
                        uniq += 1;
                    }
                    if idx > 0 && cls(tb[idx - 1]) != cls(b) {
                        transitions += 1;
                    }
                }
                count += usize::from(uniq >= 16 && transitions >= 6);
            }
        }
    }
    count
}

#[cfg(test)]
#[path = "redact_tests.rs"]
mod tests;
