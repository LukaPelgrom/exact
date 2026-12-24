//! CSS's colour functions over literals, dials and tokens (CSS Color 4
//! and 5): absolute (`rgb()`, `oklch()`, `color()` …), relative (`from`),
//! and `color-mix()`, with `calc()` typed as CSS types it.

use crate::css::Item;
use crate::fold::{color_item, fail, per_side, FoldError, Folded, Half, Named, Names};
use exact_color::{hue_arc, Interpolation, MixSpace, Parsed, Space, Wide};

/// A typed calc value (CSS Values 4 §10.9): a number, an angle in degrees,
/// or a percentage not yet resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Num {
    N(f64),
    Angle(f64),
    Pct(f64),
}

/// What a component slot takes.
#[derive(Debug, Clone, Copy)]
enum Slot {
    /// A number, or a percentage of this reference.
    Channel(f64),
    /// A number or an angle, in degrees.
    Hue,
    /// A percentage, as in `color-mix()`.
    Percentage,
}

fn syntax(message: impl Into<String>) -> FoldError {
    FoldError {
        id: "forma-syntax",
        message: message.into(),
    }
}

/// A relative colour's channel keywords and their values.
struct Channels<'a> {
    names: [&'a str; 3],
    values: [f64; 3],
    /// A powerless channel (CSS Color 4 §4.4: an achromatic colour's hue),
    /// which a further fold would need to carry as missing.
    missing: [bool; 3],
    alpha: Option<f64>,
}

const NO_CHANNELS: Channels<'static> = Channels {
    names: ["", "", ""],
    values: [0.0; 3],
    missing: [false; 3],
    alpha: None,
};

impl Channels<'_> {
    fn get(&self, word: &str) -> Option<Result<f64, FoldError>> {
        if word.eq_ignore_ascii_case("alpha") {
            return self.alpha.map(Ok);
        }
        let i = self
            .names
            .iter()
            .position(|n| !n.is_empty() && n.eq_ignore_ascii_case(word))?;
        if self.missing[i] {
            return Some(Err(syntax(format!(
                "`{word}` is missing (powerless) in an achromatic colour, which is not folded yet; write its value"
            ))));
        }
        Some(Ok(self.values[i]))
    }
}

fn is_math(f: &str) -> bool {
    matches!(f, "calc" | "min" | "max" | "clamp" | "")
}

fn finite_components(values: &[f64]) -> Result<(), FoldError> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(syntax("a component that is not finite"))
    }
}

/// One component, typed for its slot, as a number (degrees for a hue, a
/// percentage's number for a percentage slot).
fn component(
    item: &Item,
    slot: Slot,
    ch: &Channels,
    names: &mut dyn Names,
) -> Result<f64, FoldError> {
    let value = match (operand(item, ch, names)?, slot) {
        (Num::Pct(p), Slot::Channel(reference)) => Num::N(p / 100.0 * reference),
        (v, _) => v,
    };
    match (value, slot) {
        (Num::N(v), Slot::Channel(_) | Slot::Hue)
        | (Num::Angle(v), Slot::Hue)
        | (Num::Pct(v), Slot::Percentage) => {
            finite_components(&[v])?;
            Ok(v)
        }
        (Num::Angle(_), _) => Err(syntax("an angle where a colour takes a number")),
        (Num::Pct(_), _) => Err(syntax(
            "a percentage where a hue takes a number or an angle",
        )),
        (Num::N(_), Slot::Percentage) => {
            Err(syntax("a number where `color-mix()` takes a percentage"))
        }
    }
}

