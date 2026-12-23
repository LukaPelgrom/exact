//! `calc()`, `min()`, `max()` and `clamp()` in a canvas colour or font
//! (CSS Values 4 §10). The caller resolves literals in the property's units.
//! `canvas/tests/cases.txt` checks this evaluator and `canvas/calc.js`
//! against the same Chrome results.

/// Powers of percentages, angles and lengths (CSS Values 4 §10.9).
/// Intermediate units cancel even across parentheses, as in `(2px * 3px) / 1px`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind([isize; 3]);

impl Kind {
    /// A unitless number.
    pub const NUMBER: Self = Self([0, 0, 0]);
    /// An unresolved percentage.
    pub const PERCENT: Self = Self([1, 0, 0]);
    /// An angle in degrees.
    pub const ANGLE: Self = Self([0, 1, 0]);
    /// A length in px.
    pub const LENGTH: Self = Self([0, 0, 1]);

    // A percentage can cancel the other unit in a ratio. Keep its own
    // exponent until the product is used, including inside parentheses.
    fn resolved(self) -> Self {
        let [pct, angle, length] = self.0;
        if (length == 0 && angle + pct == 0) || (angle == 0 && length + pct == 0) {
            Self::NUMBER
        } else if angle == 0 && length != 0 && length + pct == 1 {
            Self::LENGTH
        } else {
            self
        }
    }
}

/// A value and what it measures.
pub type Quantity = (f64, Kind);

/// Chrome bounds CSS numbers to the float range before applying units.
pub fn number(t: &str) -> Option<f64> {
    if !exact_num::is_css_number(t) {
        return None;
    }
    let (value, _) = exact_num::scan_decimal(t.as_bytes())?;
    Some(value.clamp(f64::from(f32::MIN), f64::from(f32::MAX)))
}

/// Pixels per lowercase absolute length unit.
pub fn absolute_scale(unit: &[u8]) -> Option<f64> {
    Some(match unit {
        b"px" => 1.,
        b"pt" => 4. / 3.,
        b"pc" => 16.,
        b"in" => 96.,
        b"cm" => 96. / 2.54,
        b"mm" => 96. / 25.4,
        b"q" => 96. / 101.6,
        _ => return None,
    })
}

pub(super) fn color_literal(t: &str) -> Option<Quantity> {
    if let Some(n) = t.strip_suffix('%') {
        return Some((number(n)?, Kind::PERCENT));
    }
    if let Some((n, scale)) = super::angle_unit(t) {
        return Some((number(n)? * scale, Kind::ANGLE));
    }
    let n = t.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    if n.len() == t.len() {
        return Some((number(t)?, Kind::NUMBER));
    }
    let mut buf = [0; 2];
    let unit = super::legacy::ascii_key(&t[n.len()..], &mut buf)?;
    Some((number(n)? * absolute_scale(unit)?, Kind::LENGTH))
}

/// How deep functions and parentheses nest, as in the kernel's lengths.
const MAX_DEPTH: u32 = 32;

