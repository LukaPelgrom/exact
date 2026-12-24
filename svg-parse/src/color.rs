//! Packed sRGB colour parsing, `light-dark()`, and SVG paint grammar
//! (P11, LLP 1221.000 D2.1).

use crate::ids::COLOR_ROLES;

/// Pack `r, g, b, a` channels into `0xRRGGBBAA`.
#[inline]
pub const fn pack_rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | a as u32
}

/// Parse CSS hex notation: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`.
pub fn parse_hex(text: &str) -> Option<u32> {
    let d = |b: u8| (b as char).to_digit(16).map(|n| n as u8);
    let p = |hi, lo| Some((d(hi)? << 4) | d(lo)?);
    let (r, g, b, a) = match *text.strip_prefix('#')?.as_bytes() {
        [r, g, b] => (d(r)? * 17, d(g)? * 17, d(b)? * 17, 255),
        [r, g, b, a] => (d(r)? * 17, d(g)? * 17, d(b)? * 17, d(a)? * 17),
        [r0, r1, g0, g1, b0, b1] => (p(r0, r1)?, p(g0, g1)?, p(b0, b1)?, 255),
        [r0, r1, g0, g1, b0, b1, a0, a1] => (p(r0, r1)?, p(g0, g1)?, p(b0, b1)?, p(a0, a1)?),
        _ => return None,
    };
    Some(pack_rgba(r, g, b, a))
}

/// Parse a legacy 8-bit sRGB CSS colour: hex, `rgb()`, `hsl()`, `hwb()`,
/// named colours, or `transparent`.
pub fn parse_srgb(text: &str) -> Option<u32> {
    match classify_branch(text)? {
        ParsedColor::Fixed(color) => Some(color),
        _ => None,
    }
}

/// The comma between two colours, not one inside an `rgb(...)`.
pub fn top_level_comma(inner: &str) -> Option<usize> {
    let mut depth = 0usize;
    inner.bytes().position(|b| {
        if b == b'(' {
            depth += 1;
        } else if b == b')' {
            depth = depth.saturating_sub(1);
        }
        b == b',' && depth == 0
    })
}

/// The text inside `light-dark(…)`, its name in any ASCII case as CSS reads
/// a function's name (CSS Syntax 3 §4.3.4).
pub fn light_dark_args(text: &str) -> Option<&str> {
    let head = text
        .get(..11)
        .filter(|h| h.eq_ignore_ascii_case("light-dark("))?;
    text[head.len()..].strip_suffix(')')
}

/// A parsed SVG colour value for build-time vector lowering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedColor {
    /// One fixed sRGB `0xRRGGBBAA` colour.
    Fixed(u32),
    /// `light-dark(light, dark)` pair of sRGB `0xRRGGBBAA` colours.
    LightDark(u32, u32),
    /// A CSS role, platform colour, profiled colour, or wide-gamut space that
    /// static vector records refuse.
    Unsupported(&'static str),
}

/// Parse a colour value including `light-dark()` and explicit classification of
/// roles, platform colours, and wide-gamut forms.
pub fn parse_color_value(text: &str) -> Option<ParsedColor> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.as_bytes()[0] == b'#' {
        return parse_hex(trimmed).map(ParsedColor::Fixed);
    }
    if trimmed.ends_with(')') {
        if trimmed.starts_with("-exact-platform-color(") {
            return Some(ParsedColor::Unsupported("platform"));
        }
        if trimmed
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("color(--"))
        {
            return Some(ParsedColor::Unsupported("profiled"));
        }
        if let Some(inner) = light_dark_args(trimmed) {
            let comma = top_level_comma(inner)?;
            return Some(
                match (
                    classify_branch(&inner[..comma])?,
                    classify_branch(&inner[comma + 1..])?,
                ) {
                    (ParsedColor::Fixed(a), ParsedColor::Fixed(b)) => ParsedColor::LightDark(a, b),
                    _ => ParsedColor::Unsupported("wide-gamut"),
                },
            );
        }
    } else if COLOR_ROLES.contains(&trimmed) {
        return Some(ParsedColor::Unsupported("role"));
    }
    classify_branch(trimmed)
}

fn classify_branch(text: &str) -> Option<ParsedColor> {
    let text = text.trim();
    if text.starts_with('#') {
        return parse_hex(text).map(ParsedColor::Fixed);
    }
    if text.eq_ignore_ascii_case("transparent") {
        return Some(ParsedColor::Fixed(0));
    }
    Some(match exact_color::parse(text)? {
        exact_color::Parsed::Legacy(c, _) => {
            ParsedColor::Fixed(pack_rgba(c.r, c.g, c.b, (c.a * 255.0).round() as u8))
        }
        _ => ParsedColor::Unsupported("wide-gamut"),
    })
}

/// SVG paint syntax (`none`, `currentColor`, `url(#id)`, or a colour).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgPaint {
    None,
    CurrentColor,
    Color(ParsedColor),
    Url(String),
}

impl SvgPaint {
    /// Parse CSS/SVG paint grammar matching `exact-kernel`'s subset.
    pub fn parse(css: &str) -> Option<SvgPaint> {
        let t = css.trim();
        if t.starts_with('#') {
            return parse_hex(t).map(|c| SvgPaint::Color(ParsedColor::Fixed(c)));
        }
        if t.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("url(")) {
            let close = t.find(')')?;
            let inner = t[4..close].trim().trim_matches(|c| c == '"' || c == '\'');
            let id = inner.strip_prefix('#').filter(|id| !id.is_empty())?;
            let rest = t[close + 1..].trim();
            if !rest.is_empty() && Self::parse_non_url(rest).is_none() {
                return None;
            }
            return Some(SvgPaint::Url(id.into()));
        }
        Self::parse_non_url(t)
    }

    fn parse_non_url(t: &str) -> Option<SvgPaint> {
        if t.eq_ignore_ascii_case("none") {
            Some(SvgPaint::None)
        } else if t.eq_ignore_ascii_case("currentcolor") {
            Some(SvgPaint::CurrentColor)
        } else {
            parse_color_value(t).map(SvgPaint::Color)
        }
    }
}
