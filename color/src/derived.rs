//! `color-mix()` and relative colours in a canvas style (CSS Color 5 §3 and
//! §4). `canvas/tests/cases.txt` checks this reader and `canvas/derived.js`
//! against the same Chrome results.

use crate::legacy::{self, Arg};
use crate::mix::{convert, interpolate, Interpolation, MixSpace};
use crate::{canvas_hue, parse_canvas, wide_space, Parsed, Rgba8, Space, Wide};

/// How deep colours nest.
const MAX_DEPTH: u32 = 32;

// Keep the canvas float range through conversion. Scaling an angle can
// overflow even when its written number was finite.
fn channel(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(f32::MIN.into(), f32::MAX.into())
    }
}

/// Parse a colour made from other colours: `color-mix()`, or a function whose
/// first argument is `from <color>`. `current` is what `currentColor` stands
/// for. `None` for every other form, which [`parse_canvas`] reads.
pub fn parse_canvas_derived(input: &str, current: Rgba8) -> Option<Parsed> {
    let (w, rgb) = derived(input, current, 0)?;
    Some(resolved(w, rgb))
}

// Keep nested colours in their own space. Converting a gray to sRGB would
// lose the hue an outer function can still use.
fn derived(input: &str, current: Rgba8, depth: u32) -> Option<(Wide, bool)> {
    let (name, body) = legacy::trim(input).strip_suffix(')')?.split_once('(')?;
    if depth == MAX_DEPTH {
        return None;
    }
    let mut key = [0; 9];
    let key = legacy::ascii_key(name, &mut key)?;
    let read = |text: &str| {
        let mut w = match parse_canvas(text) {
            Some(Parsed::Legacy(_, w)) => w,
            Some(Parsed::Wide(w)) => (!w.space.is_hdr()).then_some(w)?,
            Some(Parsed::Current) => crate::bytes(current),
            None => derived(text, current, depth + 1)?.0,
        };
        w.c = w.c.map(channel);
        Some(w)
    };
    if key == b"color-mix" {
        Some((mixed(body, read)?, false))
    } else {
        relative(key, body, read)
    }
}

/// `[in <space> [<method> hue],] <color> <percentage>?, <color> <percentage>?`
fn mixed(body: &str, read: impl Fn(&str) -> Option<Wide>) -> Option<Wide> {
    let (mut first, mut rest) = item(body)?;
    let mut words = legacy::words(first).peekable();
    let how = if words.peek()?.eq_ignore_ascii_case("in") {
        let words: Vec<&str> = words.take(5).collect();
        let (how, used) = Interpolation::parse(&words)?;
        if used != words.len() {
            return None;
        }
        (first, rest) = item(rest?)?;
        how
    } else {
        Interpolation::OKLAB
    };
    let (second, None) = item(rest?)? else {
        return None;
    };
    let ((a, share_a), (b, share_b)) = (share(first, &read)?, share(second, &read)?);
    let (share_a, share_b) = match (share_a, share_b) {
        (None, None) => (50.0, 50.0),
        (Some(a), None) => (a, 100.0 - a),
        (None, Some(b)) => (100.0 - b, b),
        (Some(a), Some(b)) => (a, b),
    };
    let sum = share_a + share_b;
    let t = if sum == 0.0 { 0.5 } else { share_b / sum };
    let mut w = interpolate(&a, &b, t, how);
    w.alpha *= (sum / 100.0).min(1.0);
    Some(w)
}

/// The text up to the next comma outside parentheses, and what follows it.
fn item(text: &str) -> Option<(&str, Option<&str>)> {
    let mut depth = 0u32;
    for (i, b) in text.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1)?,
            b',' if depth == 0 => return Some((&text[..i], Some(&text[i + 1..]))),
            _ => {}
        }
    }
    (depth == 0).then_some((text, None))
}