/// The value of the math function `text` starts with, and the function's
/// length in bytes. `literal` reads one number, percentage or dimension.
pub fn math(text: &str, literal: fn(&str) -> Option<Quantity>) -> Option<(Quantity, usize)> {
    let read = |percent| {
        let mut r = Reader {
            text,
            at: 0,
            depth: 0,
            literal,
            percent,
        };
        let name = r.word();
        if name.is_empty() || !r.eat(b'(') {
            return None;
        }
        let value = r.function(name)?;
        Some((value, r.at))
    };
    let ((value, kind), end) = read(Kind::PERCENT).or_else(|| {
        // Sums and comparisons inside a ratio need a common unit.
        // A percentage can stand for that unit only if it cancels.
        if !text.contains('%') {
            return None;
        }
        [Kind::LENGTH, Kind::ANGLE]
            .into_iter()
            .filter_map(read)
            .find(|((_, kind), _)| *kind == Kind::NUMBER)
    })?;
    // A NaN that leaves the outermost function is zero.
    let value = if value.is_nan() {
        0.0
    } else {
        value.clamp(f32::MIN.into(), f32::MAX.into())
    };
    Some(((value, kind.resolved()), end))
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    depth: u32,
    literal: fn(&str) -> Option<Quantity>,
    percent: Kind,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    /// Skip white space and comments. A comment alone does not separate `+`
    /// or `-` from its operands.
    fn space(&mut self) -> bool {
        let mut found = false;
        loop {
            if matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')) {
                found = true;
                self.at += 1;
            } else if let Some(comment) = self.text[self.at..].strip_prefix("/*") {
                self.at = match comment.find("*/") {
                    Some(end) => self.at + end + 4,
                    None => self.text.len(),
                };
            } else {
                return found;
            }
        }
    }

    /// A name, or a number with its sign and unit.
    fn word(&mut self) -> &'a str {
        let rest = &self.text[self.at..];
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || b"_.%+-".contains(b))
            .count();
        self.at += len;
        &rest[..len]
    }

    fn sum(&mut self) -> Option<Quantity> {
        let mut sum = self.product()?;
        loop {
            let start = self.at;
            let spaced = self.space();
            let sign = match self.peek() {
                Some(b'+') if spaced => 1.0,
                Some(b'-') if spaced => -1.0,
                _ => {
                    self.at = start;
                    return Some(sum);
                }
            };
            self.at += 1;
            if !self.space() {
                return None;
            }
            let (value, kind) = self.product()?;
            if kind != sum.1 {
                return None;
            }
            sum.0 += sign * value;
        }
    }

    fn product(&mut self) -> Option<Quantity> {
        let (mut result, mut units) = self.value()?;
        loop {
            let start = self.at;
            self.space();
            let sign = if self.eat(b'*') {
                1
            } else if self.eat(b'/') {
                -1
            } else {
                self.at = start;
                return Some((result, units));
            };
            let (value, kind) = self.value()?;
            if sign == 1 {
                result *= value;
            } else {
                result /= value;
            }
            for (power, rhs) in units.0.iter_mut().zip(kind.0) {
                *power += sign * rhs;
            }
        }
    }

    fn value(&mut self) -> Option<Quantity> {
        self.space();
        let word = self.word();
        if self.eat(b'(') {
            return self.function(word);
        }
        let constants = [
            ("e", core::f64::consts::E),
            ("pi", core::f64::consts::PI),
            ("infinity", f64::INFINITY),
            ("-infinity", f64::NEG_INFINITY),
            ("nan", f64::NAN),
        ];
        match constants
            .iter()
            .find(|(name, _)| word.eq_ignore_ascii_case(name))
        {
            Some(&(_, value)) => Some((value, Kind::NUMBER)),
            None => match (self.literal)(word)? {
                (n, Kind::PERCENT) => Some((n, self.percent)),
                other => Some(other),
            },
        }
    }

    /// What follows `name(`, up to its `)`. Bare parentheses have no name.
    fn function(&mut self, name: &str) -> Option<Quantity> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        let is = |other: &str| name.eq_ignore_ascii_case(other);
        let value = if name.is_empty() || is("calc") {
            self.sum()?
        } else if is("min") {
            self.fold(min)?
        } else if is("max") {
            self.fold(max)?
        } else if is("clamp") {
            self.clamp()?
        } else {
            return None;
        };
        self.space();
        self.depth -= 1;
        self.eat(b')').then_some(value)
    }

    fn comma(&mut self) -> bool {
        self.space();
        self.eat(b',')
    }

    fn fold(&mut self, pick: fn(f64, f64) -> f64) -> Option<Quantity> {
        let mut picked = self.sum()?;
        while self.comma() {
            let (value, kind) = self.sum()?;
            if kind != picked.1 {
                return None;
            }
            picked.0 = pick(picked.0, value);
        }
        Some(picked)
    }

    /// A `none` bound leaves that side of `clamp()` open.
    fn clamp(&mut self) -> Option<Quantity> {
        let low = self.bound()?;
        let (mut value, kind) = self.comma().then(|| self.sum())??;
        let high = self.comma().then(|| self.bound())??;
        if [low, high].iter().flatten().any(|bound| bound.1 != kind) {
            return None;
        }
        if let Some((high, _)) = high {
            value = min(value, high);
        }
        if let Some((low, _)) = low {
            value = max(value, low);
        }
        Some((value, kind))
    }

    fn bound(&mut self) -> Option<Option<Quantity>> {
        self.space();
        let start = self.at;
        if self.word().eq_ignore_ascii_case("none") {
            return Some(None);
        }
        self.at = start;
        self.sum().map(Some)
    }
}

/// CSS propagates NaN and orders negative zero before positive zero.
fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a.total_cmp(&b).is_le() {
        a
    } else {
        b
    }
}

fn max(a: f64, b: f64) -> f64 {
    -min(-a, -b)
}
