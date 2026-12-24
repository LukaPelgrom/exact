use crate::model::{parts, refuse};
use crate::*;
use alloc::{
    borrow::{Cow, ToOwned},
    collections::BTreeMap,
    format,
    string::String,
    vec::Vec,
};

/// Transport hooks keep alternative spellings in test-only modules.
pub trait Spelling {
    fn name(&self) -> &'static str;
    fn extra_forms(&self) -> usize;
    #[doc(hidden)]
    fn write(&self, table: &Routes, wire: Wire) -> Result<String, Refusal>;
    #[doc(hidden)]
    fn read(&self, table: &Routes, url: &str) -> Result<Wire, Refusal>;

    fn encode(&self, table: &Routes, value: &Location) -> Result<String, Refusal> {
        table.validate(value)?;
        encode_at(self, table, value)
    }
    fn parse(&self, table: &Routes, url: &str) -> Result<Location, Refusal> {
        let value = parse_at(self, table, url, 0, &mut 0)?;
        table.validate(&value)?;
        Ok(value)
    }
}

#[doc(hidden)]
#[derive(Default)]
pub struct Wire {
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub context: Option<String>,
    pub outlets: BTreeMap<String, String>,
}

/// The chosen spelling: ordinary path plus typed query parameters.
pub struct Query;
impl Spelling for Query {
    fn name(&self) -> &'static str {
        "query"
    }
    fn extra_forms(&self) -> usize {
        0
    }
    fn write(&self, _table: &Routes, mut w: Wire) -> Result<String, Refusal> {
        if let Some(context) = w.context {
            w.query.insert("_context".into(), context);
        }
        for (name, location) in w.outlets {
            w.query.insert(format!("_outlet.{name}"), location);
        }
        Ok(join_query(&w.path, w.query))
    }
    fn read(&self, _table: &Routes, url: &str) -> Result<Wire, Refusal> {
        let (path, mut query) = split_query(url)?;
        let context = query.remove("_context");
        let mut outlets = BTreeMap::new();
        for (key, value) in query.extract_if(.., |k, _| k.starts_with("_outlet.")) {
            let name = &key[8..];
            if !crate::model::identifier(name) {
                return Err(refuse(Reason::Syntax, key, "use a declared outlet name"));
            }
            outlets.insert(name.to_owned(), value);
        }
        Ok(Wire {
            path,
            query,
            context,
            outlets,
        })
    }
    fn encode(&self, table: &Routes, value: &Location) -> Result<String, Refusal> {
        table.validate(value)?;
        if value.context.is_some() || !value.outlets.is_empty() {
            return encode_at(self, table, value);
        }
        encode_flat(table, &value.destination)
    }
    fn parse(&self, table: &Routes, url: &str) -> Result<Location, Refusal> {
        let (path, pairs) = split_query_pairs(url, |_| true)?;
        let value = if pairs
            .iter()
            .any(|(k, _)| k == "_context" || k.starts_with("_outlet."))
        {
            parse_at(self, table, url, 0, &mut 0)?
        } else {
            let destination = decode_destination_cow(table, path, pairs)?;
            Location {
                destination,
                context: None,
                outlets: BTreeMap::new(),
                fragment: None,
            }
        };
        table.validate(&value)?;
        Ok(value)
    }
}

fn push_query(
    pattern: &str,
    params: &BTreeMap<String, Parameter>,
    out: &mut String,
    buf: &mut [u8; 24],
) {
    let mut sep = '?';
    for (k, v) in params {
        if !parts(pattern).any(|p| p.strip_prefix(':') == Some(k.as_str())) {
            out.push(sep);
            sep = '&';
            push_escaped(k, out);
            out.push('=');
            push_escaped(v.as_str(buf), out);
        }
    }
}

fn encode_flat(table: &Routes, d: &Destination) -> Result<String, Refusal> {
    let row = table.row(d.route())?;
    let (mut out, mut buf) = (String::with_capacity(row.pattern.len() + 24), [0u8; 24]);
    let n = push_encoded_path(row, d, &mut out, &mut buf)?;
    if d.params.len() > n {
        push_query(row.pattern, &d.params, &mut out, &mut buf);
    }
    Ok(out)
}

