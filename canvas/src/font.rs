//! Canvas text (LLP 1056 D8): the CSS `font` shorthand as the canvas parses
//! and serialises it, the text engine each host supplies, and the metrics
//! `measureText` returns.
//!
//! @ref LLP 1056 D8 (text through each host's engine, measured where the
//! module's code runs)
//!
//! The recorder resolves alignment and baselines itself from one
//! measurement ([`RawMetrics`]: the run at `textAlign = "left"`,
//! `textBaseline = "alphabetic"`), with Chrome's formulas
//! (`TextMetrics::Update`, `GetFontBaseline`), so a replayer only draws a run
//! from its left end on its alphabetic baseline. The engine is the host's:
//! Core Text on Apple, Parley on Linux, the browser's own context on
//! the web; the replayer draws with the same engine, so what was measured is
//! what is drawn.

use exact_color::calc::{self, number as num, Kind, Quantity};
use std::fmt::Write as _;
use std::str::Chars;

/// `fontVariantCaps`'s values; the list's `caps` operand is the index.
pub const CAPS: [&str; 7] = [
    "normal",
    "small-caps",
    "all-small-caps",
    "petite-caps",
    "all-petite-caps",
    "unicase",
    "titling-caps",
];
/// `fontKerning`'s values.
pub const KERNING: [&str; 3] = ["auto", "normal", "none"];
/// `textRendering`'s values.
pub const RENDERING: [&str; 4] = [
    "auto",
    "optimizeSpeed",
    "optimizeLegibility",
    "geometricPrecision",
];
/// `fontStretch`'s keywords and their percentages.
pub const STRETCH: [(&str, f64); 9] = [
    ("ultra-condensed", 50.0),
    ("extra-condensed", 62.5),
    ("condensed", 75.0),
    ("semi-condensed", 87.5),
    ("normal", 100.0),
    ("semi-expanded", 112.5),
    ("expanded", 125.0),
    ("extra-expanded", 150.0),
    ("ultra-expanded", 200.0),
];
/// `textAlign`'s values.
pub const ALIGN: [&str; 5] = ["start", "end", "left", "right", "center"];
/// `textBaseline`'s values.
pub const BASELINE: [&str; 6] = [
    "top",
    "hanging",
    "middle",
    "alphabetic",
    "ideographic",
    "bottom",
];
/// `direction`'s values.
pub const DIRECTION: [&str; 3] = ["ltr", "rtl", "inherit"];

/// The generic families: written unquoted, resolved by each host.
pub const GENERIC: [&str; 13] = [
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
    "fangsong",
];

/// Chrome treats these generic families as keywords in the font shorthand.
const GENERIC_KEYWORDS: [&str; 7] = [
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "math",
];

/// A reserved word can stand alone as a family name only in quotes.
const RESERVED: [&str; 7] = [
    "inherit",
    "initial",
    "unset",
    "revert",
    "revert-layer",
    "revert-rule",
    "default",
];

/// The size relative units resolve against: a detached canvas's default
/// font, which is what Chrome uses for `em`, `rem`, `%`, `larger` and
/// `smaller` on a canvas outside a document (LLP 1056 §8.2).
pub const BASE_SIZE: f64 = 10.0;

/// Chrome caps the resolved size before measuring, drawing or reading it back.
const MAX_SIZE: f64 = 10000.0;

/// A canvas font: the `font` shorthand's result, with `fontStretch` and
/// `fontVariantCaps` (which the shorthand also sets) folded in.
#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    /// 0 normal, 1 italic, 2 oblique.
    pub style: u8,
    /// 1–1000.
    pub weight: u16,
    /// A fraction visible at Chrome's quarter-step precision keeps 400
    /// and 700 numeric when the shorthand is read back.
    pub fractional_weight: bool,
    /// A percentage: 100 is normal.
    pub stretch: f64,
    /// Index into [`CAPS`].
    pub caps: u8,
    /// CSS px.
    pub size: f64,
    /// The family list, unquoted, in order.
    pub families: Vec<String>,
    /// Indices of named faces spelled like generic keywords, in list order.
    pub quoted_generics: Vec<usize>,
}

impl Default for Font {
    /// `10px sans-serif`.
    fn default() -> Self {
        Self::with_families(vec!["sans-serif".into()])
    }
}

