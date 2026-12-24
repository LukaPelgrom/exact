//! A field draws and edits each recognized span as one pill (LLP 1045.000 D1, D2).
//!
//! An app declares a link scheme, relative links or a word prefix. Each face
//! is keyed by the complete source of its span. Recognizing spans on each
//! call lets equal spans share a face without tracking edits to the source.

use crate::block::B;
use crate::inline::Out;
use crate::{CODE, IMAGE, LINK};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// How an atom kind is written in the source (LLP 1045.000 D1's forms).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtomForm {
    /// `[text](dest)` or `![text](dest)` whose destination begins with this
    /// scheme, `:` included, compared ASCII case-insensitively. Lowercase.
    Scheme(String),
    /// `[text](dest)` or `![text](dest)` whose destination has no scheme,
    /// between whitespace, when a face names it.
    Relative,
    /// One of these characters at the start of a word, then a bare run or a
    /// quoted string, followed by whitespace, when a face names it.
    Prefix(Vec<char>),
}

/// What assistive technology calls an atom (LLP 1045.000 D8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AtomRole {
    /// A button: the default.
    #[default]
    Button,
    /// A link.
    Link,
    /// Read the label as part of the surrounding text.
    None,
}

/// One declared `atom` kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomKind {
    /// The declaration's name, the `AtomEvent`'s `kind`.
    pub name: String,
    /// Its source form.
    pub form: AtomForm,
    /// Its role.
    pub role: AtomRole,
}

/// What the app draws for an atom (LLP 1045.000 D2). Empty fields take the
/// defaults: the default label, no icon, no tooltip, the kind's paint, the
/// line's direction, the label as the accessible name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtomFace {
    /// The text drawn in the pill, and read by assistive technology unless
    /// [`AtomFace::aria_label`] says otherwise.
    pub label: String,
    /// An image source for the icon before the label.
    pub icon: String,
    /// The tooltip and accessible description.
    pub title: String,
    /// The label's colour over the kind's `color`, as text the host reads
    /// as a colour.
    pub color: String,
    /// The pill's fill over the kind's `background-color`, as text the host
    /// reads as a colour.
    pub background_color: String,
    /// The pill's own direction, `ltr` or `rtl`, which lays out its icon and
    /// label (D4); empty to follow its line's.
    pub direction: String,
    /// The accessible name in place of the label (D8, the app's
    /// `ariaLabel`); empty for the label.
    pub aria_label: String,
}

/// A field's declared kinds and the app's faces, by source text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Atoms {
    /// The kinds, in declaration order.
    pub kinds: Vec<AtomKind>,
    /// The faces, by the atom's whole source text.
    pub faces: BTreeMap<String, AtomFace>,
}

/// An atom the styler recognized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atom {
    /// Its source range, UTF-16: for a link from `[` or `![` to `)`.
    pub range: crate::Range,
    /// Its kind, an index into [`Atoms::kinds`].
    pub kind: usize,
    /// Its whole source text, the faces' key.
    pub source: String,
    /// A link atom's destination; empty for a prefix token.
    pub href: String,
    /// The label drawn: the face's, else the default (a link's text, or a
    /// token without its prefix character and quotes).
    pub label: String,
}

