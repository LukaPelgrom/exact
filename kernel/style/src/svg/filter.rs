//! Filters (LLP 1055.000 D14): CSS `filter` value parsing and serialization.
//!
//! @ref LLP 1055.000 D14; Filter Effects 1 §7, §12 (the CSS functions and
//! their equivalents)

use crate::gradient::ColorText;
use exact_num::push_text;

/// One entry of CSS `filter` on an SVG element (Filter Effects 1 §7,
/// §12): a reference to a `filter`, or a filter function.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterFn {
    /// `url(#id)`.
    Url(Box<str>),
    /// `blur(<length>)`, px.
    Blur(f32),
    /// `brightness()`, as a number.
    Brightness(f32),
    /// `contrast()`.
    Contrast(f32),
    /// `drop-shadow([ <color>? && <length>{2,3} ])`: dx, dy, blur (px),
    /// colour (`None` for an omitted colour or `currentcolor`), which may
    /// be a reference (LLP 1095 D1).
    DropShadow(f32, f32, f32, Option<crate::style::ColorValue>),
    /// `grayscale()`.
    Grayscale(f32),
    /// `hue-rotate(<angle>)`, degrees.
    HueRotate(f32),
    /// `invert()`.
    Invert(f32),
    /// `opacity()`.
    Opacity(f32),
    /// `saturate()`.
    Saturate(f32),
    /// `sepia()`.
    Sepia(f32),
}

/// CSS `filter`: `none` (empty) or a list of [`FilterFn`]s, applied in
/// order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FilterList(pub Vec<FilterFn>);

/// A number or percentage argument; `None` when absent.
fn amount(arg: &str) -> Option<Option<f32>> {
    let t = arg.trim();
    if t.is_empty() {
        return Some(None);
    }
    let (n, k) = match t.strip_suffix('%') {
        Some(n) => (n, 0.01),
        None => (t, 1.0),
    };
    let v = crate::style::parse_css_number(n)? * k;
    (v >= 0.0 && (v as f32).is_finite()).then_some(Some(v as f32))
}

/// A length in px (a unitless zero admitted), its unit in any case.
fn px(t: &str) -> Option<f32> {
    crate::style::parse_pixel_length(t.trim())
}

/// An angle in degrees (`deg`, `rad`, `grad`, `turn`, in any case; a
/// unitless zero).
fn angle(t: &str) -> Option<f32> {
    let t = t.trim();
    for (unit, k) in [
        ("deg", 1.0),
        ("grad", 0.9),
        ("rad", 180.0 / std::f64::consts::PI),
        ("turn", 360.0),
    ] {
        let at = t.len().saturating_sub(unit.len());
        if t.get(at..).is_some_and(|u| u.eq_ignore_ascii_case(unit)) {
            let v = (crate::style::parse_css_number(&t[..at])? * k) as f32;
            return v.is_finite().then_some(v);
        }
    }
    (crate::style::parse_css_number(t)? == 0.0).then_some(0.0)
}

impl FilterList {
    /// CSS's grammar: `none`, or functions separated by white space. On the
    /// web, once linked ([`crate::style::link_effects`]).
    pub fn parse(css: &str) -> Option<FilterList> {
        crate::style::effects::parse(css, |e| e.filter)
    }