/// Chrome rounds a single-precision number to six significant digits.
/// Only exponential notation keeps trailing zeros.
pub(crate) fn push_number(out: &mut String, value: f64) {
    let mut n = f64::from((value as f32).clamp(-f32::MAX, f32::MAX));
    if n.fract() == 0.0 && n.abs() < 1e6 {
        return exact_num::push_js(n, out);
    }
    let mut exponent = 5;
    while n.abs() < 1e5 {
        n *= 10.0;
        exponent -= 1;
    }
    while n.abs() >= 1e6 {
        n /= 10.0;
        exponent += 1;
    }
    n = n.round();
    if n.abs() == 1e6 {
        n /= 10.0;
        exponent += 1;
    }
    if (-6..6).contains(&exponent) {
        return exact_num::push_js(n / 10_f64.powi(5 - exponent), out);
    }
    let digits = n as i32;
    let _ = write!(
        out,
        "{}.{:05}e{exponent:+}",
        digits / 100000,
        digits.abs() % 100000
    );
}

impl Font {
    pub(crate) fn is_default(&self) -> bool {
        self.style == 0
            && self.weight == 400
            && !self.fractional_weight
            && self.stretch == 100.0
            && self.caps == 0
            && self.size == BASE_SIZE
            && self.quoted_generics.is_empty()
            && self.families.len() == 1
            && self.families[0] == "sans-serif"
    }

    fn with_families(families: Vec<String>) -> Self {
        Font {
            style: 0,
            weight: 400,
            fractional_weight: false,
            stretch: 100.0,
            caps: 0,
            size: BASE_SIZE,
            families,
            quoted_generics: Vec::new(),
        }
    }

    /// Chrome's serialisation: `[italic] [weight] [small-caps] <size>px
    /// <families>`, `bold` for 700, nothing for the defaults and for
    /// `fontStretch` (Chrome omits it).
    pub fn serialize(&self) -> String {
        let cap = 24 + self.families.iter().map(|f| f.len() + 4).sum::<usize>();
        let mut s = String::with_capacity(cap);
        if self.style == 1 {
            s.push_str("italic ");
        }
        match self.weight {
            400 if !self.fractional_weight => {}
            700 if !self.fractional_weight => s.push_str("bold "),
            w => {
                let _ = write!(s, "{w} ");
            }
        }
        if self.caps == 1 {
            s.push_str("small-caps ");
        }
        push_number(&mut s, self.size);
        s.push_str("px ");
        let mut quoted = self.quoted_generics.iter().copied().peekable();
        for (i, family) in self.families.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            write_family(&mut s, family, quoted.next_if_eq(&i).is_some());
        }
        s
    }

    /// The families joined by commas, as the list's `Font` record carries
    /// them.
    pub fn family_list(&self) -> String {
        self.families.join(",")
    }
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii()
}

fn ident_start(word: &str) -> bool {
    word.strip_prefix('-')
        .unwrap_or(word)
        .chars()
        .next()
        .is_some_and(|c| !c.is_ascii_digit())
}

