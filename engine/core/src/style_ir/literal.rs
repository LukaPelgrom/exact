//! Compiles a literal operand to the exact fixed-point representation of its style row.
#[derive(Clone, Copy)]
pub enum Literal<'a> {
    Bool(bool),
    Number(f64),
    Str(&'a str),
}
use super::{Align, Direction, Display, FlexDirection, StylePropId as P, StyleValue as V};

impl FlexDirection {
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "row" => Self::Row,
            "column" => Self::Column,
            "row-reverse" => Self::RowReverse,
            "column-reverse" => Self::ColumnReverse,
            _ => return None,
        })
    }

    pub fn reversed(self) -> bool {
        matches!(self, Self::RowReverse | Self::ColumnReverse)
    }
}

/// Clear spellings a mounted row recognizes without the product's declaration table.
pub fn clears(text: &str) -> bool {
    matches!(text.trim(), "" | "inherit" | "unset" | "initial")
}

/// The selected product's additional typed constants, shared by its mounted rows.
pub trait Baked {
    fn get(
        &self,
        declaration: Option<u32>,
        property: P,
        written: bool,
        value: Literal<'_>,
    ) -> Option<V>;
    fn clears(
        &self,
        _declaration: Option<u32>,
        _property: P,
        _written: bool,
        _value: Literal<'_>,
    ) -> bool {
        false
    }
    fn paint(&self, declaration: u32, ordinal: u16, value: Literal<'_>) -> Option<u32>;
}

/// Preserve the point value for a property whose layout operand supports it.
pub fn fractional_points(property: P, points: f32) -> Option<V> {
    let value = V::Points(points.to_bits());
    property.accepts(value).then_some(value)
}

fn length(property: P, n: f64, signed: bool) -> Option<V> {
    let units = n * 64.;
    if (!signed && n < 0.) || !units.is_finite() || units.abs() > f64::from(i32::MAX) {
        return None;
    }
    let raw = units as i32;
    if units == f64::from(raw) {
        Some(V::Length(raw))
    } else {
        fractional_points(property, n as f32)
    }
}

/// Literal and bound pixel line heights use the same grid as measured text.
pub fn pixel_line_height(px: f32) -> Option<V> {
    crate::layout_seam::point_units(px).ok().map(V::Length)
}

fn text_number(number: &str) -> Option<f32> {
    // Rust accepts a trailing decimal point, including before an exponent. CSS requires a digit.
    if number.split(['e', 'E']).next()?.ends_with('.') {
        return None;
    }
    let n = number.parse::<f64>().ok()?;
    (n.abs() <= f64::from(f32::MAX)).then_some(n as f32)
}

/// A line height in rem, before the host supplies its body size.
pub fn rem_line_height(number: &str) -> Option<V> {
    let n = text_number(number)?;
    // The kernel first resolves relative lengths at the initial CSS font size.
    (n >= 0. && (n * 16.).is_finite()).then_some(V::Rem(n.to_bits()))
}

fn letter_spacing(text: &str) -> Option<V> {
    let css = text.trim_matches(['\t', '\n', '\u{c}', '\r', ' ']);
    if css.eq_ignore_ascii_case("normal") {
        return Some(V::Factor(0));
    }
    let units: [(&str, fn(u32) -> V); 3] = [("rem", V::Rem), ("em", V::Em), ("px", V::Factor)];
    for (unit, make) in units {
        if let Some((number, suffix)) = css.split_at_checked(css.len().saturating_sub(unit.len())) {
            if suffix.eq_ignore_ascii_case(unit) {
                return Some(make(text_number(number)?.to_bits()));
            }
        }
    }
    None
}

fn literal_colour(s: &str) -> Option<u32> {
    if s.eq_ignore_ascii_case("transparent") {
        return Some(0);
    }
    let hex = s.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(n << 8 | 255),
        8 => Some(n),
        _ => None,
    }
}

pub fn basis_points(s: &str) -> Option<i32> {
    let negative = s.starts_with('-');
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (mantissa, exponent) = match s.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i64>().ok()?),
        None => (s, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = || whole.bytes().chain(fraction.bytes());
    if (whole.is_empty() && fraction.is_empty()) || !digits().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let tail = digits().rev().take_while(|&b| b == b'0').count();
    let significant = whole.len() + fraction.len() - tail;
    if significant == 0 {
        return Some(0);
    }
    if negative {
        return None;
    }
    let shift = exponent
        .checked_add(2)?
        .checked_sub(i64::try_from(fraction.len()).ok()?)?
        .checked_add(i64::try_from(tail).ok()?)?;
    let scale = 10i32.checked_pow(u32::try_from(shift).ok()?)?;
    let base = digits().take(significant).try_fold(0i32, |n, b| {
        n.checked_mul(10)?.checked_add(i32::from(b - b'0'))
    })?;
    base.checked_mul(scale)
}