impl Atoms {
    /// The kinds the compiler wrote (`atoms`, `[{"name", "link" | "prefix",
    /// "role"}, …]`) and the faces the app bound (`atomFaces`, `[{"source",
    /// "label", "icon", "title", "color", "backgroundColor", "direction",
    /// "ariaLabel"}, …]`). Malformed input reads as none.
    pub fn parse(kinds: &str, faces: &str) -> Self {
        let mut out = Atoms::default();
        let fields = ["name", "link", "prefix", "role"];
        if Reader::rows(kinds, fields, |[name, link, prefix, role]| {
            let Some(name) = name.filter(|n| !n.is_empty()) else {
                return;
            };
            let form = match (link.as_deref(), prefix.as_deref()) {
                (Some("relative"), None) => AtomForm::Relative,
                (Some(scheme), None) if scheme.ends_with(':') && scheme.len() > 1 => {
                    AtomForm::Scheme(scheme.to_ascii_lowercase())
                }
                (None, Some(chars)) if !chars.is_empty() => {
                    AtomForm::Prefix(chars.chars().collect())
                }
                _ => return,
            };
            let role = match role.as_deref() {
                Some("link") => AtomRole::Link,
                Some("none") => AtomRole::None,
                _ => AtomRole::Button,
            };
            out.kinds.push(AtomKind {
                name: name.into_owned(),
                form,
                role,
            });
        })
        .is_none()
        {
            out.kinds = Vec::new();
        }

        let fields = [
            "source",
            "label",
            "icon",
            "title",
            "color",
            "backgroundColor",
            "direction",
            "ariaLabel",
        ];
        if Reader::rows(
            faces,
            fields,
            |[source, label, icon, title, color, background_color, direction, aria_label]| {
                let Some(source) = source.filter(|s| !s.is_empty()) else {
                    return;
                };
                out.faces.insert(
                    source.into_owned(),
                    AtomFace {
                        label: label.unwrap_or_default().into_owned(),
                        icon: icon.unwrap_or_default().into_owned(),
                        title: title.unwrap_or_default().into_owned(),
                        color: color.unwrap_or_default().into_owned(),
                        background_color: background_color.unwrap_or_default().into_owned(),
                        direction: direction
                            .filter(|d| matches!(d.as_ref(), "ltr" | "rtl"))
                            .unwrap_or_default()
                            .into_owned(),
                        aria_label: aria_label.unwrap_or_default().into_owned(),
                    },
                );
            },
        )
        .is_none()
        {
            out.faces.clear();
        }

        out
    }

    /// Whether no kind is declared: nothing is an atom.
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// The face for `source`, if the app supplied one.
    pub fn face(&self, source: &str) -> Option<&AtomFace> {
        self.faces.get(source)
    }

    /// These atoms as assistive technology reads them: each face's label is
    /// its accessible name, its `ariaLabel` where it has one, so the plain
    /// text of a reader made with them is what a screen reader says (D8).
    pub fn spoken(&self) -> Atoms {
        let mut out = self.clone();
        for face in out.faces.values_mut() {
            if !face.aria_label.is_empty() {
                face.label = face.aria_label.clone();
            }
        }
        out
    }
}

/// An atom in bytes, as the styler finds it.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub range: B,
    pub kind: usize,
    pub href: String,
    /// The default label.
    pub default: String,
}

/// Whether `dest` has a scheme by RFC 3986 §3.1: a letter, then letters,
/// digits, `+`, `-`, `.`, then `:`; one letter and `:` before `\` or `/` is
/// a Windows drive.
fn has_scheme(dest: &str) -> bool {
    let b = dest.as_bytes();
    if !b.first().is_some_and(u8::is_ascii_alphabetic) {
        return false;
    }
    let Some(colon) = b
        .iter()
        .position(|c| !(c.is_ascii_alphanumeric() || b"+-.".contains(c)))
    else {
        return false;
    };
    if b[colon] != b':' {
        return false;
    }
    !(colon == 1 && matches!(b.get(2), Some(b'\\' | b'/')))
}