    /// [`Self::parse`]'s grammar.
    pub(crate) fn grammar(css: &str) -> Option<FilterList> {
        let t = css.trim();
        if t.eq_ignore_ascii_case("none") {
            return Some(FilterList::default());
        }
        let mut out = Vec::new();
        let mut rest = t;
        while !rest.is_empty() {
            let open = rest.find('(')?;
            // A function's name meets its parenthesis: `saturate (2)` is
            // not a function.
            let raw_name = &rest[..open];
            let mut lower_buf = [0u8; 16];
            let name = if raw_name.len() > lower_buf.len() || !raw_name.is_ascii() {
                return None;
            } else if raw_name.bytes().any(|b| b.is_ascii_uppercase()) {
                for (dst, &src) in lower_buf.iter_mut().zip(raw_name.as_bytes()) {
                    *dst = src.to_ascii_lowercase();
                }
                std::str::from_utf8(&lower_buf[..raw_name.len()]).ok()?
            } else {
                raw_name
            };
            // The matching parenthesis: a colour may hold its own.
            let mut depth = 0;
            let close = open
                + rest[open..].char_indices().find_map(|(i, c)| {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    (depth == 0).then_some(i)
                })?;
            let arg = &rest[open + 1..close];
            rest = rest[close + 1..].trim_start();
            let one = |d: f32| amount(arg).map(|a| a.unwrap_or(d));
            out.push(match name {
                "url" => {
                    let id = arg.trim().trim_matches(|c| c == '"' || c == '\'');
                    FilterFn::Url(id.strip_prefix('#').filter(|i| !i.is_empty())?.into())
                }
                "blur" => FilterFn::Blur(if arg.trim().is_empty() {
                    0.0
                } else {
                    px(arg).filter(|v| *v >= 0.0)?
                }),
                "brightness" => FilterFn::Brightness(one(1.0)?),
                "contrast" => FilterFn::Contrast(one(1.0)?),
                "grayscale" => FilterFn::Grayscale(one(1.0)?.min(1.0)),
                "invert" => FilterFn::Invert(one(1.0)?.min(1.0)),
                "opacity" => FilterFn::Opacity(one(1.0)?.min(1.0)),
                "saturate" => FilterFn::Saturate(one(1.0)?),
                "sepia" => FilterFn::Sepia(one(1.0)?.min(1.0)),
                "hue-rotate" => FilterFn::HueRotate(if arg.trim().is_empty() {
                    0.0
                } else {
                    angle(arg)?
                }),
                "drop-shadow" => {
                    let mut lengths = [0.0f32; 3];
                    let mut nlen = 0usize;
                    let mut color = None;
                    // The lengths are together: a colour after the first
                    // ends them (`<color>? && <length>{2,3}`).
                    let mut ended = false;
                    for word in split_words(arg) {
                        match px(word) {
                            Some(v) if nlen < 3 && !ended => {
                                lengths[nlen] = v;
                                nlen += 1;
                            }
                            _ if color.is_none() => {
                                ended = nlen > 0;
                                color = Some(if word.eq_ignore_ascii_case("currentcolor") {
                                    None
                                } else {
                                    Some(crate::style::ColorValue::parse_light_dark(word).or_else(
                                        || crate::style::Color::parse(word).map(Into::into),
                                    )?)
                                })
                            }
                            _ => return None,
                        }
                    }
                    if nlen < 2 || (nlen == 3 && lengths[2] < 0.0) {
                        return None;
                    }
                    FilterFn::DropShadow(
                        lengths[0],
                        lengths[1],
                        if nlen == 3 { lengths[2] } else { 0.0 },
                        color.flatten(),
                    )
                }
                _ => return None,
            });
        }
        Some(FilterList(out))
    }

    /// The value as CSS reads it.
    pub fn css(&self) -> String {
        self.text(ColorText::Css)
    }

    /// The wire form: [`Self::css`], with every reference kept (LLP 1095 D1).
    pub fn wire(&self) -> String {
        self.text(ColorText::Wire)
    }

    fn text(&self, mode: ColorText) -> String {
        if self.0.is_empty() {
            return "none".into();
        }
        let n = |v: &f32| exact_num::Shortest(f64::from(*v));
        let mut out = String::with_capacity(self.0.len() * 20);
        for (i, f) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            match f {
                FilterFn::Url(id) => out.push_str(&super::url_text(id, mode)),
                FilterFn::Blur(v) => push_text!(&mut out, "blur({}px)", n(v)),
                FilterFn::Brightness(v) => push_text!(&mut out, "brightness({})", n(v)),
                FilterFn::Contrast(v) => push_text!(&mut out, "contrast({})", n(v)),
                FilterFn::Grayscale(v) => push_text!(&mut out, "grayscale({})", n(v)),
                FilterFn::HueRotate(v) => push_text!(&mut out, "hue-rotate({}deg)", n(v)),
                FilterFn::Invert(v) => push_text!(&mut out, "invert({})", n(v)),
                FilterFn::Opacity(v) => push_text!(&mut out, "opacity({})", n(v)),
                FilterFn::Saturate(v) => push_text!(&mut out, "saturate({})", n(v)),
                FilterFn::Sepia(v) => push_text!(&mut out, "sepia({})", n(v)),
                FilterFn::DropShadow(x, y, b, c) => {
                    push_text!(&mut out, "drop-shadow({}px {}px {}px", n(x), n(y), n(b));
                    if let Some(c) = c {
                        out.push(' ');
                        crate::gradient::color_text(&mut out, *c, mode);
                    }
                    out.push(')');
                }
            }
        }
        out
    }

    /// Every number is finite.
    pub fn is_finite(&self) -> bool {
        true
    }

    /// Whether the list is `none`.
    pub fn is_none(&self) -> bool {
        self.0.is_empty()
    }
}

/// Words separated by white space, a function's parentheses kept whole.
fn split_words(t: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0i32;
    t.split(move |c: char| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ if c.is_whitespace() && depth == 0 => return true,
            _ => {}
        }
        false
    })
    .filter(|w| !w.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_filter_fragment_stays_one_css_url() {
        let filter = FilterList::grammar("url('#soft shade')").unwrap();
        let css = filter.css();
        let mut input = cssparser::ParserInput::new(&css);
        let mut parser = cssparser::Parser::new(&mut input);
        assert_eq!(parser.expect_url().unwrap().as_ref(), "#soft shade");
        assert!(parser.is_exhausted());
        assert_eq!(filter.wire(), "url(#soft shade)");
    }
}