fn push_encoded_path(
    row: &Route<'_>,
    d: &Destination,
    out: &mut String,
    buf: &mut [u8; 24],
) -> Result<usize, Refusal> {
    let (mut path_params, start) = (0usize, out.len());
    for part in parts(row.pattern) {
        out.push('/');
        if let Some(name) = part.strip_prefix(':') {
            let value = d
                .params
                .get(name)
                .ok_or_else(|| refuse(Reason::Missing, name, "supply the path parameter"))?;
            match value {
                Parameter::Text(s) | Parameter::Enum(s) => push_escaped(s, out),
                other => out.push_str(other.as_str(buf)),
            }
            path_params += 1;
        } else {
            out.push_str(part);
        }
    }
    if out.len() == start {
        out.push('/');
    }
    Ok(path_params)
}

type Pairs<'a> = BTreeMap<Cow<'a, str>, Cow<'a, str>>;

fn split_query_pairs<'u>(
    url: &'u str,
    keep: impl Fn(Option<&str>) -> bool,
) -> Result<(&'u str, Pairs<'u>), Refusal> {
    if url.contains('#') {
        return Err(refuse(
            Reason::Syntax,
            "fragment",
            "this trial accepts path and typed query only",
        ));
    }
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let mut out = Pairs::new();
    for pair in query.split('&').filter(|_| !query.is_empty()) {
        let split = pair.split_once('=');
        let key = unescape_cow(split.map_or(pair, |(k, _)| k));
        if !keep(key.as_deref().ok()) {
            continue;
        }
        let (_, raw_v) = split.ok_or_else(|| {
            refuse(
                Reason::Syntax,
                pair,
                "write each query parameter as name=value",
            )
        })?;
        let (key, val) = (key?, unescape_cow(raw_v)?);
        if out.contains_key(&key) {
            return Err(refuse(
                Reason::Duplicate,
                key.into_owned(),
                "supply each parameter exactly once",
            ));
        }
        out.insert(key, val);
    }
    Ok((path, out))
}

fn bad_path() -> Refusal {
    refuse(
        Reason::Syntax,
        "path",
        "use an origin-relative path without a fragment or backslash",
    )
}

pub(crate) fn encode_destination(
    table: &Routes,
    d: &Destination,
) -> Result<(String, BTreeMap<String, String>), Refusal> {
    let row = table.row(d.route())?;
    let (mut path, mut buf) = (String::with_capacity(row.pattern.len() + 16), [0u8; 24]);
    let n = push_encoded_path(row, d, &mut path, &mut buf)?;
    let query = if d.params.len() > n {
        d.params
            .iter()
            .filter(|(k, _)| !parts(row.pattern).any(|p| p.strip_prefix(':') == Some(k.as_str())))
            .map(|(k, v)| (k.clone(), v.as_str(&mut buf).to_owned()))
            .collect()
    } else {
        BTreeMap::new()
    };
    Ok((path, query))
}

fn encode_at<S: Spelling + ?Sized>(
    codec: &S,
    table: &Routes,
    value: &Location,
) -> Result<String, Refusal> {
    let (path, query) = encode_destination(table, &value.destination)?;
    let context = value
        .context
        .as_ref()
        .map(|c| encode_flat(table, c))
        .transpose()?;
    let outlets = value
        .outlets
        .iter()
        .map(|(name, child)| Ok((name.clone(), encode_at(codec, table, child)?)))
        .collect::<Result<_, Refusal>>()?;
    codec.write(
        table,
        Wire {
            path,
            query,
            context,
            outlets,
        },
    )
}
fn parse_at<S: Spelling + ?Sized>(
    codec: &S,
    table: &Routes,
    url: &str,
    depth: usize,
    count: &mut usize,
) -> Result<Location, Refusal> {
    *count += 1;
    if depth >= MAX_DEPTH || *count > MAX_NODES {
        return Err(refuse(
            Reason::Limit,
            "location tree",
            "reduce nesting below 8 levels and size to 64 destinations",
        ));
    }
    let w = codec.read(table, url)?;
    let destination = decode_destination(table, &w.path, w.query)?;
    let mut context = w
        .context
        .map(|c| {
            *count += 1;
            let (path, pairs) = split_query_pairs(&c, |_| true)?;
            decode_destination_cow(table, path, pairs)
        })
        .transpose()?;
    let row = table.row(destination.route())?;
    if context
        .as_ref()
        .is_some_and(|c| Some(c.route()) == row.default_context && c.params.is_empty())
    {
        context = None;
    }
    let outlets = w
        .outlets
        .into_iter()
        .map(|(name, child)| Ok((name, parse_at(codec, table, &child, depth + 1, count)?)))
        .collect::<Result<_, Refusal>>()?;
    Ok(Location {
        destination,
        context,
        outlets,
        fragment: None,
    })
}