/// One operand, typed; a percentage stays one until its slot resolves it
/// (CSS Values 4 §10.9), so `calc(10 + 50%)` is a sum of two types.
fn operand(item: &Item, ch: &Channels, names: &mut dyn Names) -> Result<Num, FoldError> {
    Ok(match item {
        Item::Number(n) => Num::N(*n),
        Item::Percent(p) => Num::Pct(*p),
        Item::Dim(n, unit) => match unit.as_str() {
            "deg" => Num::Angle(*n),
            "grad" => Num::Angle(n * 0.9),
            "rad" => Num::Angle(n.to_degrees()),
            "turn" => Num::Angle(n * 360.0),
            _ => return Err(syntax(format!("`{n}{unit}`: a length in a colour"))),
        },
        Item::Ident(w) if w.eq_ignore_ascii_case("none") => {
            return fail(
                "forma-syntax",
                "a missing component (`none`) is not folded yet; write its value",
            )
        }
        Item::Ident(w) => match ch.get(w) {
            Some(v) => Num::N(v?),
            None => match names.named(w)? {
                Named::Number(n) => Num::N(n),
                _ => return fail("forma-kind", format!("`{w}` is not a number here")),
            },
        },
        Item::Func(f, args, _) if is_math(f) => math(f, args, ch, names)?,
        _ => return Err(syntax("not a number")),
    })
}

/// `calc()`, `min()`, `max()`, `clamp()` or a group.
fn math(
    f: &str,
    args: &[Vec<Item>],
    ch: &Channels,
    names: &mut dyn Names,
) -> Result<Num, FoldError> {
    // Evaluate every operand before checking types and arity so its diagnostic wins.
    let mut local = [Num::N(0.0); 3];
    let mut extra;
    let each = if args.len() <= local.len() {
        &mut local[..args.len()]
    } else {
        extra = vec![Num::N(0.0); args.len()];
        &mut extra[..]
    };
    for (slot, arg) in each.iter_mut().zip(args) {
        *slot = sum(arg, ch, names)?;
    }
    let same = each
        .windows(2)
        .all(|w| std::mem::discriminant(&w[0]) == std::mem::discriminant(&w[1]));
    if !same {
        return Err(syntax(format!("`{f}()` over values of different types")));
    }
    let v = |n: &Num| match *n {
        Num::N(v) | Num::Angle(v) | Num::Pct(v) => v,
    };
    let pick = |x: f64| match each[0] {
        Num::N(_) => Num::N(x),
        Num::Angle(_) => Num::Angle(x),
        Num::Pct(_) => Num::Pct(x),
    };
    match (f, &*each) {
        ("calc" | "", [one]) => Ok(*one),
        ("min", [_, ..]) => Ok(pick(each.iter().map(v).fold(f64::INFINITY, f64::min))),
        ("max", [_, ..]) => Ok(pick(each.iter().map(v).fold(f64::NEG_INFINITY, f64::max))),
        ("clamp", [lo, x, hi]) => Ok(pick(v(x).min(v(hi)).max(v(lo)))),
        _ => Err(syntax(format!("`{f}()` has the wrong number of arguments"))),
    }
}

/// Terms joined by `+` and `-`, each factors joined by `*` and `/`: a sum
/// takes one type, a product a number on one side, a quotient a number
/// below.
fn sum(items: &[Item], ch: &Channels, names: &mut dyn Names) -> Result<Num, FoldError> {
    let missing = || syntax("an operator without an operand");
    let mut total: Option<Num> = None;
    let mut sign = 1.0;
    let (mut term, mut pending): (Option<Num>, Option<char>) = (None, None);
    let add = |total: Option<Num>, sign: f64, t: Num| -> Result<Num, FoldError> {
        let t = scale(t, sign);
        match (total, t) {
            (None, t) => Ok(t),
            (Some(Num::N(a)), Num::N(b)) => Ok(Num::N(a + b)),
            (Some(Num::Angle(a)), Num::Angle(b)) => Ok(Num::Angle(a + b)),
            (Some(Num::Pct(a)), Num::Pct(b)) => Ok(Num::Pct(a + b)),
            _ => Err(syntax("a sum of values of different types")),
        }
    };
    for item in items {
        match item {
            Item::Op(c @ ('+' | '-')) if pending.is_none() => {
                total = Some(add(total, sign, term.take().ok_or_else(missing)?)?);
                sign = if *c == '-' { -1.0 } else { 1.0 };
            }
            Item::Op('*') if term.is_some() && pending.is_none() => pending = Some('*'),
            Item::Slash if term.is_some() && pending.is_none() => pending = Some('/'),
            Item::Op(_) | Item::Slash => return Err(missing()),
            _ => {
                let v = operand(item, ch, names)?;
                term = Some(match (term, pending.take(), v) {
                    (None, None, v) => v,
                    (Some(Num::N(a)), Some('*'), v) => scale(v, a),
                    (Some(t), Some('*'), Num::N(b)) => scale(t, b),
                    (Some(t), Some('/'), Num::N(b)) => scale(t, 1.0 / b),
                    (Some(_), Some(_), _) => {
                        return Err(syntax(
                            "a product needs a number on one side, a quotient a number below",
                        ))
                    }
                    _ => return Err(syntax("two operands without an operator")),
                });
            }
        }
    }
    if pending.is_some() {
        return Err(missing());
    }
    add(total, sign, term.ok_or_else(missing)?)
}

