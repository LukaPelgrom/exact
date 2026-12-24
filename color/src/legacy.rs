//! CSS sRGB shared by colour folding and the no_std open style reader.
#[path = "named.rs"]
mod named;

use exact_num::css_f64 as number;

/// A legacy colour: sRGB channels 0–255 and alpha 0–1, non-premultiplied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba8 {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 0–1.
    pub a: f64,
}

pub(super) fn ascii_key<'a>(text: &str, buffer: &'a mut [u8]) -> Option<&'a [u8]> {
    let key = buffer.get_mut(..text.len())?;
    key.copy_from_slice(text.as_bytes());
    key.make_ascii_lowercase();
    Some(key)
}

/// A colour written without a function.
pub(super) fn simple(s: &str) -> Option<Rgba8> {
    if let Some(hex) = s.strip_prefix('#') {
        return hex_color(hex);
    }
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Rgba8 {
            r: 0,
            g: 0,
            b: 0,
            a: 0.0,
        });
    }
    named::named(s).map(|[r, g, b]| Rgba8 { r, g, b, a: 1.0 })
}

const HEX: [u8; 256] = {
    let mut t = [0xFF; 256];
    let mut i = 0;
    while i < 10 {
        t[(b'0' + i) as usize] = i;
        i += 1;
    }
    let mut j = 0;
    while j < 6 {
        t[(b'a' + j) as usize] = 10 + j;
        t[(b'A' + j) as usize] = 10 + j;
        j += 1;
    }
    t
};

pub(super) fn hex_color(hex: &str) -> Option<Rgba8> {
    fn digits<const N: usize>(bytes: [u8; N]) -> Option<[u8; N]> {
        let values = bytes.map(|byte| HEX[byte as usize]);
        (values.iter().fold(0, |bits, n| bits | n) < 16).then_some(values)
    }
    let [r, g, b, a] = match *hex.as_bytes() {
        [r, g, b] => digits([r, g, b, b'f'])?.map(|v| v * 17),
        [r, g, b, a] => digits([r, g, b, a])?.map(|v| v * 17),
        [r0, r1, g0, g1, b0, b1, ..] => {
            let (a0, a1) = match hex.as_bytes()[6..] {
                [] => (b'f', b'f'),
                [a0, a1] => (a0, a1),
                _ => return None,
            };
            let d = digits([r0, r1, g0, g1, b0, b1, a0, a1])?;
            [0, 2, 4, 6].map(|i| (d[i] << 4) | d[i + 1])
        }
        _ => return None,
    };
    Some(Rgba8 {
        r,
        g,
        b,
        a: f64::from(a) / 255.0,
    })
}

const POW10: [f64; 16] = [
    1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
];

/// With at most 15 digits both operands of the division are exact in binary64.
#[inline]
pub(super) fn css_number(word: &str) -> Option<f64> {
    let (negative, body) = match word.as_bytes() {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        bytes => (false, bytes),
    };
    let mut mantissa = 0u64;
    let mut digits = 0;
    let mut point = None;
    for &b in body {
        match b {
            b'0'..=b'9' if digits < 15 => {
                mantissa = mantissa * 10 + u64::from(b - b'0');
                digits += 1;
            }
            b'.' if point.is_none() => point = Some(digits),
            _ => return number(word),
        }
    }
    if digits == 0 || point == Some(digits) {
        return None;
    }
    let value = mantissa as f64 / POW10[digits - point.unwrap_or(digits)];
    Some(if negative { -value } else { value })
}

/// A component; an angle is in degrees. Only a hue takes an angle (Chrome
/// drops `rgb(90deg 0 0)`).
#[derive(Debug, Clone, Copy)]
pub(super) enum Arg {
    None,
    Num(f64),
    Pct(f64),
    Angle(f64),
}

/// Split off an angle unit and return the numeric token and its scale in degrees.
#[inline]
pub fn angle_unit(t: &str) -> Option<(&str, f64)> {
    let (unit, scale) = match *t.as_bytes().last()? | 0x20 {
        b'g' => ("deg", 1.0),
        b'd' if t.len() >= 4 && (t.as_bytes()[t.len() - 4] | 0x20) == b'g' => ("grad", 0.9),
        b'd' => ("rad", 180.0 / core::f64::consts::PI),
        b'n' => ("turn", 360.0),
        _ => return None,
    };
    let (value, suffix) = t.split_at_checked(t.len().checked_sub(unit.len())?)?;
    suffix.eq_ignore_ascii_case(unit).then_some((value, scale))
}