pub(crate) fn parse_kind_borrowed(
    kind: Kind<'_>,
    text: &str,
) -> Result<Option<Parameter>, &'static str> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let pos = |s: &str| !s.starts_with('0') && digits(s);
    match kind {
        Kind::Text => Ok(None),
        Kind::Uint => match text.parse::<u64>() {
            Ok(n) if digits(text) => Ok(Some(Parameter::Uint(n))),
            _ => Err("use an unsigned 64-bit decimal integer"),
        },
        Kind::SafeUint => match text.parse::<u64>() {
            Ok(n) if n <= SAFE_INT_MAX && (text == "0" || pos(text)) => {
                Ok(Some(Parameter::SafeUint(n)))
            }
            _ => Err("use an exact binary64 unsigned integer (0..=9007199254740991)"),
        },
        Kind::SafeInt => {
            let d = text.strip_prefix('-').unwrap_or(text);
            match text.parse::<i64>() {
                Ok(n)
                    if n.unsigned_abs() <= SAFE_INT_MAX
                        && (text == "0" || (text != "-0" && pos(d))) =>
                {
                    Ok(Some(Parameter::SafeInt(n)))
                }
                _ => Err(
                    "use an exact binary64 signed integer (-9007199254740991..=9007199254740991)",
                ),
            }
        }
        Kind::Bool => match text {
            "true" => Ok(Some(Parameter::Bool(true))),
            "false" => Ok(Some(Parameter::Bool(false))),
            _ => Err("use true or false"),
        },
        Kind::Enum(v) if v.contains(&text) => Ok(None),
        Kind::Enum(_) => Err("use one of the declared enum values"),
    }
}
fn decode_destination_cow<'a>(
    table: &Routes<'a>,
    path: &'a str,
    mut query: Pairs<'a>,
) -> Result<Destination, Refusal> {
    if !path.starts_with('/') || path.starts_with("//") || path.contains(['?', '#', '\\']) {
        return Err(bad_path());
    }
    let segs: Vec<Cow<'_, str>> = parts(path).map(unescape_cow).collect::<Result<_, _>>()?;
    let row = table
        .path_row_slices(&segs)
        .ok_or_else(|| refuse(Reason::UnknownRoute, path, "open a URL the app declares"))?;
    // Report collisions before type errors, then validate in decoded key order.
    for (part, seg) in parts(row.pattern).zip(segs) {
        if let Some(name) = part.strip_prefix(':') {
            if query.insert(Cow::Borrowed(name), seg).is_some() {
                return Err(refuse(
                    Reason::Duplicate,
                    name,
                    "put a path parameter only in the path",
                ));
            }
        }
    }
    let mut params = BTreeMap::new();
    for (name, text) in query {
        let Some(p) = row.params.iter().find(|p| p.name == name) else {
            return Err(refuse(
                Reason::UnknownParameter,
                name.into_owned(),
                "use a parameter declared on this destination",
            ));
        };
        let value = match parse_kind_borrowed(p.kind, &text) {
            Ok(Some(v)) => v,
            Ok(None) if p.kind == Kind::Text => Parameter::Text(text.into_owned()),
            Ok(None) => Parameter::Enum(text.into_owned()),
            Err(fix) => return Err(refuse(Reason::Type, name.into_owned(), fix)),
        };
        params.insert(name.into_owned(), value);
    }
    table.destination(row.name, params)
}
pub(crate) fn decode_destination(
    table: &Routes,
    path: &str,
    query: BTreeMap<String, String>,
) -> Result<Destination, Refusal> {
    decode_destination_cow(
        table,
        path,
        query
            .into_iter()
            .map(|(k, v)| (Cow::Owned(k), Cow::Owned(v)))
            .collect(),
    )
}

pub(crate) fn join_query(path: &str, query: BTreeMap<String, String>) -> String {
    if query.is_empty() {
        return path.to_owned();
    }
    let extra: usize = query.iter().map(|(k, v)| k.len() + v.len() + 2).sum();
    let mut result = String::with_capacity(path.len() + extra);
    result.push_str(path);
    for (i, (k, v)) in query.into_iter().enumerate() {
        result.push(if i == 0 { '?' } else { '&' });
        push_escaped(&k, &mut result);
        result.push('=');
        push_escaped(&v, &mut result);
    }
    result
}
fn own_pairs(pairs: Pairs<'_>) -> BTreeMap<String, String> {
    pairs
        .into_iter()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}