fn write_family(out: &mut String, name: &str, quoted_generic: bool) {
    if !quoted_generic
        && !name.starts_with("--")
        && ident_start(name)
        && name.chars().all(name_char)
        && !RESERVED.iter().any(|kw| name.eq_ignore_ascii_case(kw))
    {
        out.push_str(name);
        return;
    }
    out.push('"');
    for c in name.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\0'..='\x1f' | '\x7f' => {
                let _ = write!(out, "\\{:x} ", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
}

fn css_space(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\t')
}

/// Consume an escape after its backslash (CSS Syntax 3 §4.3.7).
fn escape(chars: &mut Chars<'_>) -> char {
    let mut code = 0;
    for i in 0..6 {
        let Some(digit) = chars.clone().next().and_then(|c| c.to_digit(16)) else {
            if i == 0 {
                return chars.next().unwrap_or(char::REPLACEMENT_CHARACTER);
            }
            break;
        };
        chars.next();
        code = 16 * code + digit;
    }
    if chars.as_str().starts_with(css_space) {
        chars.next();
    }
    char::from_u32(code)
        .filter(|&c| c != '\0')
        .unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// Append a CSS string or one identifier of an unquoted name.
fn push_word(out: &mut String, word: &str) -> Option<()> {
    let bytes = word.as_bytes();
    let &first = bytes.first()?;
    if first == b'"' || first == b'\'' {
        if bytes.len() >= 2 && bytes[bytes.len() - 1] == first {
            let inner = &word[1..bytes.len() - 1];
            if !inner.as_bytes().iter().any(|&b| b == b'\\' || b == first) {
                out.push_str(inner);
                return Some(());
            }
        }
    } else if bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        let start = if first == b'-' {
            bytes.get(1)
        } else {
            Some(&first)
        };
        if start.is_some_and(|b| !b.is_ascii_digit()) {
            out.push_str(word);
            return Some(());
        }
        return None;
    }
    let mut chars = word.chars();
    let quote = if first == b'"' || first == b'\'' {
        chars.next()
    } else if ident_start(word) {
        None
    } else {
        return None;
    };
    while let Some(c) = chars.next() {
        match c {
            '\\' if quote.is_some() && chars.as_str().is_empty() => break,
            '\\' if chars.as_str().starts_with('\n') => {
                quote?;
                chars.next();
            }
            '\\' => out.push(escape(&mut chars)),
            _ if Some(c) == quote => break,
            _ if quote.is_some() || name_char(c) => out.push(c),
            _ => return None,
        }
    }
    Some(())
}

enum Tokens<'a> {
    Inline { buf: [&'a str; 16], len: usize },
    Heap(Vec<&'a str>),
}

impl<'a> Tokens<'a> {
    fn new() -> Self {
        Self::Inline {
            buf: [""; 16],
            len: 0,
        }
    }

    #[inline]
    fn push(&mut self, t: &'a str) {
        match self {
            Self::Inline { buf, len } if *len < buf.len() => {
                buf[*len] = t;
                *len += 1;
            }
            Self::Inline { buf, len } => {
                let mut v = Vec::with_capacity(32);
                v.extend_from_slice(&buf[..*len]);
                v.push(t);
                *self = Self::Heap(v);
            }
            Self::Heap(v) => v.push(t),
        }
    }

    #[inline]
    fn as_slice(&self) -> &[&'a str] {
        match self {
            Self::Inline { buf, len } => &buf[..*len],
            Self::Heap(v) => v,
        }
    }
}

fn tokens<'a>(mut s: &'a str, values: &mut Vec<(usize, Quantity)>) -> Option<Tokens<'a>> {
    let mut out = Tokens::new();
    while !s.is_empty() {
        let bytes = s.as_bytes();
        if matches!(bytes[0], b' ' | b'\n' | b'\t') {
            let mut i = 1;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\n' | b'\t') {
                i += 1;
            }
            s = &s[i..];
            continue;
        }
        if bytes.starts_with(b"/*") {
            s = s[2..].split_once("*/").map_or("", |(_, tail)| tail);
            continue;
        }
        let quote = matches!(bytes[0], b'"' | b'\'').then_some(bytes[0]);
        let mut end = usize::from(quote.is_some());
        if matches!(bytes[0], b'/' | b',') {
            end = 1;
        } else {
            while end < bytes.len() {
                match bytes[end] {
                    b'\\' => {
                        let mut chars = s[end + 1..].chars();
                        escape(&mut chars);
                        end = s.len() - chars.as_str().len();
                    }
                    b'\n' if quote.is_some() => return None,
                    b if Some(b) == quote => {
                        end += 1;
                        break;
                    }
                    b'(' if quote.is_none() => {
                        // An oblique angle, weight and size can all inspect the same token.
                        let (value, len) = font_math(s)?;
                        values.push((out.as_slice().len(), value));
                        end = len;
                        break;
                    }
                    b' ' | b'\n' | b'\t' | b'/' | b',' | b'"' | b'\'' if quote.is_none() => break,
                    _ => end += 1,
                }
            }
        }
        out.push(&s[..end]);
        s = &s[end..];
    }
    Some(out)
}

/// A CSS length in px, with relative units against [`BASE_SIZE`].
pub fn length_px(t: &str, allow_percent: bool) -> Option<f64> {
    if allow_percent {
        if let Some(n) = t.strip_suffix('%') {
            return num(n).map(|v| v * BASE_SIZE / 100.0);
        }
    }
    let (_, value, unit) = length_parts(t)?;
    let scale = match unit {
        Unit::Px(scale) => scale,
        Unit::Em(scale) => BASE_SIZE * scale,
    };
    Some(value * scale)
}

fn literal(t: &str) -> Option<Quantity> {
    if let Some(n) = t.strip_suffix('%') {
        return Some((num(n)?, Kind::PERCENT));
    }
    if let Some(n) = num(t) {
        return Some((n, Kind::NUMBER));
    }
    if let Some((value, scale)) = exact_color::angle_unit(t) {
        return Some((num(value)? * scale, Kind::ANGLE));
    }
    length_px(t, false).map(|px| (px, Kind::LENGTH))
}

/// Resolve a percentage against the initial size only when the result
/// is a percentage or a sum or comparison needs a common length unit.
fn font_math(text: &str) -> Option<(Quantity, usize)> {
    match calc::math(text, literal) {
        Some(((v, Kind::PERCENT), len)) => Some(((v * BASE_SIZE / 100.0, Kind::LENGTH), len)),
        None if text.contains('%') => calc::math(text, |t| match t.strip_suffix('%') {
            Some(n) => Some((num(n)? * BASE_SIZE / 100.0, Kind::LENGTH)),
            None => literal(t),
        }),
        result => result,
    }
}