pub(super) fn component(t: &str) -> Option<Arg> {
    let last = *t.as_bytes().last()?;
    if last == b'%' {
        return css_number(&t[..t.len() - 1]).map(Arg::Pct);
    }
    if last.is_ascii_alphabetic() {
        if t.len() == 4 && t.eq_ignore_ascii_case("none") {
            return Some(Arg::None);
        }
        let (value, scale) = angle_unit(t)?;
        return css_number(value).map(|v| Arg::Angle(v * scale));
    }
    css_number(t).map(Arg::Num)
}

/// CSS's white space: a space, a tab or a newline, of which `\r` and `\f`
/// are two (CSS Syntax 3 §3.3, §4.2), not every Unicode space.
#[allow(dead_code)]
pub(super) const SPACE: [char; 5] = [' ', '\t', '\n', '\r', '\x0c'];

#[inline]
pub(super) const fn is_css_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

#[inline]
pub(super) fn trim(s: &str) -> &str {
    let s = trim_start(s);
    let mut end = s.len();
    while end > 0 && is_css_space(s.as_bytes()[end - 1]) {
        end -= 1;
    }
    &s[..end]
}

#[inline]
pub(super) fn trim_start(s: &str) -> &str {
    let b = s.as_bytes();
    let mut start = 0;
    while start < b.len() && is_css_space(b[start]) {
        start += 1;
    }
    &s[start..]
}