fn scale(n: Num, by: f64) -> Num {
    match n {
        Num::N(v) => Num::N(v * by),
        Num::Angle(v) => Num::Angle(v * by),
        Num::Pct(v) => Num::Pct(v * by),
    }
}

/// A function's space, its channel keywords and slots, and whether its
/// channels are 0–255 (`rgb()`).
fn spec(name: &str) -> Option<(MixSpace, [&'static str; 3], [Slot; 3])> {
    use Slot::{Channel as C, Hue};
    Some(match name {
        "rgb" | "rgba" => (MixSpace::Srgb, ["r", "g", "b"], [C(255.0); 3]),
        "hsl" | "hsla" => (MixSpace::Hsl, ["h", "s", "l"], [Hue, C(100.0), C(100.0)]),
        "hwb" => (MixSpace::Hwb, ["h", "w", "b"], [Hue, C(100.0), C(100.0)]),
        "lab" => (
            MixSpace::Lab,
            ["l", "a", "b"],
            [C(100.0), C(125.0), C(125.0)],
        ),
        "lch" => (MixSpace::Lch, ["l", "c", "h"], [C(100.0), C(150.0), Hue]),
        "oklab" => (MixSpace::Oklab, ["l", "a", "b"], [C(1.0), C(0.4), C(0.4)]),
        "oklch" => (MixSpace::Oklch, ["l", "c", "h"], [C(1.0), C(0.4), Hue]),
        _ => return None,
    })
}

/// `color()`'s space after its leading identifier.
fn color_space(id: &str) -> Option<(MixSpace, [&'static str; 3])> {
    let space = Interpolation::parse(&["in", id])?.0.space;
    match space {
        MixSpace::Hsl
        | MixSpace::Hwb
        | MixSpace::Lab
        | MixSpace::Lch
        | MixSpace::Oklab
        | MixSpace::Oklch => None,
        MixSpace::XyzD50 | MixSpace::XyzD65 => Some((space, ["x", "y", "z"])),
        _ => Some((space, ["r", "g", "b"])),
    }
}

/// The result space of a mix or a relative colour (hsl and hwb are sRGB).
fn space_of(mix: MixSpace) -> Space {
    match mix {
        MixSpace::Srgb | MixSpace::Hsl | MixSpace::Hwb => Space::Srgb,
        MixSpace::SrgbLinear => Space::SrgbLinear,
        MixSpace::DisplayP3 => Space::DisplayP3,
        MixSpace::DisplayP3Linear => Space::DisplayP3Linear,
        MixSpace::A98Rgb => Space::A98Rgb,
        MixSpace::ProphotoRgb => Space::ProphotoRgb,
        MixSpace::Rec2020 => Space::Rec2020,
        MixSpace::Lab => Space::Lab,
        MixSpace::Oklab => Space::Oklab,
        MixSpace::XyzD50 => Space::XyzD50,
        MixSpace::XyzD65 => Space::XyzD65,
        MixSpace::Lch => Space::Lch,
        MixSpace::Oklch => Space::Oklch,
    }
}

/// A colour in `space`'s components; in its own space, as it is.
fn components(w: Wide, space: MixSpace) -> [f64; 3] {
    if in_own_space(w, space) {
        return w.c;
    }
    space.from_linear_srgb(w.linear_srgb())
}

/// Whether `w` is written in `space`'s components (an `hsl()` colour in
/// `hsl`), so taken as it is.
fn in_own_space(w: Wide, space: MixSpace) -> bool {
    space.own() == w.space
}

/// Components in `space` as a colour, hsl and hwb as sRGB. A relative
/// colour's components stay unclamped, so a fold over it starts from them
/// (CSS Color 5 §4); the kernel clamps what it shows when it parses them.
fn wide_from(space: MixSpace, c: [f64; 3], alpha: f64) -> Result<Half, FoldError> {
    let c = match space {
        MixSpace::Hsl | MixSpace::Hwb => {
            // Even finite channels can overflow on the way back to sRGB.
            let rgb = MixSpace::Srgb.from_linear_srgb(space.to_linear_srgb(c));
            finite_components(&rgb)?;
            rgb
        }
        MixSpace::Lch | MixSpace::Oklch => [c[0], c[1], c[2].rem_euclid(360.0)],
        _ => c,
    };
    Ok(Half::Wide(Wide::new(
        space_of(space),
        c,
        alpha.clamp(0.0, 1.0),
    )))
}

/// The three channels and the alpha of a space-separated component list.
fn channels<'i>(
    items: &'i [Item],
    text: &str,
) -> Result<(&'i [Item], Option<&'i Item>), FoldError> {
    let (main, alpha) = match items.iter().position(|i| *i == Item::Slash) {
        Some(at) => match &items[at + 1..] {
            [a] => (&items[..at], Some(a)),
            _ => return Err(syntax(format!("`{text}`: one alpha after `/`"))),
        },
        None => (items, None),
    };
    if main.len() != 3 {
        return Err(syntax(format!(
            "`{text}`: three channels and an optional `/ alpha`"
        )));
    }
    Ok((main, alpha))
}

fn push_canonical(
    out: &mut String,
    head: &str,
    sub: Option<&str>,
    c: [f64; 3],
    pct_ch: bool,
    a: f64,
) {
    out.push_str(head);
    out.push('(');
    if let Some(id) = sub {
        out.push_str(id);
        out.push(' ');
    }
    exact_num::push_js(c[0], out);
    out.push(' ');
    exact_num::push_js(c[1], out);
    if pct_ch {
        out.push('%');
    }
    out.push(' ');
    exact_num::push_js(c[2], out);
    if pct_ch {
        out.push('%');
    }
    out.push_str(" / ");
    exact_num::push_js(a, out);
    out.push(')');
}

/// `rgb(…)`, `hsl(…)`, `oklch(…)`, `color(<space> …)`: each component
/// typed for its slot (dials and `calc()` put in), then read by
/// `exact_color` from its numbers as the kernel reads the literal. A
/// legacy result keeps its unquantised sRGB for a further fold.
pub(crate) fn absolute(
    name: &str,
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let not = || fail("forma-kind", format!("`{text}` is not a colour"));
    let (space, slots, main_items, alpha, color_id): (
        MixSpace,
        [Slot; 3],
        [&Item; 3],
        Option<&Item>,
        Option<&str>,
    ) = if name == "color" {
        let [arg] = args else { return not() };
        let Some((Item::Ident(id), rest)) = arg.split_first() else {
            return not();
        };
        if hdr_space(id).is_some() {
            let (main, alpha) = channels(rest, text)?;
            let mut c = [0.0; 3];
            for i in 0..3 {
                c[i] = component(&main[i], Slot::Channel(1.0), &NO_CHANNELS, names)?;
            }
            let a = match alpha {
                Some(a) => component(a, Slot::Channel(1.0), &NO_CHANNELS, names)?,
                None => 1.0,
            };
            let mut canonical = String::with_capacity(64);
            push_canonical(&mut canonical, "color", Some(id), c, false, a);
            return match exact_color::parse(&canonical) {
                Some(Parsed::Wide(w)) => Ok(Folded::One(Half::Wide(w))),
                _ => not(),
            };
        }
        let Some((space, _)) = color_space(id) else {
            return fail("forma-syntax", format!("`{id}` is not a `color()` space"));
        };
        let (main, alpha) = channels(rest, text)?;
        (
            space,
            [Slot::Channel(1.0); 3],
            [&main[0], &main[1], &main[2]],
            alpha,
            Some(id.as_str()),
        )
    } else {
        let (space, _, slots) = spec(name).ok_or_else(|| syntax(format!("`{name}()`")))?;
        match args {
            [one] => {
                let (main, alpha) = channels(one, text)?;
                (space, slots, [&main[0], &main[1], &main[2]], alpha, None)
            }
            // CSS's legacy comma syntax: rgb() and hsl() only, one item each.
            [a, b, c, rest @ ..]
                if rest.len() <= 1 && matches!(name, "rgb" | "rgba" | "hsl" | "hsla") =>
            {
                let ([a], [b], [c]) = (a.as_slice(), b.as_slice(), c.as_slice()) else {
                    return not();
                };
                let alpha = match rest {
                    [] => None,
                    [alpha] => match alpha.as_slice() {
                        [one] => Some(one),
                        _ => return not(),
                    },
                    _ => return not(),
                };
                let main_items = [a, b, c];
                // Typed after calc(): rgb() all numbers or all percentages,
                // hsl() percentages after its hue.
                let mut pct = [false; 3];
                for i in 0..3 {
                    pct[i] = matches!(operand(main_items[i], &NO_CHANNELS, names)?, Num::Pct(_));
                }
                let legal = if name.starts_with("rgb") {
                    pct == [false; 3] || pct == [true; 3]
                } else {
                    pct[1] && pct[2]
                };
                if !legal {
                    return not();
                }
                (space, slots, main_items, alpha, None)
            }
            _ => return not(),
        }
    };
    let mut c = [0.0; 3];
    for i in 0..3 {
        c[i] = component(main_items[i], slots[i], &NO_CHANNELS, names)?;
    }
    let a = match alpha {
        Some(a) => component(a, Slot::Channel(1.0), &NO_CHANNELS, names)?,
        None => 1.0,
    };
    let mut canonical = String::with_capacity(64);
    // `hsl()` caps a percentage in the comma syntax and in Chrome's fast path (see
    // `exact_color`). Any other form is written with numbers, which it does not cap.
    let math = |i: &Item| matches!(i, Item::Func(..));
    let capped = args.len() > 1
        || matches!(main_items[1..], [Item::Percent(_), Item::Percent(_)])
            && !math(main_items[0])
            && !alpha.is_some_and(|a| math(a) || matches!(a, Item::Percent(_)));
    let pct_ch = space == MixSpace::Hwb || space == MixSpace::Hsl && capped;
    push_canonical(&mut canonical, name, color_id, c, pct_ch, a);
    match exact_color::parse(&canonical) {
        // The unquantised colour as written, which a further fold starts
        // from: `hsl()` and `hwb()` in their own components.
        Some(Parsed::Legacy(c8, exact)) => Ok(Folded::One(Half::Legacy(c8, exact))),
        Some(Parsed::Wide(w)) => Ok(Folded::One(Half::Wide(w))),
        _ => not(),
    }
}

/// `rgb(from X r g b / alpha)`, `oklch(from X l c h)`, `color(from X
/// display-p3 r g b)` … (CSS Color 5 §4): X's channels in the function's
/// space (0–255 for `rgb()`), each component typed for its slot. The result
/// is `Wide` (LLP 1121 D7).
pub(crate) fn relative(
    name: &str,
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let [arg] = args else {
        return fail(
            "forma-syntax",
            format!("`{text}`: a relative colour has no commas"),
        );
    };
    let Some(source) = arg.get(1) else {
        return fail("forma-syntax", format!("`{text}`: `from` takes a colour"));
    };
    let mut rest = &arg[2..];
    let (space, keys, slots) = match spec(name) {
        Some(s) => s,
        None => {
            let Some((Item::Ident(id), tail)) = rest.split_first() else {
                return fail(
                    "forma-syntax",
                    format!("`{text}`: `color(from X <space> …)`"),
                );
            };
            if let Some(hdr) = hdr_space(id) {
                return relative_hdr(hdr, source, tail, text, names);
            }
            let Some((space, keys)) = color_space(id) else {
                return fail("forma-syntax", format!("`{id}` is not a `color()` space"));
            };
            rest = tail;
            (space, keys, [Slot::Channel(1.0); 3])
        }
    };
    let bytes = matches!(name, "rgb" | "rgba");
    let (main, alpha) = channels(rest, text)?;
    let source = color_item(source, names)?;
    per_side(&[&source], text, |s| {
        let src = s[0].wide();
        let mut values = components(src, space);
        if bytes {
            values = values.map(|v| v * 255.0);
        }
        let polar = [
            matches!(space, MixSpace::Hsl | MixSpace::Hwb),
            false,
            matches!(space, MixSpace::Lch | MixSpace::Oklch),
        ];
        // CSS Color 4's thresholds: an hsl or hwb grey, a chroma under
        // 0.0015 in lch, under 0.000004 in oklch (§9.3, §9.5). A hue
        // written in the space is the source's own, gray or not (§4.4.1).
        let gray = !in_own_space(src, space)
            && match space {
                MixSpace::Hsl | MixSpace::Hwb => {
                    let rgb = components(src, MixSpace::Srgb);
                    rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]) < 1e-6
                }
                MixSpace::Lch => values[1].abs() < 0.0015,
                MixSpace::Oklch => values[1].abs() < 0.000_004,
                _ => false,
            };
        let ch = Channels {
            names: keys,
            values,
            missing: polar.map(|p| p && gray),
            alpha: Some(src.alpha),
        };
        let mut c = [0.0; 3];
        for i in 0..3 {
            c[i] = component(&main[i], slots[i], &ch, names)?;
        }
        let a = match alpha {
            Some(a) => component(a, Slot::Channel(1.0), &ch, names)?,
            None => src.alpha,
        };
        if bytes {
            c = c.map(|v| v / 255.0);
        }
        wide_from(space, c, a)
    })
}