pub(crate) enum Unit {
    Px(f64),
    Em(f64),
}

/// Spacing keeps font-relative lengths until the run is measured.
pub(crate) fn length_parts(t: &str) -> Option<(&str, f64, Unit)> {
    let n = t.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = &t[n.len()..];
    let value = num(n)?;
    let mut lower = [0u8; 3];
    let key = lower.get_mut(..unit.len())?;
    key.copy_from_slice(unit.as_bytes());
    key.make_ascii_lowercase();
    let scale = match &*key {
        b"em" | b"rem" => Unit::Em(1.),
        b"ex" | b"ch" => Unit::Em(0.5),
        _ => Unit::Px(calc::absolute_scale(key)?),
    };
    Some((unit, value, scale))
}

fn font_size(t: &str, computed: Option<Quantity>) -> Option<f64> {
    const KEYWORDS: [(&str, f64); 10] = [
        ("xx-small", 9.0),
        ("x-small", 10.0),
        ("small", 13.0),
        ("medium", 16.0),
        ("large", 18.0),
        ("x-large", 24.0),
        ("xx-large", 32.0),
        ("xxx-large", 48.0),
        ("larger", BASE_SIZE * 1.2),
        ("smaller", BASE_SIZE / 1.2),
    ];
    if let Some((v, kind)) = computed {
        return (kind == Kind::LENGTH).then_some(v.max(0.0));
    }
    // A zero needs no unit.
    if t.as_bytes().last().is_some_and(u8::is_ascii_digit) && num(t) == Some(0.0) {
        return Some(0.0);
    }
    let keyword = if t.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
        KEYWORDS
            .iter()
            .find(|(k, _)| t.eq_ignore_ascii_case(k))
            .map(|(_, v)| *v)
    } else {
        None
    };
    let v = keyword.or_else(|| length_px(t, true))?;
    (v >= 0.0).then_some(v)
}

fn families(toks: &[&str], font: &mut Font) -> Option<()> {
    let count = 1 + toks.iter().filter(|&&t| t == ",").take(15).count();
    font.families.reserve_exact(count);
    for words in toks.split(|&t| t == ",") {
        let (first, rest) = words.split_first()?;
        let len = first.len() + rest.iter().map(|w| 1 + w.len()).sum::<usize>();
        let mut name = String::with_capacity(len);
        push_word(&mut name, first)?;
        let generic = GENERIC_KEYWORDS
            .iter()
            .any(|kw| name.eq_ignore_ascii_case(kw));
        if first.starts_with(['"', '\'']) {
            if !rest.is_empty() {
                return None;
            }
            if generic {
                font.quoted_generics.push(font.families.len());
            }
        } else if generic || name.eq_ignore_ascii_case("-webkit-body") {
            if !rest.is_empty() {
                return None;
            }
            name.make_ascii_lowercase();
        } else if rest.is_empty() && RESERVED.iter().any(|kw| name.eq_ignore_ascii_case(kw)) {
            return None;
        } else {
            for word in rest {
                if word.starts_with(['"', '\'']) {
                    return None;
                }
                name.push(' ');
                push_word(&mut name, word)?;
            }
        }
        font.families.push(name);
    }
    Some(())
}