fn space_before(source: &str, at: usize, line_start: bool) -> bool {
    line_start
        || source[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
}

/// Followed by whitespace: a token at the very end of the source is not one
/// (the reference's `composerInlineTokens.ts`, LLP 1045.000 D1).
fn space_after(source: &str, at: usize) -> bool {
    source[at..].chars().next().is_some_and(char::is_whitespace)
}

/// The atoms of one block, from the inline pass's output, best first by the
/// forms' order: scheme links, relative links, prefix tokens; within a form
/// the earlier start. None crosses a line break or holds another.
pub(crate) fn recognize(source: &str, content: &[B], out: &Out, atoms: &Atoms) -> Vec<Found> {
    // (form order, range, kind, href, default label)
    let mut candidates: Vec<(u8, B, usize, String, String)> = Vec::new();
    let has_scheme_kind = atoms
        .kinds
        .iter()
        .any(|k| matches!(k.form, AtomForm::Scheme(_)));
    let relative = if atoms.faces.is_empty() {
        None
    } else {
        atoms
            .kinds
            .iter()
            .position(|k| k.form == AtomForm::Relative)
    };
    let has_prefix = !atoms.faces.is_empty()
        && atoms
            .kinds
            .iter()
            .any(|k| matches!(k.form, AtomForm::Prefix(_)));
    let is_line_start = |pos: usize| content.binary_search_by_key(&pos, |r| r.start).is_ok();
    // The hidden markers inside a range, for a link's default label.
    let label_of = |inner: &B| -> String {
        if !out
            .hidden
            .iter()
            .any(|(m, _)| m.start >= inner.start && m.end <= inner.end && !m.is_empty())
        {
            return source[inner.clone()].to_string();
        }
        let mut markers: Vec<&B> = out
            .hidden
            .iter()
            .map(|(m, _)| m)
            .filter(|m| m.start >= inner.start && m.end <= inner.end && !m.is_empty())
            .collect();
        markers.sort_unstable_by_key(|m| m.start);
        let mut text = String::with_capacity(inner.len());
        let mut at = inner.start;
        for m in markers {
            if m.start >= at {
                text.push_str(&source[at..m.start]);
                at = m.end;
            }
        }
        text.push_str(&source[at..inner.end]);
        text
    };
    if has_scheme_kind || relative.is_some() {
        for c in &out.constructs {
            if c.kind & (LINK | IMAGE) == 0 || !source[c.inner.end..].starts_with("](") {
                continue;
            }
            if source[c.outer.clone()].as_bytes().contains(&b'\n') {
                continue;
            }
            let href = c.href.as_deref().unwrap_or("");
            if has_scheme_kind {
                if let Some(kind) = atoms.kinds.iter().position(|k| {
                    matches!(&k.form, AtomForm::Scheme(s)
                        if href.len() >= s.len() && href.as_bytes()[..s.len()].eq_ignore_ascii_case(s.as_bytes()))
                }) {
                    candidates.push((
                        0,
                        c.outer.clone(),
                        kind,
                        href.to_owned(),
                        label_of(&c.inner),
                    ));
                    continue;
                }
            }
            if let Some(kind) = relative {
                let whole = &source[c.outer.clone()];
                if !has_scheme(href)
                    && !href.starts_with("//")
                    && space_before(source, c.outer.start, is_line_start(c.outer.start))
                    && space_after(source, c.outer.end)
                    && atoms.faces.contains_key(whole)
                {
                    candidates.push((
                        1,
                        c.outer.clone(),
                        kind,
                        href.to_owned(),
                        label_of(&c.inner),
                    ));
                }
            }
        }
    }
    if has_prefix {
        // Prefix tokens, outside code, links, images, autolinks, bare URLs and
        // footnote references; inside emphasis, strong and strikethrough too, as
        // the reference finds them in its plain text.
        let mut excluded: Vec<B> = out
            .constructs
            .iter()
            .filter(|c| c.kind & (CODE | LINK | IMAGE) != 0)
            .map(|c| c.outer.clone())
            .collect();
        excluded.extend(
            out.marks
                .iter()
                .filter(|m| m.flags & LINK != 0)
                .map(|m| m.range.clone()),
        );
        excluded.extend(out.footnotes.iter().map(|(r, _)| r.clone()));
        excluded.retain(|x| !x.is_empty());
        let overlaps = |r: &B| excluded.iter().any(|x| x.start < r.end && r.start < x.end);
        for (kind, k) in atoms.kinds.iter().enumerate() {
            let AtomForm::Prefix(chars) = &k.form else {
                continue;
            };
            for range in content {
                let text = &source[range.clone()];
                for (i, c) in text.char_indices() {
                    if !chars.contains(&c) {
                        continue;
                    }
                    let at = range.start + i;
                    if !space_before(source, at, i == 0) {
                        continue;
                    }
                    let body = at + c.len_utf8();
                    let Some((end, default)) = token(source, body, range.end, chars) else {
                        continue;
                    };
                    let r = at..end;
                    if !space_after(source, end)
                        || overlaps(&r)
                        || !atoms.faces.contains_key(&source[r.clone()])
                    {
                        continue;
                    }
                    candidates.push((2, r, kind, String::new(), default.into_owned()));
                }
            }
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }
    candidates.sort_unstable_by_key(|c| (c.0, c.1.start, c.2));
    let mut found: Vec<Found> = Vec::with_capacity(candidates.len());
    let mut end = 0;
    for (_, range, kind, href, default) in candidates {
        if range.start < end
            && found
                .iter()
                .any(|f| f.range.start < range.end && range.start < f.range.end)
        {
            continue;
        }
        end = end.max(range.end);
        found.push(Found {
            range,
            kind,
            href,
            default,
        });
    }
    found.sort_unstable_by_key(|f| f.range.start);
    found
}

/// A token's end and default label from just after its prefix character:
/// `"` … `"` with `\"` and `\\` escapes and no line break, or one or more
/// code points that are not whitespace, a prefix character or `"`.
fn token<'a>(
    source: &'a str,
    body: usize,
    line_end: usize,
    chars: &[char],
) -> Option<(usize, Cow<'a, str>)> {
    let rest = &source[body..line_end];
    if let Some(quoted) = rest.strip_prefix('"') {
        let mut it = quoted.char_indices();
        let mut label = String::new();
        let mut start = 0;
        while let Some((i, c)) = it.next() {
            match c {
                '"' => {
                    let end = body + i + 2;
                    if start == 0 {
                        return Some((end, Cow::Borrowed(&quoted[..i])));
                    }
                    label.push_str(&quoted[start..i]);
                    return Some((end, Cow::Owned(label)));
                }
                '\n' | '\r' => return None,
                '\\' => {
                    if let (at, '"' | '\\') = it.next()? {
                        label.push_str(&quoted[start..i]);
                        start = at;
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    let len = rest
        .char_indices()
        .find(|&(_, c)| c.is_whitespace() || c == '"' || chars.contains(&c))
        .map_or(rest.len(), |(i, _)| i);
    (len > 0).then(|| (body + len, Cow::Borrowed(&rest[..len])))
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    // Keep the first occurrence of each field, even when its value is not a
    // string. Unknown values still have to pass the same depth and syntax checks.
    fn rows<const N: usize>(
        text: &'a str,
        fields: [&str; N],
        mut emit: impl FnMut([Option<Cow<'a, str>>; N]),
    ) -> Option<()> {
        let mut reader = Reader {
            b: text.as_bytes(),
            at: 0,
        };
        reader.eat(b'[').then_some(())?;
        if !reader.eat(b']') {
            loop {
                if reader.eat(b'{') {
                    let mut row = [const { None }; N];
                    let mut seen = [false; N];
                    if !reader.eat(b'}') {
                        loop {
                            reader.space();
                            let key = reader.string_cow()?;
                            reader.eat(b':').then_some(())?;
                            reader.space();
                            let first = fields
                                .iter()
                                .position(|&name| name == key)
                                .filter(|&i| !std::mem::replace(&mut seen[i], true));
                            match first {
                                Some(i) if reader.b.get(reader.at) == Some(&b'"') => {
                                    row[i] = Some(reader.string_cow()?);
                                }
                                _ => reader.skip_value(2).then_some(())?,
                            }
                            if reader.eat(b'}') {
                                break;
                            }
                            reader.eat(b',').then_some(())?;
                        }
                    }
                    emit(row);
                } else {
                    reader.skip_value(1).then_some(())?;
                }
                if reader.eat(b']') {
                    break;
                }
                reader.eat(b',').then_some(())?;
            }
        }
        reader.space();
        (reader.at == reader.b.len()).then_some(())
    }

    fn space(&mut self) {
        while self.b.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let hit = self.b.get(self.at) == Some(&c);
        self.at += usize::from(hit);
        hit
    }

    fn skip_value(&mut self, depth: usize) -> bool {
        if depth > 16 {
            return false;
        }
        self.space();
        let Some(&ch) = self.b.get(self.at) else {
            return false;
        };
        match ch {
            b'[' => {
                self.at += 1;
                if self.eat(b']') {
                    return true;
                }
                loop {
                    if !self.skip_value(depth + 1) {
                        return false;
                    }
                    if self.eat(b']') {
                        return true;
                    }
                    if !self.eat(b',') {
                        return false;
                    }
                }
            }
            b'{' => {
                self.at += 1;
                if self.eat(b'}') {
                    return true;
                }
                loop {
                    self.space();
                    if !self.skip_string() || !self.eat(b':') || !self.skip_value(depth + 1) {
                        return false;
                    }
                    if self.eat(b'}') {
                        return true;
                    }
                    if !self.eat(b',') {
                        return false;
                    }
                }
            }
            b'"' => self.skip_string(),
            _ => {
                let start = self.at;
                while self
                    .b
                    .get(self.at)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c))
                {
                    self.at += 1;
                }
                self.at > start
            }
        }
    }

    fn skip_string(&mut self) -> bool {
        self.string_cow().is_some()
    }

    fn parse_hex4(&mut self) -> Option<u16> {
        let slice = self.b.get(self.at..self.at + 4)?;
        let mut val = 0u16;
        for &byte in slice {
            let d = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return None,
            };
            val = (val << 4) | u16::from(d);
        }
        self.at += 4;
        Some(val)
    }

    fn string_cow(&mut self) -> Option<Cow<'a, str>> {
        if self.b.get(self.at) != Some(&b'"') {
            return None;
        }
        self.at += 1;
        let start = self.at;
        while self.at < self.b.len() {
            match self.b[self.at] {
                b'"' => {
                    let s = std::str::from_utf8(&self.b[start..self.at]).ok()?;
                    self.at += 1;
                    return Some(Cow::Borrowed(s));
                }
                b'\\' => break,
                _ => self.at += 1,
            }
        }
        if self.at >= self.b.len() {
            return None;
        }
        let mut out = String::from(std::str::from_utf8(&self.b[start..self.at]).ok()?);
        loop {
            let c = *self.b.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => return Some(Cow::Owned(out)),
                b'\\' => {
                    let e = *self.b.get(self.at)?;
                    self.at += 1;
                    match e {
                        b'"' | b'\\' | b'/' => out.push(char::from(e)),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let unit = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&unit) {
                                if self.b.get(self.at..self.at + 2) != Some(b"\\u") {
                                    return None;
                                }
                                self.at += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return None;
                                }
                                let cp = 0x10000
                                    + ((u32::from(unit - 0xD800) << 10) | u32::from(low - 0xDC00));
                                out.push(char::from_u32(cp)?);
                            } else if (0xDC00..=0xDFFF).contains(&unit) {
                                return None;
                            } else {
                                out.push(char::from_u32(u32::from(unit))?);
                            }
                        }
                        _ => return None,
                    }
                }
                _ => {
                    let seg_start = self.at - 1;
                    while self.at < self.b.len()
                        && self.b[self.at] != b'"'
                        && self.b[self.at] != b'\\'
                    {
                        self.at += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.b[seg_start..self.at]).ok()?);
                }
            }
        }
    }
}