/// A Rec. 2100 space `color()` names, which no interpolation method does.
fn hdr_space(id: &str) -> Option<Space> {
    if id.eq_ignore_ascii_case("rec2100-pq") {
        Some(Space::Rec2100Pq)
    } else if id.eq_ignore_ascii_case("rec2100-hlg") {
        Some(Space::Rec2100Hlg)
    } else if id.eq_ignore_ascii_case("rec2100-linear") {
        Some(Space::Rec2100Linear)
    } else {
        None
    }
}

/// `color(from X rec2100-pq r g b)`: X's channels in the HDR space.
fn relative_hdr(
    space: Space,
    source: &Item,
    rest: &[Item],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let (main, alpha) = channels(rest, text)?;
    let source = color_item(source, names)?;
    per_side(&[&source], text, |s| {
        let src = s[0].wide();
        let values = if src.space == space {
            src.c
        } else {
            exact_color::rec2100_from_linear_srgb(space, src.linear_srgb()).unwrap_or(src.c)
        };
        let ch = Channels {
            names: ["r", "g", "b"],
            values,
            missing: [false; 3],
            alpha: Some(src.alpha),
        };
        let mut c = [0.0; 3];
        for i in 0..3 {
            c[i] = component(&main[i], Slot::Channel(1.0), &ch, names)?;
        }
        let a = match alpha {
            Some(a) => component(a, Slot::Channel(1.0), &ch, names)?,
            None => src.alpha,
        };
        Ok(Half::Wide(Wide {
            space,
            c,
            alpha: a.clamp(0.0, 1.0),
            missing: [false; 4],
        }))
    })
}

