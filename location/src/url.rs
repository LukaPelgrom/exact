#![forbid(unsafe_code)]
//! WHATWG-aligned path, query, and fragment canonicalizers shared across `location/` and `route/`.

use crate::model::refuse;
use crate::{Reason, Refusal};
use alloc::borrow::{Cow, ToOwned};
use alloc::{format, string::String, vec::Vec};

fn fragment_escape(b: u8) -> bool {
    !(0x21..=0x7e).contains(&b) || matches!(b, b'"' | b'<' | b'>' | b'`')
}

/// The browser's `pathname + search` for `https://x` plus an absolute path.
/// A missing leading slash is prefixed before parsing; fragments disappear,
/// and an empty query contributes no `?`.
pub fn canonical(location: &str) -> String {
    let path = location.strip_prefix('/').unwrap_or(location);
    path_query(&clean(path, false))
}

/// The browser's `hash` without its `#`: what follows the first `#`, with
/// the fragment percent-encode set applied (WHATWG URL: C0 controls, space,
/// `"`, `<`, `>`, `` ` `` and every non-ASCII byte); `""` when there is none.
pub fn fragment_of(location: &str) -> String {
    clean(location, true)
        .split_once('#')
        .map(|(_, fragment)| encode(fragment, fragment_escape))
        .unwrap_or_default()
}

/// Encode a raw fragment body (without leading `#`) using the WHATWG fragment
/// percent-encode set, matching [`fragment_of`] (keeps leading spaces after `#`,
/// trims trailing C0/space, and strips ASCII tabs/newlines).
pub fn encode_fragment(fragment: &str) -> String {
    encode(&clean(fragment, false), fragment_escape)
}

/// Derive a location from a host's incoming URL, its fragment kept. For
/// non-HTTP schemes the authority is the first path segment, so
/// `interview://post/42` is `/post/42`. A scheme without `//` uses
/// everything after `:` as that path without doubling a leading `/`.
pub fn location_of(href: &str) -> String {
    let input = clean(href, true);
    let location = match scheme(&input) {
        Some((name, after))
            if !name.eq_ignore_ascii_case("http") && !name.eq_ignore_ascii_case("https") =>
        {
            let rest = after.strip_prefix("//").unwrap_or(after);
            path_query(rest.strip_prefix('/').unwrap_or(rest))
        }
        Some((_, after)) => path_query(without_authority(after.trim_start_matches(['/', '\\']))),
        None => canonical(&input),
    };
    match fragment_of(&input) {
        fragment if fragment.is_empty() => location,
        fragment => format!("{location}#{fragment}"),
    }
}

/// A declared Web App Manifest protocol handler's in-app location. The
/// placeholder carries the original URL as data, including its fragment.
pub fn protocol_location_of(href: &str, protocol: &str, template: &str) -> Option<String> {
    let (name, _) = scheme(href)?;
    if !name.eq_ignore_ascii_case(protocol)
        || !template.starts_with('/')
        || template.starts_with("//")
        || template.contains('#')
    {
        return None;
    }
    let (before, after) = template.split_once("%s")?;
    if after.contains("%s") {
        return None;
    }
    Some(canonical(&format!(
        "{before}{}{after}",
        encode_uri_component(href)
    )))
}

/// JavaScript's `encodeURIComponent` for a Rust string.
pub fn encode_uri_component(value: &str) -> String {
    encode(value, component_escape)
}

fn component_escape(b: u8) -> bool {
    !b.is_ascii_alphanumeric() && !b"-_.!~*'()".contains(&b)
}

/// A web path's comparison key uses the same spelling as the route index's
/// finite domains. Only a raw colon in a pattern introduces a capture.
pub fn web_path_key(path: &str, pattern: bool) -> Option<Cow<'_, str>> {
    let body = path.strip_prefix('/')?;
    let plain = |s: &str| pattern && s.starts_with(':') || crate::plain_literal(s);
    if body.is_empty() || body.split('/').all(plain) {
        return Some(Cow::Borrowed(path));
    }
    let mut key = String::with_capacity(path.len());
    for part in body.split('/') {
        key.push('/');
        if plain(part) {
            key.push_str(part);
            continue;
        }
        let escaped = encode(part, path_escape);
        let text = crate::codec::unescape_cow(&escaped).ok()?;
        if matches!(text.as_ref(), "" | "." | "..") || text.contains(['/', '\\', '\0']) {
            return None;
        }
        encode_into(&mut key, &text, component_escape);
    }
    Some(Cow::Owned(key))
}

/// Encode a route parameter that survives standard URL canonicalization.
pub fn encode_route_segment(value: &str) -> Result<String, Refusal> {
    if matches!(value, "" | "." | "..") {
        return Err(refuse(
            Reason::Type,
            "path segment",
            "a path parameter cannot be empty, `.` or `..`",
        ));
    }
    Ok(encode_uri_component(value))
}

/// The `id` a fragment names when percent-decoded as UTF-8; `None` for invalid UTF-8.
pub fn fragment_id(fragment: &str) -> Option<String> {
    String::from_utf8(decode_bytes(fragment, false)).ok()
}

/// Lossy percent-decoder (`plus = true` decodes `+` as space).
pub fn decode_url(input: &str, plus: bool) -> String {
    if !input.contains('%') && (!plus || !input.contains('+')) {
        return input.to_owned();
    }
    String::from_utf8_lossy(&decode_bytes(input, plus)).into_owned()
}