impl Atoms {
    /// Source ranges, kind indices and default labels for a plain field.
    /// The caller looks up each display label by the complete source span.
    #[inline]
    pub fn plain_tokens(
        &self,
        source: &str,
    ) -> impl Iterator<Item = (crate::Range, usize, String)> {
        let all = 0..source.len();
        let offsets = crate::offsets::Offsets::new(source);
        recognize(source, std::slice::from_ref(&all), &Out::default(), self)
            .into_iter()
            .map(move |a| (offsets.range16(&a.range), a.kind, a.default))
    }
}

#[cfg(test)]
#[path = "atoms_tests.rs"]
mod tests;

#[test]
fn plain_tokens_keep_utf16_offsets_inside_literal_markdown() {
    let atoms = Atoms::parse(
        r#"[{"name":"mention","prefix":"@","role":"none"}]"#,
        r#"[{"source":"@雪","label":"Snow"}]"#,
    );
    let source = "🐈 ` @雪 ` @unknown @雪";
    assert_eq!(atoms.kinds[0].role, AtomRole::None);
    let tokens: Vec<_> = atoms.plain_tokens(source).collect();
    assert_eq!(tokens.len(), 1);
    assert_eq!(
        tokens[0],
        (crate::Range { start: 5, end: 7 }, 0, "雪".into())
    );
    assert!(crate::style_with(source, None, &atoms).atoms.is_empty());
}