/// `color-mix([in <space>,] a [p], b [q], …)` (CSS Color 5 §2): the method
/// is optional (oklab); one or more colours, their percentages normalised
/// (an omitted one takes an equal share of what is left, a sum over 100%
/// scales down, a sum under it is an alpha multiplier, 0% throughout an
/// equal mix at alpha 0), interpolated premultiplied in the mix's space
/// from each colour's exact components, one after another; the result is
/// `Wide` in that space even in sRGB (LLP 1121 D7).
pub(crate) fn mix(
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let shape = "`color-mix([in <space>,] <colour> [<percentage>], …)`";
    let explicit = matches!(args.first().and_then(|a| a.first()), Some(Item::Ident(w)) if w.eq_ignore_ascii_case("in"));
    let (how, colours) = match args.split_first() {
        Some((first, rest)) if explicit => {
            if first.len() > 4 {
                return fail("forma-syntax", shape);
            }
            let mut words = [""; 4];
            for (slot, item) in words.iter_mut().zip(first) {
                let Item::Ident(w) = item else {
                    return Err(syntax(shape));
                };
                *slot = w.as_str();
            }
            let words = &words[..first.len()];
            let Some((how, _)) = Interpolation::parse(words).filter(|(_, n)| *n == words.len())
            else {
                return fail("forma-syntax", shape);
            };
            (how, rest)
        }
        _ => (Interpolation::OKLAB, args),
    };
    if colours.is_empty() {
        return fail(
            "forma-syntax",
            format!("`{text}`: {shape} takes at least one colour"),
        );
    }
    let mut folded = Vec::with_capacity(colours.len());
    let mut given = Vec::with_capacity(colours.len());
    for arg in colours {
        let mut color = None;
        let mut pct_item = None;
        for item in arg {
            let is_pct =
                matches!(item, Item::Percent(_)) || matches!(item, Item::Func(f, ..) if is_math(f));
            let slot = if is_pct { &mut pct_item } else { &mut color };
            if slot.replace(item).is_some() {
                return fail("forma-syntax", shape);
            }
        }
        let Some(color) = color else {
            return fail("forma-syntax", shape);
        };
        let pct = match pct_item {
            None => None,
            Some(p) => Some(component(p, Slot::Percentage, &NO_CHANNELS, names)?),
        };
        if pct.is_some_and(|p| !(0.0..=100.0).contains(&p)) {
            return fail("forma-syntax", format!("`{text}`: percentages are 0–100%"));
        }
        folded.push(color_item(color, names)?);
        given.push(pct);
    }
    let (weights, multiplier) = normalise(&given);
    let fold_sides = |s: &[Half]| {
        // One colour after another: the running mix toward the next, by its
        // share of the weight so far (CSS Color 5's n-ary mix). Exact in a
        // rectangular space; in a polar one each step takes its own shorter
        // or longer hue, which can differ a little from one n-way average.
        let mut acc = end(s[0].wide(), how.space);
        let mut total = weights[0];
        for (h, &w) in s.iter().zip(&weights).skip(1) {
            total += w;
            // All 0% so far: an even step, as CSS Color 5 mixes them.
            let t = if total > 0.0 { w / total } else { 0.5 };
            acc = step(acc, end(h.wide(), how.space), t, how);
        }
        finite_components(&acc.c)?;
        wide_from(how.space, acc.c, acc.alpha * multiplier)
    };
    match folded.as_slice() {
        [a] => per_side(&[a], text, fold_sides),
        [a, b] => per_side(&[a, b], text, fold_sides),
        [a, b, c] => per_side(&[a, b, c], text, fold_sides),
        _ => {
            let refs: Vec<&Folded> = folded.iter().collect();
            per_side(&refs, text, fold_sides)
        }
    }
}