/// Decode every pair, including external parameters that a redirect forwards.
pub fn split_query(url: &str) -> Result<(String, BTreeMap<String, String>), Refusal> {
    let (p, pairs) = split_query_pairs(url, |_| true)?;
    Ok((p.to_owned(), own_pairs(pairs)))
}
/// Filter external web parameters before decoding their values; reserved names stay strict.
pub fn web_entry_query(url: &str, declared: impl Fn(&str) -> bool) -> Result<String, Refusal> {
    let (path, pairs) = split_query_pairs(url, |k| {
        k.is_some_and(|k| !k.is_empty() && (k.starts_with('_') || declared(k)))
    })?;
    Ok(join_query(path, own_pairs(pairs)))
}
pub(crate) fn push_escaped(value: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut start = 0;
    for (i, &b) in value.as_bytes().iter().enumerate() {
        if !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')) {
            if start < i {
                out.push_str(&value[start..i]);
            }
            let esc = [b'%', HEX[(b >> 4) as usize], HEX[(b & 0xf) as usize]];
            out.push_str(core::str::from_utf8(&esc).expect("ascii"));
            start = i + 1;
        }
    }
    if start < value.len() {
        out.push_str(&value[start..]);
    }
}
#[cfg(test)]
pub(crate) fn escape(value: &str) -> String {
    let mut s = String::with_capacity(value.len());
    push_escaped(value, &mut s);
    s
}
#[cfg(test)]
pub(crate) fn unescape(value: &str) -> Result<String, Refusal> {
    unescape_cow(value).map(Cow::into_owned)
}
pub(crate) fn unescape_cow(value: &str) -> Result<Cow<'_, str>, Refusal> {
    let bytes = value.as_bytes();
    if bytes
        .iter()
        .all(|&b| (0x21..=0x7e).contains(&b) && b != b'%')
    {
        return Ok(Cow::Borrowed(value));
    }
    let mut result = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|s| {
                    Some(((s[0] as char).to_digit(16)? << 4) | (s[1] as char).to_digit(16)?)
                })
                .ok_or_else(|| {
                    refuse(
                        Reason::Escape,
                        "percent escape",
                        "write two hexadecimal digits after every percent sign",
                    )
                })?;
            result.push(hex as u8);
            i += 3;
        } else if (0x21..=0x7e).contains(&bytes[i]) {
            result.push(bytes[i]);
            i += 1;
        } else {
            return Err(refuse(
                Reason::Syntax,
                "raw URL byte",
                "percent-encode spaces, controls and non-ASCII text",
            ));
        }
    }
    String::from_utf8(result)
        .map(Cow::Owned)
        .map_err(|_| refuse(Reason::Utf8, "escaped bytes", "encode valid UTF-8 text"))
}

impl Routes<'_> {
    /// Canonicalize an unmatched path using a root row's query declarations.
    pub fn unmatched_url(&self, url: &str) -> Result<String, Refusal> {
        let (path, pairs) = split_query_pairs(url, |_| true)?;
        if !path.starts_with('/') || path.starts_with("//") || path.contains(['?', '#', '\\']) {
            return Err(bad_path());
        }
        let mut canonical = String::with_capacity(path.len() + 1);
        for seg in parts(path) {
            canonical.push('/');
            push_escaped(&unescape_cow(seg)?, &mut canonical);
        }
        if canonical.is_empty() {
            canonical.push('/');
        }
        let canonical = crate::url::canonical(&canonical);
        // The spelling is one this table opens again: a path whose dot segments leave it
        // starting `//` is refused, not answered.
        if canonical.starts_with("//") {
            return Err(bad_path());
        }
        let destination = decode_destination_cow(self, "/", pairs)?;
        let (mut out, mut buf) = (canonical, [0u8; 24]);
        push_query("/", &destination.params, &mut out, &mut buf);
        Ok(out)
    }
    /// Open with the chosen spelling, using only the table and URL.
    pub fn open(&self, url: &str) -> Result<Location, Refusal> {
        Query.parse(self, url)
    }
    /// Open a URL that may carry an optional `#fragment`, keeping fragment off route identity.
    pub fn open_with_fragment(&self, url: &str) -> Result<Location, Refusal> {
        let (base, frag) = url
            .split_once('#')
            .map_or((url, None), |(b, f)| (b, Some(f)));
        Ok(Query.parse(self, base)?.with_fragment(frag))
    }
    /// Share the complete location, retaining any visible context and outlets.
    pub fn url(&self, value: &Location) -> Result<String, Refusal> {
        Query.encode(self, value)
    }
    /// Share the complete location including its normalized `#fragment` when present.
    pub fn url_with_fragment(&self, value: &Location) -> Result<String, Refusal> {
        let mut out = Query.encode(self, value)?;
        if let Some(frag) = value.fragment() {
            out.push('#');
            out.push_str(frag);
        }
        Ok(out)
    }
}