/// Parse the CSS `font` shorthand as a canvas `font` assignment does, or
/// `None` when it does not parse (the assignment is then ignored).
pub fn parse(input: &str) -> Option<Font> {
    // CSS Syntax 3 §3.3 normalizes newlines and NUL before tokenization.
    let normalized;
    let input = if input.contains(['\r', '\x0c', '\0']) {
        normalized = input
            .replace("\r\n", "\n")
            .replace(['\r', '\x0c'], "\n")
            .replace('\0', "\u{fffd}");
        &normalized
    } else {
        input
    };
    let mut values = Vec::new();
    let toks_storage = tokens(input, &mut values)?;
    let math = |i| {
        values
            .iter()
            .find_map(|&(at, value)| (at == i).then_some(value))
    };
    let toks = toks_storage.as_slice();
    let mut font = Font::with_families(Vec::new());
    let (mut variant, mut weight, mut stretch) = (false, false, false);
    let mut i = 0;
    // An oblique angle belongs to the style, so it takes no extra property slot.
    for _ in 0..4 {
        let t = *toks.get(i)?;
        if t.eq_ignore_ascii_case("normal") {
            i += 1;
            continue;
        }
        if font.style == 0
            && (t.eq_ignore_ascii_case("italic") || t.eq_ignore_ascii_case("oblique"))
        {
            font.style = 1;
            i += 1;
            if t.eq_ignore_ascii_case("oblique") {
                let &t = toks.get(i)?;
                let slant = if let Some((value, scale)) = exact_color::angle_unit(t) {
                    // Chrome checks the range before converting the unit.
                    let value = num(value)?;
                    if !(-90.0..=90.0).contains(&value) {
                        return None;
                    }
                    Some(value * scale)
                } else {
                    // A computed angle is held to the range instead.
                    math(i).and_then(|(v, kind)| (kind == Kind::ANGLE).then_some(v))
                };
                if let Some(degrees) = slant {
                    // Chrome stores the default 14deg as italic at quarter-degree precision.
                    if !(14.0..14.25).contains(&degrees) {
                        font.style = 2;
                    }
                    i += 1;
                }
            }
            continue;
        }
        if !variant && t.eq_ignore_ascii_case("small-caps") {
            variant = true;
            font.caps = 1;
            i += 1;
            continue;
        }
        if !weight {
            let w = if t.eq_ignore_ascii_case("bold") || t.eq_ignore_ascii_case("bolder") {
                Some(700.0)
            } else if t.eq_ignore_ascii_case("lighter") {
                Some(100.0)
            } else if let Some((v, Kind::NUMBER)) = math(i) {
                Some(v.clamp(1.0, 1000.0))
            } else {
                num(t).filter(|v| (1.0..=1000.0).contains(v))
            };
            if let Some(w) = w {
                weight = true;
                font.weight = w as u16;
                font.fractional_weight = w.fract() >= 0.25;
                i += 1;
                continue;
            }
        }
        if !stretch {
            if let Some((_, pct)) = STRETCH.iter().find(|(k, _)| t.eq_ignore_ascii_case(k)) {
                stretch = true;
                font.stretch = *pct;
                i += 1;
                continue;
            }
        }
        break;
    }
    font.size = font_size(*toks.get(i)?, math(i))?.min(MAX_SIZE);
    i += 1;
    if toks.get(i).copied() == Some("/") {
        let &lh = toks.get(i + 1)?;
        let reads = if let Some((_, kind)) = math(i + 1) {
            matches!(kind, Kind::NUMBER | Kind::LENGTH)
        } else {
            lh.eq_ignore_ascii_case("normal") || num(lh).or_else(|| length_px(lh, true))? >= 0.0
        };
        if !reads {
            return None;
        }
        i += 2;
    }
    families(&toks[i..], &mut font)?;
    Some(font)
}

/// One run to measure: a font, the text (whitespace already normalised),
/// and the text attributes that change its shape.
#[derive(Debug, Clone, Copy)]
pub struct TextRun<'a> {
    /// The font.
    pub font: &'a Font,
    /// The text.
    pub text: &'a str,
    /// Right-to-left base direction.
    pub rtl: bool,
    /// `letterSpacing` in px.
    pub letter_spacing: f64,
    /// `wordSpacing` in px.
    pub word_spacing: f64,
    /// Index into [`KERNING`].
    pub kerning: u8,
}

/// A run's measurement at `textAlign = "left"`, `textBaseline =
/// "alphabetic"`, in CSS px: what each host's engine answers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RawMetrics {
    /// The advance.
    pub width: f64,
    /// `actualBoundingBoxLeft`: the ink's reach left of the start.
    pub left: f64,
    /// `actualBoundingBoxRight`.
    pub right: f64,
    /// `actualBoundingBoxAscent`: the ink above the baseline.
    pub ascent: f64,
    /// `actualBoundingBoxDescent`.
    pub descent: f64,
    /// The font's ascent (`fontBoundingBoxAscent`).
    pub font_ascent: f64,
    /// The font's descent.
    pub font_descent: f64,
    /// The em box's top above the baseline: the typographic ascent
    /// normalised to the em (Chrome's `NormalizedTypoAscent`).
    pub em_ascent: f64,
    /// The em box's bottom below it.
    pub em_descent: f64,
    /// The hanging baseline above the alphabetic one.
    pub hanging: f64,
    /// The ideographic baseline above it (negative: below).
    pub ideographic: f64,
}

impl RawMetrics {
    /// The eleven numbers in field order, as a seam carries them.
    pub fn to_array(self) -> [f64; 11] {
        [
            self.width,
            self.left,
            self.right,
            self.ascent,
            self.descent,
            self.font_ascent,
            self.font_descent,
            self.em_ascent,
            self.em_descent,
            self.hanging,
            self.ideographic,
        ]
    }