/// `URLSearchParams.get` on a URL string: first occurrence, form-decoded, `""` when absent.
pub fn search_param_url(url: &str, name: &str) -> String {
    let base = url.split('#').next().unwrap_or("");
    let Some((_, query)) = base.split_once('?') else {
        return String::new();
    };
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let matched = if key.contains(['%', '+']) {
            decode_url(key, true) == name
        } else {
            key == name
        };
        if matched {
            return decode_url(value, true);
        }
    }
    String::new()
}

fn clean(input: &str, trim_start: bool) -> Cow<'_, str> {
    let trimmed = if trim_start {
        input.trim_matches(|c: char| c <= ' ')
    } else {
        input.trim_end_matches(|c: char| c <= ' ')
    };
    if trimmed.contains(['\t', '\n', '\r']) {
        Cow::Owned(trimmed.replace(['\t', '\n', '\r'], ""))
    } else {
        Cow::Borrowed(trimmed)
    }
}

fn scheme(input: &str) -> Option<(&str, &str)> {
    let (name, rest) = input.split_once(':')?;
    let mut bytes = name.bytes();
    if !bytes.next()?.is_ascii_alphabetic()
        || !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    Some((name, rest))
}

fn without_authority(input: &str) -> &str {
    let end = input.find(['/', '\\', '?', '#']).unwrap_or(input.len());
    let rest = &input[end..];
    rest.strip_prefix(['/', '\\']).unwrap_or(rest)
}

fn path_escape(b: u8) -> bool {
    fragment_escape(b) || matches!(b, b'#' | b'?' | b'^' | b'{' | b'}' | b'|')
}

fn query_escape(b: u8) -> bool {
    !(0x21..=0x7e).contains(&b) || matches!(b, b'"' | b'#' | b'<' | b'>' | b'\'')
}

fn needs_segments(path: &str) -> bool {
    path.contains('\\') || (path.contains(['.', '%']) && path.split('/').any(|s| dot_kind(s) != 0))
}

/// Whether the path and query already have the spelling produced by [canonical].
pub fn is_canonical(url: &str) -> bool {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    path.starts_with('/')
        && !path.bytes().any(path_escape)
        && !needs_segments(path)
        && (path.len() == url.len() || !query.is_empty())
        && !query.bytes().any(query_escape)
}

fn path_query(input: &str) -> String {
    let input = input.split('#').next().unwrap_or("");
    let (path, query) = input.split_once('?').unwrap_or((input, ""));
    let mut out = String::with_capacity(input.len() + 1);
    if needs_segments(path) {
        // The output holds the segment stack. A final dot leaves a trailing slash.
        let mut segments = path.split(['/', '\\']).peekable();
        while let Some(seg) = segments.next() {
            let dot = dot_kind(seg);
            if dot == 2 {
                out.truncate(out.rfind('/').unwrap_or(0));
            }
            if dot == 0 || segments.peek().is_none() {
                out.push('/');
            }
            if dot == 0 {
                encode_into(&mut out, seg, path_escape);
            }
        }
    } else {
        out.push('/');
        encode_into(&mut out, path, path_escape);
    }
    if !query.is_empty() {
        out.push('?');
        encode_into(&mut out, query, query_escape);
    }
    out
}

fn dot_kind(s: &str) -> u8 {
    let mut bytes = s.as_bytes();
    for dots in 1..=2 {
        bytes = match bytes {
            [b'.', rest @ ..] | [b'%', b'2', b'e' | b'E', rest @ ..] => rest,
            _ => return 0,
        };
        if bytes.is_empty() {
            return dots;
        }
    }
    0
}

fn encode_into(out: &mut String, input: &str, escape: impl Fn(u8) -> bool) {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut kept = 0;
    for (i, b) in input.bytes().enumerate() {
        if escape(b) {
            if kept < i {
                out.push_str(&input[kept..i]);
            }
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
            kept = i + 1;
        }
    }
    if kept < input.len() {
        out.push_str(&input[kept..]);
    }
}

fn encode(input: &str, escape: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(input.len());
    encode_into(&mut out, input, escape);
    out
}

fn decode_bytes(input: &str, plus: bool) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16).map(|n| n as u8);
    let mut out = Vec::with_capacity(input.len());
    let mut bytes = input.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut look = bytes.clone();
            if let Some(value) = look
                .next()
                .and_then(hex)
                .zip(look.next().and_then(hex))
                .map(|(a, b)| a * 16 + b)
            {
                bytes = look;
                out.push(value);
                continue;
            }
        }
        out.push(if plus && b == b'+' { b' ' } else { b });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_param_url_ignores_query_markers_inside_fragment() {
        assert_eq!(search_param_url("/doc#tab?sort=recent", "sort"), "");
        assert_eq!(
            search_param_url("/doc?sort=asc#tab?sort=recent", "sort"),
            "asc"
        );
        assert_eq!(search_param_url("/doc?sort=asc#tab?other=1", "other"), "");
        assert_eq!(search_param_url("/doc?#tab?sort=recent", "sort"), "");
        assert_eq!(search_param_url("/doc?#sort=recent", "sort"), "");
        assert_eq!(
            search_param_url("/doc?a=1&b=hello+world#sec?c=3", "b"),
            "hello world"
        );
    }

    #[test]
    fn location_of_custom_scheme_does_not_double_leading_slash() {
        assert_eq!(location_of("myapp:/posts/42"), "/posts/42");
        assert_eq!(location_of("myapp:///posts/42"), "/posts/42");
        assert_eq!(location_of("myapp://posts/42"), "/posts/42");
        assert_eq!(location_of("file:///tmp/x"), "/tmp/x");
        assert_eq!(location_of("myapp:/posts/42?a=1#h"), "/posts/42?a=1#h");
    }
}
