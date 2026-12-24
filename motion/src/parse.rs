//! CSS `transition` shorthand → [`Transitions`].
//!
//! @ref LLP 1002 §2, LLP 1115 §2 (names stay CSS: the authored form is CSS's own
//! `transition` shorthand; `-exact-spring(stiffness, damping, mass)` is the
//! one declared extension, LLP 1081 D2)
//!
//! `transition: <property> || <duration> || <easing> || <delay>, …` — each
//! part in CSS's own grammar, with `-exact-spring(k, d, m)` admitted where an easing
//! goes. The first time is the duration and the second is the delay, wherever
//! the other components occur. What CSS's parser would reject, this rejects,
//! by name.

use crate::easing::{Easing, LinearStop, StepPosition};
use crate::word::{self, split_top_level};

use crate::spring::SpringConfig;
use crate::transition::{
    TimingFunction, Transition, TransitionError, TransitionProperty, Transitions,
};

/// Why a shorthand was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// An empty declaration.
    Empty,
    /// A property name outside `all` and the supported [`Property`] names.
    UnknownProperty(String),
    /// A time without `s`/`ms`, or not a number; in a transition, a bare
    /// number.
    BadTime(String),
    /// A transition's part that is neither a time nor an easing this parser
    /// knows (an animation's easing refuses with [`ParseError::BadValue`]).
    BadEasing(String),
    /// A declaration that breaks the shorthand's shape (a third time, a part
    /// given twice, too many parts, a keyframes body out of form): the
    /// sentence that says which.
    BadShape(String),
    /// A known easing function given arguments it does not take.
    BadArguments {
        /// The function as written.
        text: String,
        /// Its name, from [`EASING_FUNCTIONS`].
        function: &'static str,
    },
    /// Parsed, but the evaluator refuses it.
    Invalid(TransitionError),
    /// A value outside its property's grammar (LLP 1055 D6): the sentence
    /// that says which value and what the property takes.
    BadValue(String),
    /// Parsed, but the animation sampler refuses it (LLP 1055 D5).
    InvalidAnimation(crate::animation::AnimationError),
    /// `-exact-spring()` where an animation's easing goes.
    SpringInAnimation(String),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Empty => f.write_str("the value is empty"),
            ParseError::UnknownProperty(p) => {
                write!(f, "`{p}` is not a property a transition animates")
            }
            ParseError::BadTime(s) => write!(
                f,
                "`{s}` is not a time: a time is a number with `s` or `ms` (`0.3s`, `300ms`)"
            ),
            ParseError::BadEasing(s) => write!(
                f,
                "`{s}` is neither a time (a number with `s` or `ms`) nor an easing: linear, ease, ease-in, ease-out, ease-in-out, step-start, step-end, cubic-bezier(), steps(), linear() or -exact-spring()"
            ),
            ParseError::BadShape(s) => f.write_str(s),
            ParseError::BadArguments { text, function } => {
                let takes = match *function {
                    "cubic-bezier" => "four numbers: x1, y1, x2, y2",
                    "steps" => "a whole number of steps from 1 to 65535, then optionally a position: jump-start, jump-end, jump-none, jump-both, start or end",
                    "linear" => "stops separated by commas, each a number and up to two percentages",
                    _ => "no numbers, or three: stiffness, damping and mass",
                };
                write!(f, "`{text}`: `{function}()` takes {takes}")
            }
            ParseError::Invalid(e) => e.fmt(f),
            ParseError::BadValue(s) => f.write_str(s),
            ParseError::InvalidAnimation(e) => e.fmt(f),
            ParseError::SpringInAnimation(s) => write!(
                f,
                "`{s}`: a spring is a transition's timing function, not an animation's"
            ),
        }
    }
}