    /// From [`RawMetrics::to_array`]'s order; non-finite values are 0.
    pub fn from_slice(v: &[f64]) -> RawMetrics {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        RawMetrics {
            width: at(0),
            left: at(1),
            right: at(2),
            ascent: at(3),
            descent: at(4),
            font_ascent: at(5),
            font_descent: at(6),
            em_ascent: at(7),
            em_descent: at(8),
            hanging: at(9),
            ideographic: at(10),
        }
    }
}

/// A host's text engine, callable from the executor's thread (LLP 1056 D8:
/// never a synchronous call into the UI thread).
pub trait TextEngine: Send + Sync {
    /// Measure one run.
    fn measure(&self, run: &TextRun<'_>) -> RawMetrics;
}

/// The engine when a host supplies none (tests, bake): half an em per
/// character, Helvetica-like vertical metrics. Its alignment is right for
/// the runs it measures; its widths are not a font's.
#[derive(Debug, Default, Clone, Copy)]
pub struct Estimate;

impl TextEngine for Estimate {
    fn measure(&self, run: &TextRun<'_>) -> RawMetrics {
        let size = run.font.size;
        let (n, spaces) = if run.text.is_ascii() {
            let spaces = run.text.bytes().filter(|&b| b == b' ').count();
            (run.text.len() as f64, spaces as f64)
        } else {
            let (mut n, mut spaces) = (0usize, 0usize);
            for c in run.text.chars() {
                n += 1;
                if c == ' ' {
                    spaces += 1;
                }
            }
            (n as f64, spaces as f64)
        };
        let width = n * size * 0.5 + n * run.letter_spacing + spaces * run.word_spacing;
        RawMetrics {
            width,
            left: 0.0,
            right: width,
            ascent: if n > 0.0 { size * 0.7 } else { 0.0 },
            descent: 0.0,
            font_ascent: size,
            font_descent: size * 0.2,
            em_ascent: size * 0.8,
            em_descent: size * 0.2,
            hanging: size * 0.8,
            ideographic: -size * 0.2,
        }
    }
}

/// `TextMetrics`, as `measureText` returns it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextMetrics {
    /// `width`.
    pub width: f64,
    /// `actualBoundingBoxLeft`.
    pub actual_bounding_box_left: f64,
    /// `actualBoundingBoxRight`.
    pub actual_bounding_box_right: f64,
    /// `fontBoundingBoxAscent`.
    pub font_bounding_box_ascent: f64,
    /// `fontBoundingBoxDescent`.
    pub font_bounding_box_descent: f64,
    /// `actualBoundingBoxAscent`.
    pub actual_bounding_box_ascent: f64,
    /// `actualBoundingBoxDescent`.
    pub actual_bounding_box_descent: f64,
    /// `emHeightAscent`.
    pub em_height_ascent: f64,
    /// `emHeightDescent`.
    pub em_height_descent: f64,
    /// `hangingBaseline`.
    pub hanging_baseline: f64,
    /// `alphabeticBaseline`.
    pub alphabetic_baseline: f64,
    /// `ideographicBaseline`.
    pub ideographic_baseline: f64,
}

/// Where the alphabetic baseline sits relative to the `textBaseline` point
/// (Chrome's `GetFontBaseline`): `y + baseline_shift` is the baseline.
pub fn baseline_shift(raw: &RawMetrics, baseline: u8) -> f64 {
    match baseline {
        0 => raw.em_ascent,                          // top
        1 => raw.hanging,                            // hanging
        2 => (raw.em_ascent - raw.em_descent) / 2.0, // middle
        4 => raw.ideographic,                        // ideographic
        5 => -raw.em_descent,                        // bottom
        _ => 0.0,                                    // alphabetic
    }
}

/// How far left of the alignment point the run starts, as a fraction of its
/// width: 0 for left, 1 for right, ½ for center; `start` and `end` by the
/// direction.
pub fn align_fraction(align: u8, rtl: bool) -> f64 {
    match (align, rtl) {
        (4, _) => 0.5,
        (3, _) | (0, true) | (1, false) => 1.0,
        _ => 0.0,
    }
}

/// `measureText`'s answer for a run measured as `raw`.
pub fn metrics(raw: &RawMetrics, align: u8, baseline: u8, rtl: bool) -> TextMetrics {
    let dx = raw.width * align_fraction(align, rtl);
    let b = baseline_shift(raw, baseline);
    TextMetrics {
        width: raw.width,
        actual_bounding_box_left: raw.left + dx,
        actual_bounding_box_right: raw.right - dx,
        font_bounding_box_ascent: raw.font_ascent - b,
        font_bounding_box_descent: raw.font_descent + b,
        actual_bounding_box_ascent: raw.ascent - b,
        actual_bounding_box_descent: raw.descent + b,
        em_height_ascent: raw.em_ascent - b,
        em_height_descent: raw.em_descent + b,
        hanging_baseline: raw.hanging - b,
        alphabetic_baseline: -b,
        ideographic_baseline: raw.ideographic - b,
    }
}