fn keyword(s: &str, words: &[&str]) -> Option<V> {
    words
        .iter()
        .position(|&word| word == s)
        .map(|i| V::Keyword(i as u16))
}

/// A literal's value where every link is held: what reads a plan to generate a
/// product's links, and no product, asks this.
pub fn value(property: P, value: Literal<'_>) -> Option<V> {
    value_in(property, value, Some(super::named::NAMED_STYLES))
}

/// A literal's value in a session: `names` is the named styles' link the session's
/// product holds, and a literal that names a text style has no value without it.
pub fn value_in(
    property: P,
    value: Literal<'_>,
    names: Option<super::named::NamedStyles>,
) -> Option<V> {
    let property = if property.scroll_margin() {
        P::MARGIN_TOP
    } else if property.scroll_spacing() {
        P::PAD_TOP
    } else {
        property
    };
    if property.border_style_side().is_some() {
        let Literal::Str(s) = value else {
            return None;
        };
        return keyword(s, &["none", "hidden", "solid", "inset", "dotted", "dashed"]);
    }
    if property.border_width_side().is_some() {
        let n = match value {
            Literal::Number(n) => n,
            Literal::Str("-exact-hairline") => return Some(V::Hairline),
            Literal::Str(s) if s.ends_with("rem") => {
                let n: f32 = s.strip_suffix("rem")?.parse().ok()?;
                return n.is_finite().then_some(V::Rem(n.to_bits()));
            }
            Literal::Str(s) => s.strip_suffix("px")?.parse().ok()?,
            _ => return None,
        };
        return (n >= 0. && (n as f32).is_finite()).then_some(V::Factor((n as f32).to_bits()));
    }
    let signed = property.margin_side().is_some()
        || matches!(property, P::LEFT | P::RIGHT | P::TOP | P::BOTTOM);
    let intrinsic = matches!(property, P::WIDTH | P::HEIGHT | P::FLEX_BASIS);
    let sizing = intrinsic || property.limit().is_some();
    let padding = property == P::PADDING || property.padding_side().is_some();
    match (property, value) {
        (P::SHORTHAND, Literal::Bool(value)) => Some(V::Keyword(u16::from(value))),
        (P::WEIGHT, Literal::Str("-exact-heading-title-weight")) => Some(V::HeadingWeight),
        (P::APPEARANCE, Literal::Str("auto")) => Some(V::Keyword(1)),
        (P::APPEARANCE, Literal::Str("none")) => Some(V::Keyword(2)),
        (P::TEXT_ALIGN, Literal::Str(s)) => ["left", "center", "right", "justify", "start", "end"]
            .iter()
            .position(|&v| v == s)
            .map(|i| V::Keyword(i as u16 + 1)),
        (P::WEIGHT, Literal::Str("normal")) => Some(V::Keyword(400)),
        (P::WEIGHT, Literal::Str("bold")) => Some(V::Keyword(700)),
        (P::WEIGHT, Literal::Str(s)) => s
            .parse::<u16>()
            .ok()
            .filter(|n| (1..=1000).contains(n))
            .map(V::Keyword),
        (P::WEIGHT, Literal::Number(n))
            if (1. ..=1000.).contains(&n) && n == f64::from(n as u16) =>
        {
            Some(V::Keyword(n as u16))
        }
        (P::FONT_SIZE, Literal::Str(s)) if s.trim_start().starts_with('-') => {
            names?.id(s).map(V::NamedFont)
        }
        (P::FONT_SIZE, Literal::Str(s)) if s.ends_with("em") && !s.ends_with("rem") => {
            let factor = s.strip_suffix("em")?.parse::<f32>().ok()?;
            (factor >= 0. && factor.is_finite()).then(|| V::Factor(factor.to_bits()))
        }
        (P::BOX_SIZING, Literal::Str("content-box")) | (P::POSITION, Literal::Str("static")) => {
            Some(V::Keyword(0))
        }
        (P::BOX_SIZING, Literal::Str("border-box")) | (P::POSITION, Literal::Str("relative")) => {
            Some(V::Keyword(1))
        }
        (P::POSITION, Literal::Str("absolute")) => Some(V::Keyword(2)),
        (P::POSITION, Literal::Str("sticky")) => Some(V::Keyword(3)),
        (P::LINE_CLAMP, Literal::Number(n)) if n == f64::from(n as u32) => {
            Some(V::Integer(n as u32))
        }
        (P::SHRINK | P::FLEX_GROW, Literal::Number(n)) if n >= 0. && (n as f32).is_finite() => {
            Some(V::Factor((n as f32).to_bits()))
        }
        (P::LINE_HEIGHT, Literal::Str(s)) => (names?.rem_line_height)(s.strip_suffix("rem")?),
        (_, value)
            if signed
                || sizing
                || padding
                || matches!(
                    property,
                    P::FONT_SIZE | P::ROW_GAP | P::COLUMN_GAP | P::GAP | P::BORDER
                ) =>
        {
            match value {
                Literal::Number(n) => length(property, n, signed),
                Literal::Str("auto") if signed || sizing => Some(V::Auto),
                Literal::Str(s) if (signed || sizing || padding) && s.ends_with('%') => {
                    basis_points(s.strip_suffix('%')?).map(V::Percent)
                }
                Literal::Str(s) if s.ends_with("rem") => {
                    let n: f32 = s.strip_suffix("rem")?.parse().ok()?;
                    (n.is_finite() && (signed || n >= 0.)).then_some(V::Rem(n.to_bits()))
                }
                Literal::Str(s) if intrinsic && !s.ends_with("px") => {
                    ["min-content", "max-content", "fit-content"]
                        .iter()
                        .position(|w| s.trim().eq_ignore_ascii_case(w))
                        .map(|i| V::Keyword(i as u16))
                }
                Literal::Str(s) => length(property, s.strip_suffix("px")?.parse().ok()?, signed),
                Literal::Bool(_) => None,
            }
        }
        (P::LETTER_SPACING, Literal::Number(n)) if (n as f32).is_finite() => {
            Some(V::Factor((n as f32).to_bits()))
        }
        (P::LETTER_SPACING, Literal::Str(s)) => letter_spacing(s),
        (P::COLOR, Literal::Str(s)) => {
            if let Some(c) = literal_colour(s) {
                return Some(V::Color(c));
            }
            let (light, dark) = s
                .strip_prefix("light-dark(")?
                .strip_suffix(')')?
                .split_once(',')?;
            Some(V::ColorPair([
                literal_colour(light.trim())?,
                literal_colour(dark.trim())?,
            ]))
        }
        (P::DISPLAY, Literal::Str(s)) => Some(V::Display(match s {
            "block" => Display::Block,
            "flex" => Display::Flex,
            "none" => Display::None,
            "grid" => Display::Grid,
            _ => return None,
        })),
        (P::FLEX_DIRECTION, Literal::Str(s)) => FlexDirection::from_word(s).map(V::FlexDirection),
        (P::DIRECTION, Literal::Str(s)) => Some(V::Direction(match s {
            "ltr" => Direction::Ltr,
            "rtl" => Direction::Rtl,
            _ => return None,
        })),
        (P::JUSTIFY | P::ALIGN_CONTENT, Literal::Str(s)) => keyword(
            s,
            &[
                "normal",
                "start",
                "end",
                "center",
                "flex-start",
                "flex-end",
                "space-between",
                "space-around",
                "space-evenly",
                "stretch",
            ],
        ),
        (P::ALIGN_SELF | P::JUSTIFY_ITEMS, Literal::Str(s)) => [
            "auto",
            "normal",
            "start",
            "end",
            "center",
            "flex-start",
            "flex-end",
            "stretch",
            "baseline",
        ]
        .iter()
        .position(|&v| v == s)
        .filter(|&i| property == P::ALIGN_SELF || i != 0)
        .map(|v| V::Keyword(v as u16)),
        (P::OVERFLOW_X | P::OVERFLOW_Y, Literal::Str(s)) => {
            keyword(s, &["visible", "hidden", "scroll", "auto", "clip"])
        }
        (P::WRAP, Literal::Str(s)) => keyword(s, &["nowrap", "wrap", "wrap-reverse"]),
        (P::ALIGN, Literal::Str(s)) => Some(V::Align(match s {
            "start" => Align::Start,
            "flex-start" => Align::FlexStart,
            "end" => Align::End,
            "flex-end" => Align::FlexEnd,
            "center" => Align::Center,
            "normal" | "stretch" => Align::Stretch,
            "baseline" => Align::Baseline,
            _ => return None,
        })),
        (P::WHITE_SPACE, Literal::Str(s)) => {
            keyword(s, &["normal", "pre-wrap", "nowrap", "pre-line", "pre"])
        }
        (P::TEXT_OVERFLOW, Literal::Str(s)) => keyword(s, &["clip", "ellipsis"]),
        (P::TEXT_DECORATION_LINE, Literal::Str(s)) => match s {
            "none" => Some(V::Keyword(0)),
            "underline" => Some(V::Keyword(1)),
            "line-through" => Some(V::Keyword(2)),
            "underline line-through" | "line-through underline" => Some(V::Keyword(3)),
            _ => None,
        },
        (P::OPACITY, Literal::Number(n)) if (0.0..=1.0).contains(&n) => {
            Some(V::Factor((n as f32).to_bits()))
        }
        (P::OPACITY, Literal::Str(s)) => {
            let n = s.parse::<f32>().ok()?;
            (n.is_finite() && (0.0..=1.0).contains(&n)).then_some(V::Factor(n.to_bits()))
        }
        (P::CONTROL_SIZE, Literal::Str(s)) => Some(V::Keyword(match s {
            "mini" => 1,
            "small" => 2,
            // Named state and derives keep their authored strings.
            "medium" | "regular" => 3,
            "large" => 4,
            _ => return None,
        })),
        (P::CONTROL_CORNER_STYLE, Literal::Str(s)) => {
            ["dynamic", "small", "medium", "large", "capsule"]
                .iter()
                .position(|&word| word == s)
                .map(|i| V::Keyword(i as u16 + 1))
        }
        (P::FIELD_SIZING, Literal::Str(s)) => keyword(s, &["fixed", "content"]),
        (P::SCROLLBAR_WIDTH, Literal::Str(s)) => scrollbar_width(s).map(V::Keyword),
        (P::SCROLL_SNAP_TYPE, Literal::Str(s)) => scroll_snap_type(s).map(V::Keyword),
        (P::SCROLL_SNAP_STOP, Literal::Str(s)) => keyword(s, &["normal", "always"]),
        (P::SCROLL_SNAP_ALIGN, Literal::Str(s)) => scroll_snap_align(s).map(V::Keyword),
        (P::ASPECT_RATIO, Literal::Number(n)) if n.is_finite() && n >= 0. => {
            Some(V::Ratio(ratio_bits(n, 1.)))
        }
        (P::ASPECT_RATIO, Literal::Str(s)) => aspect_ratio(s),
        (P::OVERFLOW_WRAP, Literal::Str(s)) => keyword(s, &["normal", "break-word", "anywhere"]),
        (P::HYPHENS, Literal::Str(s)) => keyword(s, &["none", "manual", "auto"]),
        (P::TEXT_BOX_TRIM, Literal::Str(s)) => {
            keyword(s, &["none", "trim-start", "trim-end", "trim-both"])
        }
        (P::TEXT_BOX_EDGE, Literal::Str(s)) => keyword(
            s,
            &[
                "auto",
                "text",
                "cap",
                "ex",
                "text-alphabetic",
                "cap-alphabetic",
                "ex-alphabetic",
            ],
        ),
        (P::TEXT_WRAP_STYLE, Literal::Str(s)) => keyword(s, &["auto", "balance"]),
        (P::TEXT_TRANSFORM, Literal::Str(s)) => {
            keyword(s, &["none", "uppercase", "lowercase", "capitalize"])
        }
        (P::FONT_FAMILY, Literal::Str(s)) => keyword(
            s.trim(),
            &[
                "system-ui",
                "ui-sans-serif",
                "sans-serif",
                "ui-serif",
                "serif",
                "ui-monospace",
                "monospace",
                "ui-rounded",
            ],
        ),
        _ => None,
    }
}