/// CSS Color 5's percentage normalisation: the weights, summing to 1 (all
/// 0 when every percentage is), and the alpha multiplier.
fn normalise(given: &[Option<f64>]) -> (Vec<f64>, f64) {
    let mut specified = 0.0;
    let mut omitted = 0usize;
    for &p in given {
        match p {
            Some(v) => specified += v,
            None => omitted += 1,
        }
    }
    let share = if omitted > 0 {
        (100.0 - specified).max(0.0) / omitted as f64
    } else {
        0.0
    };
    let mut all = Vec::with_capacity(given.len());
    let mut sum = 0.0;
    for &p in given {
        let w = p.unwrap_or(share);
        sum += w;
        all.push(w);
    }
    if sum <= 0.0 {
        return (all, 0.0);
    }
    for w in &mut all {
        *w /= sum;
    }
    (all, (sum / 100.0).min(1.0))
}

/// A colour at one end of an interpolation in a space: its components, its
/// alpha, whether its hue is powerless (an achromatic colour's), and whether
/// its components are as written rather than converted.
#[derive(Clone, Copy)]
struct End {
    c: [f64; 3],
    alpha: f64,
    gray: bool,
    written: bool,
}

fn polar(space: MixSpace) -> Option<usize> {
    match space {
        MixSpace::Hsl | MixSpace::Hwb => Some(0),
        MixSpace::Lch | MixSpace::Oklch => Some(2),
        _ => None,
    }
}