pub(crate) enum PreparedText<'a> {
    Borrowed(&'a str),
    Inline([u8; 256], usize),
    Owned(String),
}

impl PreparedText<'_> {
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(s) => s,
            Self::Inline(buf, len) => std::str::from_utf8(&buf[..*len]).unwrap(),
            Self::Owned(s) => s,
        }
    }
}

/// The spec's text preparation, borrowing or using a stack buffer when possible.
pub(crate) fn prepare_inline(text: &str) -> PreparedText<'_> {
    let bytes = text.as_bytes();
    let Some(first) = bytes
        .iter()
        .position(|&b| matches!(b, b'\t' | b'\n' | 0x0c | b'\r'))
    else {
        return PreparedText::Borrowed(text);
    };
    if bytes.len() <= 256 {
        let mut buf = [0u8; 256];
        buf[..bytes.len()].copy_from_slice(bytes);
        for b in &mut buf[first..bytes.len()] {
            if matches!(*b, b'\t' | b'\n' | 0x0c | b'\r') {
                *b = b' ';
            }
        }
        return PreparedText::Inline(buf, bytes.len());
    }
    PreparedText::Owned(prepare(text))
}

/// The spec's text preparation: every ASCII whitespace character becomes a
/// space, and nothing collapses.
pub fn prepare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for (i, &b) in text.as_bytes().iter().enumerate() {
        if matches!(b, b'\t' | b'\n' | 0x0c | b'\r') {
            out.push_str(&text[start..i]);
            out.push(' ');
            start = i + 1;
        }
    }
    out.push_str(&text[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_family_lists_match_across_inline_storage_limits() {
        for len in [256, 257] {
            let text = format!("{}字\t", "a".repeat(len - 4));
            assert_eq!(prepare_inline(&text).as_str(), prepare(&text));
        }
        let font = parse(r"12px a,b,c,d,e,f,g,h,i\ j").unwrap();
        assert_eq!(font.family_list(), "a,b,c,d,e,f,g,h,i j");
    }

    #[test]
    fn relative_lengths_apply_the_unit_scale_before_rounding() {
        assert_eq!(length_px("5e-324ex", false), Some(f64::from_bits(5)));
        assert_eq!(
            length_px("-0em", false).unwrap().to_bits(),
            (-0.0f64).to_bits()
        );
    }

    #[test]
    fn the_shorthand_serialises_as_chrome_does() {
        let s = |v: &str| parse(v).map(|f| f.serialize());
        assert_eq!(s("bold 20px Arial").as_deref(), Some("bold 20px Arial"));
        assert_eq!(
            s("italic small-caps 700 15px/2 serif").as_deref(),
            Some("italic bold small-caps 15px serif")
        );
        assert_eq!(
            s("12pt Georgia, 'Times New Roman', serif").as_deref(),
            Some("16px Georgia, \"Times New Roman\", serif")
        );
        assert_eq!(s("2em serif").as_deref(), Some("20px serif"));
        assert_eq!(s("larger serif").as_deref(), Some("12px serif"));
        assert_eq!(
            s("bold italic 1.5rem \"Inter\"").as_deref(),
            Some("italic bold 15px Inter")
        );
        assert_eq!(
            s("condensed 12px sans-serif").as_deref(),
            Some("12px sans-serif")
        );
        assert_eq!(s("oblique 10deg 12px x").as_deref(), Some("12px x"));
        assert_eq!(s("oblique 12px x").as_deref(), Some("italic 12px x"));
        assert_eq!(s("oblique 14deg 12px x").as_deref(), Some("italic 12px x"));
        assert_eq!(
            s("normal normal 400 normal 12px a").as_deref(),
            Some("12px a")
        );
        assert_eq!(s("12px"), None);
        assert_eq!(s("bad"), None);
        assert_eq!(s("大 serif"), None);
        assert_eq!(s("12px 'serif'大"), None);
        assert_eq!(s("100 12px a").as_deref(), Some("100 12px a"));
        assert_eq!(s("x-small serif").as_deref(), Some("10px serif"));
        assert_eq!(s("12.5px a").as_deref(), Some("12.5px a"));
        assert_eq!(
            s("italic 12px 'My Font'").as_deref(),
            Some("italic 12px \"My Font\"")
        );
        assert_eq!(parse("condensed 12px a").unwrap().stretch, 75.0);
    }

    /// What Chrome 159 reads back. CSS Syntax 3 §4.3.13 gives a number's
    /// grammar, and a length of zero needs no unit (CSS Values 4 §6).
    #[test]
    fn the_shorthand_reads_and_writes_numbers_as_chrome_does() {
        for (font, want) in [
            ("0 serif", Some("0px serif")),
            ("-0 serif", Some("0px serif")),
            ("5 serif", None),
            ("1e2 12px a", Some("100 12px a")),
            ("500.6 12px a", Some("500 12px a")),
            ("1000.4 12px a", None),
            ("1.px a", None),
            ("100. 12px a", None),
            ("12px/1. a", None),
            ("oblique 10.deg 12px a", None),
            // Six significant digits of a float, a tie rounding up.
            ("10pt a", Some("13.3333px a")),
            ("smaller a", Some("8.33333px a")),
            ("100.0625px a", Some("100.063px a")),
            ("10.00005px a", Some("10px a")),
            ("9999.995px a", Some("10000px a")),
            ("0.00001234567px a", Some("0.0000123457px a")),
        ] {
            let got = parse(font).map(|f| f.serialize());
            assert_eq!(got.as_deref(), want, "{font}");
        }
        // The font still draws at the size given.
        assert!((parse("10pt a").unwrap().size - 40.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn metrics_follow_chrome_for_top_and_center() {
        // Chrome's 10px sans-serif on this Mac, "Hi there".
        let raw = RawMetrics {
            width: 23.0146484375,
            left: -0.7861328125 + 0.0,
            right: 24.080078125,
            ascent: 7.197265625,
            descent: 0.185546875,
            font_ascent: 10.0,
            font_descent: 2.0,
            em_ascent: 8.15625,
            em_descent: 1.84375,
            hanging: 8.0,
            ideographic: -2.0,
        };
        let m = metrics(&raw, 4, 0, false);
        assert!((m.font_bounding_box_ascent - 1.84375).abs() < 1e-9);
        assert!((m.alphabetic_baseline + 8.15625).abs() < 1e-9);
        assert!((m.hanging_baseline + 0.15625).abs() < 1e-9);
        assert!((m.ideographic_baseline + 10.15625).abs() < 1e-9);
        assert!((m.actual_bounding_box_right - (24.080078125 - 23.0146484375 / 2.0)).abs() < 1e-9);
    }

    /// CSS Fonts 4 §2.1.1's family names, read back as Chrome 159 writes them.
    #[test]
    fn family_names_are_read_and_written_as_chrome_does() {
        for (families, want) in [
            // Bare when one identifier, unless only its quotes keep it a name.
            (
                "'Arial', -a, _1, é, 'UI-Serif'",
                Some("Arial, -a, _1, é, UI-Serif"),
            ),
            (
                "SERIF, 'Serif', 'Math', 'inherit', 'Revert-Layer', 'default'",
                Some(r#"serif, "Serif", "Math", "inherit", "Revert-Layer", "default""#),
            ),
            ("--a, '-1a', '-', ''", Some(r#""--a", "-1a", "-", """#)),
            // A string ends at its quote or the input's end.
            ("'Open Sans", Some(r#""Open Sans""#)),
            (r"'a\'b'", Some(r#""a'b""#)),
            (r#""a\\b""#, Some(r#""a\\b""#)),
            (r"'\62 c', a\.b", Some(r#"bc, "a.b""#)),
            (r"\31 a, -\31 x, a\ b", Some(r#""1a", "-1x", "a b""#)),
            // A keyword is refused alone, and a generic one before other words.
            (
                "a inherit, inherit a, x serif, ui-serif x",
                Some(r#""a inherit", "inherit a", "x serif", "ui-serif x""#),
            ),
            ("inherit", None),
            ("revert-layer", None),
            ("serif x", None),
            ("a.b", None),
            ("a!b", None),
            ("3d", None),
            ("-1a", None),
            ("-", None),
            ("'a'b", None),
            ("'a'µ", None),
            ("a'b'", None),
            ("'a' 'b'", None),
        ] {
            let got = parse(&format!("12px {families}")).map(|f| f.serialize());
            let want = want.map(|w| format!("12px {w}"));
            assert_eq!(got, want, "{families}");
        }
    }

    #[test]
    fn a_size_is_held_to_ten_thousand_pixels() {
        let font = parse(r"2000em 'serif', a\.b").unwrap();
        assert_eq!(font.size, 10000.0);
        assert_eq!(font.family_list(), "serif,a.b");
        assert_eq!(parse("9999.5px a").unwrap().size, 9999.5);
    }
}