/// The words of `s` between CSS's white space.
pub(super) fn words(s: &str) -> impl Iterator<Item = &str> {
    let bytes = s.as_bytes();
    let mut i = 0;
    core::iter::from_fn(move || {
        while i < bytes.len() && is_css_space(bytes[i]) {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let start = i;
        while i < bytes.len() && !is_css_space(bytes[i]) {
            i += 1;
        }
        Some(&s[start..i])
    })
}

/// `a, b, c[, d]` or `a b c [/ d]`, plus whether comma-separated legacy syntax was used.
pub(super) fn args_kind(body: &str) -> Option<([&str; 3], Option<&str>, bool)> {
    let body = trim(body);
    if body.as_bytes().contains(&b',') {
        let mut parts = body.split(',').map(trim);
        let channels = [parts.next()?, parts.next()?, parts.next()?];
        let alpha = parts.next();
        // Comma-separated syntax takes no `none` or slash (CSS Color 4 §4.1.2).
        if parts.next().is_some()
            || channels.into_iter().chain(alpha).any(|p| {
                let pb = p.as_bytes();
                pb.is_empty()
                    || pb.contains(&b' ')
                    || pb.contains(&b'/')
                    || p.eq_ignore_ascii_case("none")
            })
        {
            return None;
        }
        return Some((channels, alpha, true));
    }
    let (main, alpha) = match body.split_once('/') {
        Some((m, a)) => (m, Some(trim(a))),
        None => (body, None),
    };
    let mut parts = words(main);
    let channels = [parts.next()?, parts.next()?, parts.next()?];
    (parts.next().is_none() && alpha != Some("")).then_some((channels, alpha, false))
}

/// `a, b, c[, d]` or `a b c [/ d]`.
#[allow(dead_code)]
pub(super) fn args(body: &str) -> Option<([&str; 3], Option<&str>)> {
    let (channels, alpha, _) = args_kind(body)?;
    Some((channels, alpha))
}

pub(super) fn alpha_arg(t: Option<&str>) -> Option<(f64, bool)> {
    let (a, missing) = match t.map(component) {
        None => (1.0, false),
        Some(Some(Arg::None)) => (0.0, true),
        Some(Some(Arg::Num(v))) => (v, false),
        Some(Some(Arg::Pct(p))) => (p / 100.0, false),
        Some(Some(Arg::Angle(_)) | None) => return None,
    };
    Some((a.clamp(0.0, 1.0), missing))
}

#[allow(dead_code)]
pub(super) fn alpha_value(t: Option<&str>) -> Option<f64> {
    alpha_arg(t).map(|(a, _)| a)
}

pub(super) fn channel(v: f64) -> u8 {
    super::round(v.clamp(0.0, 255.0)) as u8
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LegacySpace {
    Srgb,
    Hsl,
    Hwb,
}

/// The 8-bit colour and the colour as written.
#[allow(dead_code)]
pub(super) fn function(
    name: &str,
    body: &str,
) -> Option<(Rgba8, [f64; 3], [bool; 4], LegacySpace)> {
    function_key(ascii_key(name, &mut [0; 4])?, body, false)
}

pub(super) fn function_key(
    name: &[u8],
    body: &str,
    computed: bool,
) -> Option<(Rgba8, [f64; 3], [bool; 4], LegacySpace)> {
    let space = match name {
        b"rgb" | b"rgba" => LegacySpace::Srgb,
        b"hsl" | b"hsla" => LegacySpace::Hsl,
        b"hwb" => LegacySpace::Hwb,
        _ => return None,
    };
    let (parts, alpha, legacy) = args_kind(body)?;
    let c = [
        component(parts[0])?,
        component(parts[1])?,
        component(parts[2])?,
    ];
    let (a, alpha_missing) = alpha_arg(alpha)?;
    let missing = [
        matches!(c[0], Arg::None),
        matches!(c[1], Arg::None),
        matches!(c[2], Arg::None),
        alpha_missing,
    ];
    match space {
        LegacySpace::Srgb => {
            // Legacy syntax: all numbers or all percentages.
            if legacy {
                let pct = c.iter().filter(|x| matches!(x, Arg::Pct(_))).count();
                if pct != 0 && pct != 3 {
                    return None;
                }
            }
            let v = |x: Arg| match x {
                Arg::None => Some(0.0),
                Arg::Num(n) => Some(n.clamp(0.0, 255.0)),
                Arg::Pct(p) => Some((p * 255.0 / 100.0).clamp(0.0, 255.0)),
                Arg::Angle(_) => None,
            };
            let v = [v(c[0])?, v(c[1])?, v(c[2])?];
            Some((
                Rgba8 {
                    r: channel(v[0]),
                    g: channel(v[1]),
                    b: channel(v[2]),
                    a,
                },
                v.map(|x| x / 255.0),
                missing,
                space,
            ))
        }
        LegacySpace::Hsl | LegacySpace::Hwb => {
            let h = match c[0] {
                Arg::None => 0.0,
                Arg::Num(h) | Arg::Angle(h) => h,
                Arg::Pct(_) => return None,
            };
            // Chrome caps both percentages only on its fast path: the comma
            // syntax, or literal percentages after a hue with a number alpha.
            // A number, a `none`, a percentage alpha or a computed value
            // converts to RGB before clipping; CSS Color 4 §7.1 sets no upper
            // bound.
            let is_hwb = space == LegacySpace::Hwb;
            let fast = matches!(c, [Arg::Num(_) | Arg::Angle(_), Arg::Pct(_), Arg::Pct(_)])
                && !alpha_missing
                && !alpha.is_some_and(|a| a.ends_with('%'));
            let top = if is_hwb || !(legacy || fast && !computed) {
                f64::INFINITY
            } else {
                1.0
            };
            let frac = |x: Arg| match x {
                Arg::None => Some(0.0),
                Arg::Pct(p) => Some((p / 100.0).clamp(0.0, top)),
                Arg::Num(n) if !legacy => Some((n / 100.0).clamp(0.0, top)),
                Arg::Num(_) | Arg::Angle(_) => None,
            };
            let (s, l) = (frac(c[1])?, frac(c[2])?);
            let (r, g, b) = if is_hwb {
                if legacy {
                    return None;
                }
                hwb(h, s, l)
            } else {
                hsl(h, s, l)
            };
            Some((
                Rgba8 {
                    r: channel(r * 255.0),
                    g: channel(g * 255.0),
                    b: channel(b * 255.0),
                    a,
                },
                [degrees(h), s * 100.0, l * 100.0],
                missing,
                space,
            ))
        }
    }
}

fn degrees(h: f64) -> f64 {
    let h = h % 360.0;
    if h < 0.0 {
        h + 360.0
    } else {
        h
    }
}

pub(crate) fn hsl(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let h30 = degrees(h) / 30.0;
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h30) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    (f(0.0), f(8.0), f(4.0))
}

pub(crate) fn hwb(h: f64, w: f64, b: f64) -> (f64, f64, f64) {
    if w + b >= 1.0 {
        let g = w / (w + b);
        return (g, g, g);
    }
    let (r, g, bl) = hsl(h, 1.0, 0.5);
    let f = |c: f64| c * (1.0 - w - b) + w;
    (f(r), f(g), f(bl))
}