impl Transitions {
    /// Parse the CSS shorthand.
    pub fn parse(text: &str) -> Result<Transitions, ParseError> {
        let text = text.trim();
        if text.is_empty() || text.eq_ignore_ascii_case("none") {
            return Ok(Transitions::NONE);
        }
        let mut out = Vec::new();
        let mut declarations = split_top_level(text, ',').peekable();
        let mut seen_decl = false;
        while let Some(decl) = declarations.next() {
            let multiple_declarations = seen_decl || declarations.peek().is_some();
            seen_decl = true;
            let decl = decl.trim();
            let mut parts = [""; 4];
            let mut nparts = 0usize;
            for p in split_top_level(decl, ' ').filter(|p| !p.is_empty()) {
                if nparts == 4 {
                    return Err(ParseError::BadShape(format!("`{decl}` has more than four parts: a transition is a property, a duration, an easing and a delay")));
                }
                parts[nparts] = p;
                nparts += 1;
            }
            if nparts == 0 {
                return Err(ParseError::BadShape(format!(
                    "`{text}` has an empty entry: each comma separates two transitions"
                )));
            }
            let mut property = None;
            let mut disabled = false;
            let mut duration = 0.0;
            let mut delay = 0.0;
            let mut timing = None;
            let mut times = 0;
            for &part in &parts[..nparts] {
                if let Some(t) = word::time(part) {
                    match times {
                        0 => duration = t,
                        1 => delay = t,
                        _ => return Err(ParseError::BadShape(format!("`{decl}` has a third time: a transition takes a duration, then a delay"))),
                    }
                    times += 1;
                } else if word::time_like(part) {
                    return Err(ParseError::BadTime(part.to_string()));
                } else if word::is_number(part) {
                    // A number is never a property or an easing here: a time
                    // written without its unit.
                    return Err(ParseError::BadTime(part.to_string()));
                } else if part.eq_ignore_ascii_case("none") {
                    if multiple_declarations || property.is_some() || disabled {
                        return Err(ParseError::BadShape(format!(
                            "`{text}` must name `none` as its only transition property"
                        )));
                    }
                    disabled = true;
                } else if let Some(named) = transition_property_ascii_ci(part) {
                    if property.is_some() || disabled {
                        return Err(ParseError::BadShape(format!("`{decl}` names two properties: a transition names one (`all` for every one)")));
                    }
                    property = Some(named);
                } else {
                    match easing(part) {
                        Ok(value) if timing.is_none() => timing = Some(value),
                        Ok(_) => {
                            return Err(ParseError::BadShape(format!(
                                "`{decl}` has two easings: a transition takes one"
                            )))
                        }
                        Err(ParseError::BadEasing(_)) if property.is_none() && !disabled => {
                            return Err(ParseError::UnknownProperty(part.to_string()))
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
            let t = Transition {
                property: property.unwrap_or(TransitionProperty::All),
                duration,
                delay,
                timing: timing.unwrap_or(TimingFunction::Easing(Easing::Ease)),
            };
            t.validate().map_err(ParseError::Invalid)?;
            if disabled {
                return Ok(Transitions::NONE);
            }
            if !multiple_declarations {
                return Ok(Transitions(vec![t]));
            }
            out.push(t);
        }
        let ts = Transitions(out);
        ts.validate().map_err(ParseError::Invalid)?;
        Ok(ts)
    }
}

pub(crate) fn time(s: &str) -> Result<f64, ParseError> {
    word::time(s).ok_or_else(|| ParseError::BadTime(s.to_string()))
}

/// The functions an easing may be, each with its kind (LLP 1081 D8): CSS's,
/// and the spring Exact adds, spelled `-exact-` because WebKit's own
/// `-exact-spring()` takes other arguments in another order.
pub const EASING_FUNCTIONS: &[(&str, &str)] = &[
    ("cubic-bezier", "css CSS Easing 1"),
    ("steps", "css CSS Easing 1"),
    ("linear", "css CSS Easing 2"),
    ("-exact-spring", "exact LLP 1002"),
];

pub(crate) fn easing(s: &str) -> Result<TimingFunction, ParseError> {
    Ok(TimingFunction::Easing(
        match word::keyword(s, &word::EASING_KEYWORDS) {
            Some("linear") => Easing::Linear,
            Some("ease") => Easing::Ease,
            Some("ease-in") => Easing::EaseIn,
            Some("ease-out") => Easing::EaseOut,
            Some("ease-in-out") => Easing::EaseInOut,
            Some("step-start") => Easing::Steps {
                count: 1,
                position: StepPosition::JumpStart,
            },
            Some(_) => Easing::Steps {
                count: 1,
                position: StepPosition::JumpEnd,
            },
            None => {
                let (function, inner) =
                    call(s).ok_or_else(|| ParseError::BadEasing(s.to_string()))?;
                let bad = || ParseError::BadArguments {
                    text: s.to_string(),
                    function,
                };
                match function {
                    "cubic-bezier" => {
                        let [x1, y1, x2, y2] = fixed_numbers::<4>(inner).ok_or_else(bad)?;
                        Easing::CubicBezier { x1, y1, x2, y2 }
                    }
                    // A count and at most one position (CSS Easing 1 §3.1).
                    "steps" => {
                        if inner.trim().is_empty() {
                            return Err(bad());
                        }
                        let mut iter = split_top_level(inner, ',');
                        let first = iter.next().ok_or_else(bad)?.trim();
                        let second = iter.next().map(str::trim);
                        if iter.next().is_some() {
                            return Err(bad());
                        }
                        let count = first.parse::<u16>().ok().ok_or_else(bad)?;
                        const POSITIONS: [&str; 6] = [
                            "jump-end",
                            "end",
                            "jump-start",
                            "start",
                            "jump-none",
                            "jump-both",
                        ];
                        let position = match second.map(|a| word::keyword(a, &POSITIONS)) {
                            None | Some(Some("jump-end" | "end")) => StepPosition::JumpEnd,
                            Some(Some("jump-start" | "start")) => StepPosition::JumpStart,
                            Some(Some("jump-none")) => StepPosition::JumpNone,
                            Some(Some(_)) => StepPosition::JumpBoth,
                            Some(None) => return Err(bad()),
                        };
                        Easing::Steps { count, position }
                    }
                    "linear" => Easing::PiecewiseLinear(linear_stops(inner).ok_or_else(bad)?),
                    _ => {
                        let config = if inner.trim().is_empty() {
                            SpringConfig::default()
                        } else {
                            let [stiffness, damping, mass] =
                                fixed_numbers::<3>(inner).ok_or_else(bad)?;
                            SpringConfig {
                                stiffness,
                                damping,
                                mass,
                            }
                        };
                        return Ok(TimingFunction::Spring(config));
                    }
                }
            }
        },
    ))
}

fn transition_property_ascii_ci(part: &str) -> Option<TransitionProperty> {
    let bytes = part.as_bytes();
    if bytes.len() > 32 || !bytes.is_ascii() {
        return None;
    }
    if !bytes.iter().any(u8::is_ascii_uppercase) {
        return TransitionProperty::from_name(part);
    }
    let mut lower = [0u8; 32];
    for (dst, &src) in lower.iter_mut().zip(bytes) {
        *dst = src.to_ascii_lowercase();
    }
    let name = std::str::from_utf8(&lower[..bytes.len()]).ok()?;
    TransitionProperty::from_name(name)
}

/// `linear()`'s stops, `None` when an argument is not one, or when fewer
/// than two are written (a stop with two positions is still one).
fn linear_stops(inner: &str) -> Option<Vec<LinearStop>> {
    if inner.trim().is_empty() {
        return None;
    }
    let mut stops: Vec<LinearStop> = Vec::with_capacity(4);
    let mut raw_args = 0usize;
    for raw in split_top_level(inner, ',') {
        raw_args += 1;
        // CSS white space is ASCII's: a no-break space separates nothing.
        let mut fields = raw.split_ascii_whitespace();
        let first = fields.next()?;
        let (second, third) = (fields.next(), fields.next());
        if fields.next().is_some() {
            return None;
        }
        // `<number> && <percentage>{0,2}` (CSS Easing 2 §2.1): the number
        // comes before the positions or after them, not between two of them.
        let (output, p1, p2) = match (word::number(first), second, third) {
            (Some(output), p1, p2) => (output, p1, p2),
            (None, Some(last), None) => (word::number(last)?, Some(first), None),
            (None, Some(p2), Some(last)) => (word::number(last)?, Some(first), Some(p2)),
            (None, None, _) => return None,
        };
        let Some(p1) = p1 else {
            stops.push(LinearStop {
                input: f64::NAN,
                output,
            });
            continue;
        };
        for field in std::iter::once(p1).chain(p2) {
            let input = field
                .strip_suffix('%')
                .and_then(word::number)
                .map(|value| value / 100.0)?;
            stops.push(LinearStop { input, output });
        }
    }
    if raw_args < 2 || stops.is_empty() {
        return None;
    }

    // CSS Easing 2's fixup: default the endpoints, clamp authored positions
    // to the greatest preceding position, then evenly distribute each run of
    // omitted positions between its authored neighbours.
    if stops[0].input.is_nan() {
        stops[0].input = 0.0;
    }
    let last = stops.len() - 1;
    if stops[last].input.is_nan() {
        stops[last].input = 1.0;
    }
    let mut greatest = f64::NEG_INFINITY;
    for stop in &mut stops {
        if !stop.input.is_nan() {
            if stop.input < greatest {
                stop.input = greatest;
            }
            greatest = stop.input;
        }
    }
    let mut start = 0;
    while start + 1 < stops.len() {
        if !stops[start + 1].input.is_nan() {
            start += 1;
            continue;
        }
        let end = (start + 2..stops.len())
            .find(|&i| !stops[i].input.is_nan())
            .expect("the last linear stop has a position");
        let from = stops[start].input;
        let to = stops[end].input;
        let width = (end - start) as f64;
        for (offset, stop) in stops[start + 1..end].iter_mut().enumerate() {
            stop.input = from + (to - from) * (offset + 1) as f64 / width;
        }
        start = end;
    }
    Some(stops)
}

/// An easing function's call: the function, by its name in any case
/// ([`word::easing_call`]), and its borrowed argument text.
fn call(s: &str) -> Option<(&'static str, &str)> {
    let function = word::easing_call(s)?;
    let inner = s[function.len() + 1..].strip_suffix(')')?;
    Some((function, inner))
}

fn fixed_numbers<const N: usize>(inner: &str) -> Option<[f64; N]> {
    if inner.trim().is_empty() {
        return None;
    }
    let mut out = [0.0; N];
    let mut count = 0usize;
    for arg in split_top_level(inner, ',') {
        if count == N {
            return None;
        }
        out[count] = word::number(arg.trim())?;
        count += 1;
    }
    (count == N).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::property::Property;

    /// A `linear()` stop is `<number> && <percentage>{0,2}` (CSS Easing 2
    /// §2.1): its positions may come before its number, as in Chrome, but a
    /// number between two positions is no stop.
    #[test]
    fn a_linear_stops_positions_may_come_before_its_number() {
        let curve = |text: &str| {
            let parsed = Transitions::parse(&format!("opacity 1s {text}")).unwrap();
            let TimingFunction::Easing(Easing::PiecewiseLinear(stops)) = &parsed.0[0].timing else {
                panic!("{text}")
            };
            stops
                .iter()
                .map(|stop| (stop.input, stop.output))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            curve("linear(0, 25% 0.5, 1)"),
            [(0.0, 0.0), (0.25, 0.5), (1.0, 1.0)]
        );
        assert_eq!(
            curve("linear(0, 25% 75% 0.5, 1)"),
            curve("linear(0, 0.5 25% 75%, 1)")
        );
        assert_eq!(curve("linear(25% 0, 1)"), curve("linear(0 25%, 1)"));
        assert_eq!(
            curve("LINEAR(0, 25% 0.5, 1)"),
            curve("linear(0, 0.5 25%, 1)")
        );
        for text in [
            "opacity 1s linear(0, 25% 0.5 75%, 1)",
            "opacity 1s linear(25%, 1)",
            "opacity 1s linear(0, 25% 50%, 1)",
            "opacity 1s linear(0, 25% 50% 75% 0.5, 1)",
            "opacity 1s linear(0, 0.5 0.7, 1)",
            "opacity 1s linear(0, 25%\u{a0}0.5, 1)",
            "opacity 1s linear(0, 0.5\u{a0}25%, 1)",
        ] {
            assert!(Transitions::parse(text).is_err(), "{text}");
        }
        assert!(crate::Animations::parse("fade 1s linear(0, 25% 0.5, 1)").is_ok());
    }

    #[test]
    fn spring_shorthand_refuses_non_finite_derived_coefficients() {
        assert!(Transitions::parse("opacity -exact-spring(100, 1e200, 1)").is_err());
    }

    #[test]
    fn css_shorthand_parses_and_bad_forms_are_refused_by_name() {
        let t = Transitions::parse("opacity 250ms ease-in-out, all 0.5s cubic-bezier(0.4, 0, 0.2, 1) 100ms, translate -exact-spring(180, 12, 1)").unwrap();
        assert_eq!(t.0.len(), 3);
        assert_eq!(t.0[0].duration, 0.25);
        assert_eq!(t.0[0].timing, TimingFunction::Easing(Easing::EaseInOut));
        assert_eq!(t.0[1].delay, 0.1);
        assert!(
            matches!(t.0[1].timing, TimingFunction::Easing(Easing::CubicBezier { x1, .. }) if x1 == 0.4)
        );
        assert!(
            matches!(t.0[2].timing, TimingFunction::Spring(SpringConfig { stiffness, .. }) if stiffness == 180.0)
        );
        assert_eq!(t.0[2].duration, 0.0);
        // A bare duration is `all`; `ease` is the default easing.
        let t = Transitions::parse("0.3s").unwrap();
        assert_eq!(t.0[0].property, TransitionProperty::All);
        assert_eq!(t.0[0].timing, TimingFunction::Easing(Easing::Ease));
        let t = Transitions::parse("ease 1s").unwrap();
        assert_eq!(t.0[0].property, TransitionProperty::All);
        assert_eq!(t.0[0].duration, 1.0);
        assert_eq!(t.0[0].timing, TimingFunction::Easing(Easing::Ease));
        let t = Transitions::parse("linear 200ms").unwrap();
        assert_eq!(t.0[0].property, TransitionProperty::All);
        assert_eq!(t.0[0].duration, 0.2);
        let t = Transitions::parse("1s opacity").unwrap();
        assert_eq!(
            t.0[0].property,
            TransitionProperty::Property(Property::Opacity)
        );
        assert_eq!(t.0[0].duration, 1.0);
        assert_eq!(Transitions::parse("none").unwrap(), Transitions::NONE);
        assert_eq!(
            Transitions::parse("width 1s"),
            Err(ParseError::UnknownProperty("width".into()))
        );
        assert_eq!(
            Transitions::parse("opacity 1"),
            Err(ParseError::BadTime("1".into())),
            "a unitless number is a time without its unit"
        );
        assert_eq!(
            Transitions::parse("0.3 opacity"),
            Err(ParseError::BadTime("0.3".into()))
        );
        assert_eq!(
            Transitions::parse("opacity 1s bounce"),
            Err(ParseError::BadEasing("bounce".into()))
        );
        assert!(matches!(
            Transitions::parse("opacity 1s ease linear"),
            Err(ParseError::BadShape(_))
        ));
        assert!(matches!(
            Transitions::parse("opacity scale 1s"),
            Err(ParseError::BadShape(_))
        ));
        assert!(matches!(
            Transitions::parse("opacity 1s -exact-spring(1,2,3)"),
            Err(ParseError::Invalid(TransitionError::SpringDeclaresDuration))
        ));
        assert!(matches!(
            Transitions::parse("opacity 1s steps(0)"),
            Err(ParseError::Invalid(_))
        ));
        let steps = Transitions::parse("opacity 1s steps(4, jump-both)").unwrap();
        assert!(matches!(
            steps.0[0].timing,
            TimingFunction::Easing(Easing::Steps {
                count: 4,
                position: StepPosition::JumpBoth
            })
        ));
        let lin = Transitions::parse("opacity 1s linear(0, 0.9 50%, 1)").unwrap();
        let TimingFunction::Easing(Easing::PiecewiseLinear(stops)) = &lin.0[0].timing else {
            panic!()
        };
        assert_eq!(stops.len(), 3);
        assert_eq!((stops[1].input, stops[1].output), (0.5, 0.9));

        let lin = Transitions::parse("opacity 1s linear(0, 0.2, 0.6 60%, 0.8, 1)").unwrap();
        let TimingFunction::Easing(Easing::PiecewiseLinear(stops)) = &lin.0[0].timing else {
            panic!()
        };
        assert_eq!(
            stops
                .iter()
                .map(|stop| (stop.input, stop.output))
                .collect::<Vec<_>>(),
            [(0.0, 0.0), (0.3, 0.2), (0.6, 0.6), (0.8, 0.8), (1.0, 1.0)]
        );
        let lin = Transitions::parse("opacity 1s linear(0 0% 20%, 1 80% 100%)").unwrap();
        let TimingFunction::Easing(Easing::PiecewiseLinear(stops)) = &lin.0[0].timing else {
            panic!()
        };
        assert_eq!(
            stops
                .iter()
                .map(|stop| (stop.input, stop.output))
                .collect::<Vec<_>>(),
            [(0.0, 0.0), (0.2, 0.0), (0.8, 1.0), (1.0, 1.0)]
        );
    }

    #[test]
    fn a_refusal_states_the_rule_in_words() {
        for (text, says) in [
            (
                "opacity 0.3",
                "`0.3` is not a time: a time is a number with `s` or `ms`",
            ),
            (
                "opacity 1s bounce",
                "`bounce` is neither a time (a number with `s` or `ms`) nor an easing: linear,",
            ),
            ("opacity -1s", "a duration is 0 or more"),
            (
                "opacity 1s ease linear",
                "has two easings: a transition takes one",
            ),
            (
                "opacity 0.3s 0.1s 0.2s",
                "has a third time: a transition takes a duration, then a delay",
            ),
            ("opacity scale 1s", "names two properties"),
            (
                "opacity 1s, ",
                "has an empty entry: each comma separates two transitions",
            ),
            (
                "opacity 1s ease 0s opacity linear",
                "has more than four parts",
            ),
            (
                "opacity cubic-bezier(0.4, 0, 0.2)",
                "`cubic-bezier()` takes four numbers: x1, y1, x2, y2",
            ),
            (
                "opacity 1s steps(1.5)",
                "`steps()` takes a whole number of steps",
            ),
            (
                "opacity 1s steps(4, jump-sideways)",
                "then optionally a position: jump-start,",
            ),
            ("opacity 1s linear(x)", "`linear()` takes stops"),
            (
                "opacity -exact-spring(1, 2)",
                "`-exact-spring()` takes no numbers, or three",
            ),
            (
                "cubic-bezier(1) opacity",
                "`cubic-bezier()` takes four numbers",
            ),
            // A word Rust reads as a number is no CSS number: no unit is missing.
            ("opacity inf", "`inf` is neither a time"),
            ("opacity NaN", "`NaN` is neither a time"),
            (
                "opacity .5",
                "`.5` is not a time: a time is a number with `s` or `ms`",
            ),
            ("opacity 1e2", "`1e2` is not a time"),
            ("opacity 1.2.3s", "`1.2.3s` is not a time"),
            ("opacity 1e999s", "a transition's duration is finite"),
            ("opacity 0s 1e999s", "a transition's delay is finite"),
            (
                "opacity -exact-spring() 0.2s",
                "write no time, or `0s` and then the delay",
            ),
            (
                "opacity -exact-spring(1e999, 1, 1)",
                "a spring's stiffness is finite",
            ),
            (
                "opacity -exact-spring(100, 1e200, 1)",
                "use a larger mass, or a smaller stiffness or damping",
            ),
            ("opacity 1s steps(0)", "`steps()` takes at least one step"),
            (
                "opacity 1s cubic-bezier(2, 0, 0.2, 1)",
                "control point's x is from 0 to 1",
            ),
            (
                "opacity 1s -exact-spring(1, 2, 3)",
                "write no time, or `0s` and then the delay",
            ),
            ("opacity -exact-spring(0, 2, 3)", "stiffness is above 0"),
            (
                "width 1s",
                "`width` is not a property a transition animates",
            ),
        ] {
            let message = Transitions::parse(text).unwrap_err().to_string();
            assert!(message.contains(says), "{text}: {message}");
        }
    }

    /// A unit, a keyword, a function's name and a property's name match
    /// in any ASCII case, as CSS's do (CSS Values 4 §2.1, §6.1); a refusal
    /// names the word as written.
    #[test]
    fn a_transition_reads_in_any_ascii_case() {
        for text in [
            "opacity 0.3S EASE",
            "OPACITY 300MS Ease-In-Out 0.1S",
            "Opacity 0.3s Cubic-Bezier(0.4, 0, 0.2, 1)",
            "opacity 0.3s STEPS(4, Jump-Both)",
            "opacity 0.3s steps(2, START)",
            "ALL 0.3s Step-Start",
            "Background-Color 0.3s LINEAR(0, 0.5 50%, 1)",
            "Scale -EXACT-SPRING(180, 12, 1)",
            "-Exact-Tint-Color 1s, Border-Color 2E2MS",
            "NONE",
            "None",
        ] {
            let parsed = Transitions::parse(text);
            assert!(parsed.is_ok(), "{text}: {parsed:?}");
            assert_eq!(
                parsed,
                Transitions::parse(&text.to_ascii_lowercase()),
                "{text}"
            );
        }
        for (text, refused) in [
            (
                "opacity 0.3S Bounce",
                ParseError::BadEasing("Bounce".into()),
            ),
            ("opacity 0.3", ParseError::BadTime("0.3".into())),
            ("opacity 1.S", ParseError::BadTime("1.S".into())),
            ("Width 1S", ParseError::UnknownProperty("Width".into())),
            // Rust reads `inf` as a number; CSS does not, so no time is infinite.
            ("opacity INFS", ParseError::BadEasing("INFS".into())),
        ] {
            assert_eq!(Transitions::parse(text), Err(refused), "{text}");
        }
        assert!(Transitions::parse("opacity 1s STEPS(4, Sideways)")
            .unwrap_err()
            .to_string()
            .starts_with("`STEPS(4, Sideways)`: `steps()` takes"));
    }

    /// `linear()` takes at least two stops as written, before a stop with two
    /// positions is split in two (CSS Easing 2): `linear(0 0% 100%)` is one
    /// stop and must be refused.
    #[test]
    fn linear_takes_two_stops_as_written() {
        for text in [
            "opacity 1s linear(0 0% 100%)",
            "opacity 1s linear(0.5 25% 75%)",
        ] {
            assert!(
                matches!(
                    Transitions::parse(text),
                    Err(ParseError::BadArguments {
                        function: "linear",
                        ..
                    })
                ),
                "{text}: {:?}",
                Transitions::parse(text)
            );
            assert!(
                crate::Animations::parse(&text.replace("opacity", "fade")).is_err(),
                "{text}"
            );
        }
        assert!(Transitions::parse("opacity 1s linear(0 0% 50%, 1 50% 100%)").is_ok());
    }

    /// CSS white space (CSS Syntax 3 §4.2) separates a shorthand's words: a
    /// tab, a line feed, a carriage return or a form feed reads as a space.
    #[test]
    fn any_css_white_space_separates_a_shorthands_words() {
        let spaced = Transitions::parse("opacity 1s cubic-bezier(0.4, 0, 0.2, 1) 2s").unwrap();
        for text in [
            "opacity\t1s cubic-bezier(0.4, 0, 0.2, 1) 2s",
            "opacity 1s\ncubic-bezier(0.4, 0, 0.2, 1)\r\n2s",
            "opacity\u{c}1s cubic-bezier(\n  0.4,\n  0,\n  0.2,\n  1\n) 2s",
        ] {
            assert_eq!(Transitions::parse(text), Ok(spaced.clone()), "{text:?}");
        }
        let spaced =
            crate::Animations::parse("spin 1s cubic-bezier(0.4, 0, 0.2, 1) infinite, fade 2s")
                .unwrap();
        for text in [
            "spin\t1s cubic-bezier(0.4, 0, 0.2, 1)\tinfinite,\nfade 2s",
            "spin\n1s\ncubic-bezier(\n0.4,\n0,\n0.2,\n1\n)\ninfinite,\r\nfade\u{c}2s",
        ] {
            assert_eq!(
                crate::Animations::parse(text),
                Ok(spaced.clone()),
                "{text:?}"
            );
        }
    }
}