/// The first word, a function with its arguments counting as one, and what
/// follows it.
fn word(text: &str) -> Option<(&str, &str)> {
    let text = legacy::trim_start(text);
    let mut depth = 0u32;
    let mut end = text.len();
    for (i, b) in text.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b'%' if depth == 0 => {
                end = i + 1;
                break;
            }
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    end = i + 1;
                    break;
                }
            }
            _ if depth == 0 && legacy::is_css_space(b) => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    (end > 0).then(|| text.split_at(end))
}

/// A mixed colour and its percentage, which may come first.
fn share(text: &str, read: impl Fn(&str) -> Option<Wide>) -> Option<(Wide, Option<f64>)> {
    let (first, rest) = word(text)?;
    let rest = legacy::trim(rest);
    if let Some(p) = percent(first) {
        return Some((read(rest)?, Some(p)));
    }
    let share = if rest.is_empty() {
        None
    } else {
        Some(percent(rest)?)
    };
    Some((read(first)?, share))
}

/// A percentage from 0 to 100, which bounds a math function and refuses a
/// literal outside it.
fn percent(text: &str) -> Option<f64> {
    let computed = text.contains('(').then(|| crate::computed_args("", text));
    let (text, math) = match &computed {
        Some(value) => (legacy::trim(value.as_deref()?), true),
        None => (text, false),
    };
    match legacy::component(text)? {
        Arg::Pct(p) if math => Some(p.clamp(0.0, 100.0)),
        Arg::Pct(p) if (0.0..=100.0).contains(&p) => Some(p),
        _ => None,
    }
}

/// `from <color> [<space>] <channel>{3} [/ <alpha>]`, where a channel may name
/// one of the origin colour's.
fn relative(name: &[u8], body: &str, read: impl Fn(&str) -> Option<Wide>) -> Option<(Wide, bool)> {
    let (from, rest) = word(body)?;
    if !from.eq_ignore_ascii_case("from") {
        return None;
    }
    let (origin, mut rest) = word(rest)?;
    let (space, names) = match name {
        b"rgb" | b"rgba" => (MixSpace::Srgb, ["r", "g", "b"]),
        b"hsl" | b"hsla" => (MixSpace::Hsl, ["h", "s", "l"]),
        b"hwb" => (MixSpace::Hwb, ["h", "w", "b"]),
        b"lab" => (MixSpace::Lab, ["l", "a", "b"]),
        b"lch" => (MixSpace::Lch, ["l", "c", "h"]),
        b"oklab" => (MixSpace::Oklab, ["l", "a", "b"]),
        b"oklch" => (MixSpace::Oklch, ["l", "c", "h"]),
        b"color" => {
            let space;
            (space, rest) = word(rest)?;
            match MixSpace::from_name(space)? {
                space @ (MixSpace::XyzD50 | MixSpace::XyzD65) => (space, ["x", "y", "z"]),
                space if space.own().is_function() => return None,
                space => (space, ["r", "g", "b"]),
            }
        }
        _ => return None,
    };
    let origin = convert(&read(origin)?, space);
    let bytes = matches!(name, b"rgb" | b"rgba");
    // A missing channel is zero in a math function.
    let push_channel = |args: &mut String, i: usize, math: bool| match i {
        _ if origin.missing[i] => args.push_str(if math { "0" } else { "none" }),
        3 => exact_num::push_js(origin.alpha, args),
        _ if bytes => exact_num::push_js(origin.c[i] * 255.0, args),
        _ => exact_num::push_js(origin.c[i], args),
    };
    // The channels become numbers in the function's own units.
    let mut args = String::with_capacity(rest.len() + 48);
    let in_word = |c: char| c.is_ascii_alphanumeric() || "_.%+-".contains(c);
    let (mut at, mut depth) = (0, 0usize);
    while let Some(start) = rest[at..].find(in_word).map(|i| at + i) {
        let end = rest[start..]
            .find(|c| !in_word(c))
            .map_or(rest.len(), |i| start + i);
        for c in rest[at..start].chars() {
            depth += usize::from(c == '(');
            depth = depth.saturating_sub(usize::from(c == ')'));
            args.push(c);
        }
        let word = &rest[start..end];
        let channel = names.iter().position(|n| word.eq_ignore_ascii_case(n));
        let channel = channel.or_else(|| word.eq_ignore_ascii_case("alpha").then_some(3));
        match channel {
            None => args.push_str(word),
            Some(i) => push_channel(&mut args, i, depth > 0),
        }
        at = end;
    }
    args.push_str(&rest[at..]);
    if args.contains('(') {
        args = crate::computed_args("", &args)?;
    }
    if !args.contains('/') {
        args.push_str(" / ");
        push_channel(&mut args, 3, false);
    }
    let w = if bytes || matches!(space, MixSpace::Hsl | MixSpace::Hwb) {
        unclamped(space, &args)?
    } else {
        wide_space(space.own(), &args, canvas_hue)?
    };
    Some((w, bytes))
}