fn end(w: Wide, space: MixSpace) -> End {
    let c = components(w, space);
    // A written hue acts as normal even on a gray (CSS Color 4 §4.4.1): only
    // the hue a conversion gives an achromatic colour is powerless.
    let written = in_own_space(w, space);
    let gray = !written
        && match space {
            MixSpace::Hsl | MixSpace::Hwb => {
                let rgb = components(w, MixSpace::Srgb);
                rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]) < 1e-6
            }
            MixSpace::Lch | MixSpace::Oklch => c[1].abs() < 1e-6,
            _ => false,
        };
    End {
        c,
        alpha: w.alpha,
        gray,
        written,
    }
}

/// One interpolation between two ends (CSS Color 4 §12): premultiplied in
/// `how`'s space, a powerless hue taking the other's, the hue going round by
/// its method. The result's hue is powerless only where both ends' were, so
/// a running n-ary mix keeps the hue it has.
fn step(mut a: End, mut b: End, t: f64, how: Interpolation) -> End {
    let hue = polar(how.space);
    if let Some(hue) = hue {
        match (a.gray, b.gray) {
            (true, false) => a.c[hue] = b.c[hue],
            (false, true) => b.c[hue] = a.c[hue],
            _ => {}
        }
        // As `exact_color::mix` goes round, so a transition agrees.
        b.c[hue] = hue_arc(a.c[hue], b.c[hue], how.hue, a.written && b.written);
    }
    let alpha = a.alpha + (b.alpha - a.alpha) * t;
    let c = std::array::from_fn(|i| {
        if hue == Some(i) {
            return (a.c[i] + (b.c[i] - a.c[i]) * t).rem_euclid(360.0);
        }
        let (pa, pb) = (a.c[i] * a.alpha, b.c[i] * b.alpha);
        let v = pa + (pb - pa) * t;
        if alpha > 0.0 {
            v / alpha
        } else {
            v
        }
    });
    End {
        c,
        alpha,
        gray: a.gray && b.gray,
        // A converted end's rounding carries into the mix.
        written: a.written && b.written,
    }
}
