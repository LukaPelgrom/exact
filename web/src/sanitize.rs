//! Single web escaper and cross-host URL-scheme admission re-export (LLP 1191 D2.4).
//!
//! Delegates URL-scheme admission to `contract_types::url` (the shared cross-host
//! admission table) and guards static HTML/SVG/script/style raw-text sinks plus
//! live emitted `routeHref`, `$href`, and `$image` updaters from one module.

pub use contract_types::url::{
    admit_url_scheme, allowed_schemes, allowed_schemes_pattern, runtime_safe_href_js, UrlRefusal,
    UrlSink, RASTER_DATA_IMAGE_PATTERN,
};

/// Find the end of an HTML or SVG tag, skipping quoted attribute values.
pub(crate) fn tag_end(tag: &str) -> Option<usize> {
    let mut bytes = tag.bytes().enumerate();
    while let Some((index, b)) = bytes.next() {
        match b {
            b'>' => return Some(index),
            b'"' | b'\'' => {
                bytes.find(|&(_, c)| c == b)?;
            }
            _ => {}
        }
    }
    None
}

/// Escapes inline `<script>` data safely against `</script>`, `<script`, `<!--`, `-->`,
/// and JavaScript line terminators (`\u{2028}`, `\u{2029}`).
pub fn escape_inline_script(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut start = 0;
    for (i, ch) in raw.char_indices() {
        let escaped = match ch {
            '<' => "\\u003c",
            '>' if raw[..i].ends_with("--") => "\\u003e",
            '\u{2028}' => "\\u2028",
            '\u{2029}' => "\\u2029",
            _ => continue,
        };
        out.push_str(&raw[start..i]);
        out.push_str(escaped);
        start = i + ch.len_utf8();
    }
    out.push_str(&raw[start..]);
    out
}

/// Escapes HTML raw-text terminators inside `<style>` (`</style`, `<!--`)
/// without mutating valid CSS syntax such as child combinators (`div > p`).
pub fn escape_inline_style(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut start = 0;
    for (i, _) in raw.match_indices('<') {
        let tail = &raw[i..];
        let (len, escaped) = if tail
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("</style"))
        {
            (7, "<\\2f style")
        } else if tail.starts_with("<!--") {
            (4, "\\3c !--")
        } else {
            continue;
        };
        out.push_str(&raw[start..i]);
        out.push_str(escaped);
        start = i + len;
    }
    out.push_str(&raw[start..]);
    out
}

/// Emits the live `$image` guard from the shared cross-host scheme table and `custom` schemes.
pub fn image_runtime_js(custom: &[&str]) -> String {
    let schemes = allowed_schemes_pattern(UrlSink::ImageSrc, custom);
    let data = RASTER_DATA_IMAGE_PATTERN;
    format!(
        r#"function $image(s){{if(typeof s!='string'||/\p{{Cc}}|^ *[/\\]{{2}}/u.test(s)||/^ *[^/?#\\:]*:/.test(s)&&!/^ *(?:(?:{schemes}):|{data})/i.test(s))throw Error('imageSource needs http, https or a relative browser URL');return s;}}"#
    )
}

/// Emits the live `$media` guard from the shared cross-host scheme table and `custom` schemes.
pub fn media_runtime_js(custom: &[&str]) -> String {
    let schemes = allowed_schemes_pattern(UrlSink::MediaSrc, custom);
    format!(
        r#"function $media(s){{if(typeof s!='string'||/\p{{Cc}}|^ *[/\\]{{2}}/u.test(s)||/^ *[^/?#\\:]*:/.test(s)&&!/^ *(?:{schemes}):/i.test(s))throw Error('media src needs http, https or a relative browser URL');return s;}}"#
    )
}

/// Emits the live `$href` guard from the shared cross-host scheme table.
pub fn href_runtime_js(declared_custom_schemes: &[&str]) -> String {
    let schemes = allowed_schemes_pattern(UrlSink::Href, declared_custom_schemes);
    format!(
        r#"function $href(s){{if(typeof s!='string'||/\p{{Cc}}|^ *[/\\]{{2}}/u.test(s)||/^ *[^/?#\\:]*:/.test(s)&&!/^ *(?:{schemes}):/i.test(s))throw Error('href needs http, https, mailto, tel or a relative browser URL');return s;}}"#
    )
}

/// Emits the live `routeHref` guard from the shared cross-host scheme table.
pub fn route_href_runtime_js(declared_custom_schemes: &[&str]) -> String {
    let schemes = allowed_schemes_pattern(UrlSink::Href, declared_custom_schemes);
    format!(
        r#"function routeHref(r){{if(typeof r!='string'||/\p{{Cc}}/u.test(r)||(r=r.replace(/^ +| +$/g,''),/^[/\\]{{2}}|^(?!(?:{schemes}):)[^/?#\\:]*:/i.test(r)))throw Error('Unsafe href');return /^[/\\]/.test(r)?routeURL(r.replace(/^[^?]*/,p=>p.replace(/\\/g,'/'))).url:r;}}"#
    )
}

/// Wraps a `routeHref` helper to preserve URL fragments while guarding the base URL and `\p{Cc}`.
pub(crate) fn wrap_fragment_href(source: &str) -> Result<String, String> {
    let base = crate::active::events::replace_once(
        source,
        "function routeHref(",
        "function routeHrefBase(",
    )?;
    Ok(format!(
        r#"{base}function routeHref(r){{let i;if(typeof r!=='string'||/\p{{Cc}}/u.test(r)||(i=r.indexOf('#'))<=0)return routeHrefBase(r);return routeHrefBase(r.slice(0,i))+r.slice(i);}}"#
    ))
}

/// Emits the fragment-preserving `routeHref` wrapper over `route_href_runtime_js`.
pub fn fragment_href_runtime_js(declared_custom_schemes: &[&str]) -> String {
    wrap_fragment_href(&route_href_runtime_js(declared_custom_schemes))
        .expect("route_href_runtime_js defines function routeHref(")
}

#[cfg(test)]
#[path = "sanitize_tests.rs"]
mod tests;

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