/// CSS Scrollbars 1 width in schema order.
pub fn scrollbar_width(word: &str) -> Option<u16> {
    match word {
        "auto" => Some(0),
        "thin" => Some(1),
        "none" => Some(2),
        _ => None,
    }
}

/// CSS Scroll Snap 1 §5.1 `scroll-snap-type` as schema discriminant `0..=6`.
pub fn scroll_snap_type(s: &str) -> Option<u16> {
    let mut parts = s.split_ascii_whitespace();
    let first = parts.next()?;
    let second = parts.next();
    if parts.next().is_some() {
        return None;
    }
    if first.eq_ignore_ascii_case("none") && second.is_none() {
        return Some(0);
    }
    let axis = ["x", "y", "both"]
        .iter()
        .position(|k| first.eq_ignore_ascii_case(k))? as u16
        + 1;
    match second {
        None => Some(axis + 3),
        Some(w) if w.eq_ignore_ascii_case("proximity") => Some(axis + 3),
        Some(w) if w.eq_ignore_ascii_case("mandatory") => Some(axis),
        _ => None,
    }
}

/// CSS Scroll Snap 1 §6.1 `scroll-snap-align` as schema discriminant `0..=15`.
pub fn scroll_snap_align(s: &str) -> Option<u16> {
    let word = |w: &str| {
        ["none", "start", "end", "center"]
            .iter()
            .position(|k| w.eq_ignore_ascii_case(k))
            .map(|i| i as u8)
    };
    let mut parts = s.split_ascii_whitespace();
    let block = word(parts.next()?)?;
    let inline = match parts.next() {
        Some(w) => word(w)?,
        None => block,
    };
    if parts.next().is_some() {
        return None;
    }
    SNAP_ALIGN_TABLE
        .iter()
        .position(|&pair| pair == (block, inline))
        .map(|i| i as u16)
}