/// The arguments of a relative `rgb()`, `hsl()` or `hwb()`, which keep what
/// lies outside sRGB (CSS Color 5 §4.1).
fn unclamped(space: MixSpace, args: &str) -> Option<Wide> {
    if args.contains(',') {
        return None;
    }
    let (parts, alpha) = legacy::args(args)?;
    let (alpha, alpha_missing) = legacy::alpha_arg(alpha)?;
    let mut w = Wide::new(space.own(), [0.0; 3], alpha);
    w.missing[3] = alpha_missing;
    for (i, part) in parts.into_iter().enumerate() {
        w.c[i] = match (legacy::component(part)?, space) {
            (Arg::None, _) => {
                w.missing[i] = true;
                0.0
            }
            (Arg::Num(n), MixSpace::Srgb) => channel(n) / 255.0,
            (Arg::Pct(p), MixSpace::Srgb) => channel(p * 255.0 / 100.0) / 255.0,
            (Arg::Angle(_), MixSpace::Srgb) => return None,
            (Arg::Num(n) | Arg::Angle(n), _) if i == 0 => channel(n).rem_euclid(360.0),
            (Arg::Num(n) | Arg::Pct(n), _) if i > 0 => channel(n),
            _ => return None,
        };
    }
    Some(w)
}

/// `w` held to the ranges of a literal, so that its text parses to the same
/// colour.
fn bounded(mut w: Wide) -> Wide {
    w.c = w.c.map(channel);
    let c = &mut w.c;
    match w.space {
        Space::Lab | Space::Lch => c[0] = c[0].clamp(0.0, 100.0),
        Space::Oklab | Space::Oklch => c[0] = c[0].clamp(0.0, 1.0),
        Space::Hsl => (c[1], c[2]) = (c[1].clamp(0.0, 100.0), c[2].clamp(0.0, 100.0)),
        Space::Hwb => (c[1], c[2]) = (c[1].max(0.0), c[2].max(0.0)),
        _ => {}
    }
    w
}

/// The colour as Chrome's canvas keeps it. An `hsl` or `hwb` colour becomes
/// `color(srgb …)`, unless a component is missing. An opaque one with a
/// missing component, like a relative `rgb()` with one, becomes 8-bit sRGB.
fn resolved(w: Wide, rgb: bool) -> Parsed {
    let (x, y, z) = match w.space {
        Space::Hsl => crate::hsl(w.c[0], w.c[1] / 100.0, w.c[2] / 100.0),
        Space::Hwb => crate::hwb(w.c[0], w.c[1] / 100.0, w.c[2] / 100.0),
        _ if rgb => (w.c[0], w.c[1], w.c[2]),
        _ => return Parsed::Wide(bounded(w)),
    };
    if !w.missing.contains(&true) {
        return Parsed::Wide(Wide::new(Space::Srgb, [x, y, z], w.alpha));
    }
    if w.alpha < 1.0 {
        return Parsed::Wide(bounded(w));
    }
    let [r, g, b] = [x, y, z].map(|v| legacy::channel(v * 255.0));
    Parsed::Legacy(Rgba8 { r, g, b, a: 1.0 }, w)
}