// Keep a decimal ratio such as 1.4 as 14 / 10 when both scaled
// components fit exactly. Rounding it down to f32 before the layout
// quotient can lose a layout unit on every card in a row.
fn ratio_bits(w: f64, h: f64) -> [u32; 2] {
    let original = [w as f32, h as f32];
    if f64::from(original[0]) != w || f64::from(original[1]) != h {
        let mut scale = 10.;
        while w.max(h) * scale <= f64::from(f32::MAX) {
            let pair = [(w * scale) as f32, (h * scale) as f32];
            // Large finite floats are already integral. Dividing back
            // rejects rounded integers as well as overflow.
            if pair
                .into_iter()
                .all(|n| n >= 16_777_216. || n == (n as u32) as f32)
                && f64::from(pair[0]) / scale == w
                && f64::from(pair[1]) / scale == h
            {
                return pair.map(f32::to_bits);
            }
            scale *= 10.;
        }
    }
    original.map(f32::to_bits)
}

/// CSS Box Sizing 4 `aspect-ratio`: `auto || <ratio>`.
fn aspect_ratio<'a>(css: &'a str) -> Option<super::StyleValue> {
    let mut parts = [""; 6];
    let mut len = 0usize;
    let mut push = |tok: &'a str| -> Option<()> {
        *parts.get_mut(len)? = tok;
        len += 1;
        Some(())
    };
    for mut rest in css.split_ascii_whitespace() {
        while !rest.is_empty() {
            if let Some((head, tail)) = rest.split_once('/') {
                if !head.is_empty() {
                    push(head)?;
                }
                push("/")?;
                rest = tail;
            } else {
                push(rest)?;
                break;
            }
        }
    }
    let number = |s: &str| {
        s.parse::<f64>()
            .ok()
            .filter(|n| (*n as f32).is_finite() && *n >= 0.0)
    };
    let mut i = 0;
    let (mut auto, mut ratio) = (false, None);
    while i < len {
        let token = parts[i];
        i += 1;
        if token.eq_ignore_ascii_case("auto") {
            if auto {
                return None;
            }
            auto = true;
            continue;
        }
        if ratio.is_some() {
            return None;
        }
        let w = number(token)?;
        let h = if i < len && parts[i] == "/" {
            i += 1;
            let next = *parts.get(i).filter(|_| i < len)?;
            i += 1;
            number(next)?
        } else {
            1.0
        };
        ratio = Some(ratio_bits(w, h));
    }
    match (auto, ratio) {
        (true, None) => Some(super::StyleValue::Auto),
        (false, Some(pair)) => Some(super::StyleValue::Ratio(pair)),
        (true, Some(pair)) => Some(super::StyleValue::AutoRatio(pair)),
        (false, None) => None,
    }
}

pub const SNAP_STOP_ALWAYS: u8 = 1 << 3;

/// `(snap_x, snap_y, mandatory)` from the type bits of the packed snap state.
pub fn scroll_snap_type_axes(code: u8) -> (bool, bool, bool) {
    let code = code & 7;
    (
        matches!(code, 1 | 3 | 4 | 6),
        matches!(code, 2 | 3 | 5 | 6),
        matches!(code, 1..=3),
    )
}

const SNAP_ALIGN_TABLE: [(u8, u8); 16] = [
    (0, 0),
    (1, 1),
    (2, 2),
    (3, 3),
    (0, 1),
    (0, 2),
    (0, 3),
    (1, 0),
    (1, 2),
    (1, 3),
    (2, 0),
    (2, 1),
    (2, 3),
    (3, 0),
    (3, 1),
    (3, 2),
];

/// Alignment along `vertical` (block) or horizontal (inline): `0=none, 1=start, 2=end, 3=center`.
pub fn scroll_snap_align_along(code: u8, vertical: bool) -> u8 {
    let (block, inline) = SNAP_ALIGN_TABLE[(code as usize).min(15)];
    if vertical {
        block
    } else {
        inline
    }
}
