//! Number text as std reads and writes it, without std's tables.
//!
//! @ref LLP 1047 §6 (the core diet)
//!
//! `str::parse::<f64>()` links `core`'s decimal-to-float machinery, whose
//! Eisel–Lemire table alone is 10 KB of incompressible wasm data. A correctly
//! rounded parse has exactly one answer, so this one — the exact fast
//! path, an exact `u128` path for up to 19 digits and exponents to ±27 (what
//! `JSON.stringify` writes), then exact big-integer arithmetic — returns
//! std's bits for every input.
//! The grammar, the exponent's saturation and the error messages are std's
//! too. The tests hold it to std, bit for bit.
//!
//! Writing is the same trade: core's float printer (Grisu with Dragon
//! behind it, about 23 KB of wasm) prints one text per value and format, so
//! [`Shortest`], [`Shortest32`], [`ShortestDebug`], [`Exponent`] and
//! [`Fixed`] print exactly core's `{}`, `{:?}`, `{:e}` and `{:.N}`.
//!
//! And text built on a page's first paths skips `core::fmt` itself:
//! [`text!`] and [`push_text!`] fill a template's `{}` holes with each
//! [`Piece`]'s text (strings, integers, `bool`, [`Shortest`]), as
//! `format!` and `write!` would.

#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
extern crate alloc;

use alloc::{string::String, vec::Vec};
use core::cmp::Ordering;
use core::fmt;

pub mod date;
mod js;
mod piece;
mod text;
pub use js::{js, push_js};
pub use piece::{fill, fill_into, Piece};
pub use text::{Exponent, Fixed, Shortest, Shortest32, ShortestDebug};

#[cfg(test)]
mod piece_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_tests;

/// Why text is not a float: std's `core::num::ParseFloatError`, with the same
/// `Display` and `Debug` text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFloatError {
    kind: FloatErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FloatErrorKind {
    Empty,
    Invalid,
}

impl fmt::Display for ParseFloatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(match self.kind {
            FloatErrorKind::Empty => "cannot parse float from empty string",
            FloatErrorKind::Invalid => "invalid float literal",
        })
    }
}

impl core::error::Error for ParseFloatError {}

/// `s` as an `f64`: exactly `s.parse::<f64>()`.
pub fn parse_f64(s: &str) -> Result<f64, ParseFloatError> {
    parse(s.as_bytes(), &F64).map(f64::from_bits)
}

/// Read a signed decimal prefix and its byte count. A trailing point is valid.
/// An incomplete exponent stays in the input for the caller to interpret.
pub fn scan_decimal(s: &[u8]) -> Option<(f64, usize)> {
    const POW10: [f64; 16] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
    ];
    let mut i = usize::from(matches!(s.first(), Some(b'+' | b'-')));
    let mut mantissa = 0u64;
    let mut digits = |i: &mut usize| {
        let start = *i;
        while let Some(b'0'..=b'9') = s.get(*i) {
            mantissa = mantissa
                .wrapping_mul(10)
                .wrapping_add(u64::from(s[*i] - b'0'));
            *i += 1;
        }
        *i - start
    };
    let int = digits(&mut i);
    let frac = if s.get(i) == Some(&b'.') {
        i += 1;
        digits(&mut i)
    } else {
        0
    };
    if int + frac == 0 {
        return None;
    }
    let end = i;
    if matches!(s.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        j += usize::from(matches!(s.get(j), Some(b'+' | b'-')));
        if s.get(j).is_some_and(u8::is_ascii_digit) {
            i = j + 1;
            while s.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
    }
    // At 15 digits both operands are exact, so division rounds just once.
    // Longer inputs may have wrapped the accumulator and use the full reader.
    let value = if i == end && int + frac <= 15 {
        let v = mantissa as f64 / POW10[frac];
        if s[0] == b'-' {
            -v
        } else {
            v
        }
    } else {
        f64::from_bits(parse(&s[..i], &F64).ok()?)
    };
    Some((value, i))
}

/// `s` as an `f32`: exactly `s.parse::<f32>()`.
pub fn parse_f32(s: &str) -> Result<f32, ParseFloatError> {
    parse(s.as_bytes(), &F32).map(|bits| f32::from_bits(bits as u32))
}

/// The nearest signed hundredth of a percentage point that round-trips to the stored percent.
pub fn roundtrip_basis_points(percent: f32) -> Option<i32> {
    let scaled = f64::from(percent) * 100.;
    let points = (scaled + 0.5_f64.copysign(scaled)) as i32;
    ((f64::from(points) / 100.) as f32 == percent).then_some(points)
}

/// Whether `word` is in CSS's number syntax,
/// `[+-]?(\d+|\d*\.\d+)(e[+-]?\d+)?`, with `e` in either case.
pub fn is_css_number(word: &str) -> bool {
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let unsigned = word.strip_prefix(['+', '-']).unwrap_or(word);
    let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    let number = match mantissa.split_once('.') {
        Some((int, frac)) => (int.is_empty() || digits(int)) && digits(frac),
        None => digits(mantissa),
    };
    number && digits(exponent)
}

/// Parse a finite CSS number directly at the precision of a native style row.
pub fn css_f32(word: &str) -> Option<f32> {
    if !is_css_number(word) {
        return None;
    }
    parse_f32(word).ok().filter(|n| n.is_finite())
}

/// Parse a finite CSS number before units or property-specific range checks.
pub fn css_f64(word: &str) -> Option<f64> {
    if !is_css_number(word) {
        return None;
    }
    parse_f64(word).ok().filter(|n| n.is_finite())
}

/// A positive CSS percentage as a ratio (LLP 1121 D6).
pub fn css_percent(s: &str) -> Option<f64> {
    let ratio = css_f64(s.strip_suffix('%')?)? / 100.0;
    (ratio > 0.0).then_some(ratio)
}

/// An IEEE 754 binary format, as the one code path both widths share.
struct Format {
    /// Explicit mantissa bits.
    p: u32,
    /// Exponent of the last mantissa bit of the smallest subnormal.
    min_e2: i32,
    /// Exponent of the last mantissa bit of the largest finite value.
    max_e2: i32,
    /// Below `10^(min_k)` a value rounds to zero; at `10^(max_k)` and
    /// above it is infinite (`k` is the decimal exponent past the first
    /// significant digit).
    min_k: i64,
    max_k: i64,
    sign: u64,
    inf: u64,
    nan: u64,
    /// the exact fast path: a mantissa and a power of ten both
    /// exactly representable make one correctly rounded operation.
    fast_mantissa: u64,
    fast_exp: i64,
}

const F64: Format = Format {
    p: 52,
    min_e2: -1074,
    max_e2: 971,
    min_k: -324,
    max_k: 309,
    sign: 1 << 63,
    inf: 0x7ff0_0000_0000_0000,
    nan: 0x7ff8_0000_0000_0000,
    fast_mantissa: 1 << 53,
    fast_exp: 22,
};

const F32: Format = Format {
    p: 23,
    min_e2: -149,
    max_e2: 104,
    min_k: -46,
    max_k: 39,
    sign: 1 << 31,
    inf: 0x7f80_0000,
    nan: 0x7fc0_0000,
    fast_mantissa: 1 << 24,
    fast_exp: 10,
};

/// More significant digits than a halfway point between two adjacent
/// doubles can have (767); the rest only decide a tie (std keeps 768).
const MAX_DIGITS: usize = 800;

fn parse(s: &[u8], f: &Format) -> Result<u64, ParseFloatError> {
    let invalid = ParseFloatError {
        kind: FloatErrorKind::Invalid,
    };
    let Some(&first) = s.first() else {
        return Err(ParseFloatError {
            kind: FloatErrorKind::Empty,
        });
    };
    let sign = if first == b'-' { f.sign } else { 0 };
    let s = if first == b'-' || first == b'+' {
        &s[1..]
    } else {
        s
    };
    if s.is_empty() {
        return Err(invalid);
    }
    let bits = match decimal(s) {
        Some((int, frac, exp)) => value(int, frac, exp, f),
        None => special(s, f).ok_or(invalid)?,
    };
    Ok(bits | sign)
}

/// `digits [. digits] [(e|E) [+|-] digits]`, at least one mantissa digit and
/// nothing after: the integer digits, the fraction digits and the exponent,
/// which saturates as std's does (it stops growing at 0x10000).
fn decimal(s: &[u8]) -> Option<(&[u8], &[u8], i64)> {
    let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
    let i = digits(s);
    let (int, mut rest) = s.split_at(i);
    let mut frac: &[u8] = &[];
    if let Some((b'.', after)) = rest.split_first() {
        let j = digits(after);
        (frac, rest) = after.split_at(j);
    }
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let mut exp = 0i64;
    if let Some((&e, after)) = rest.split_first() {
        if e != b'e' && e != b'E' {
            return None;
        }
        let (negative, after) = match after.split_first() {
            Some((b'-', after)) => (true, after),
            Some((b'+', after)) => (false, after),
            _ => (false, after),
        };
        let j = digits(after);
        if j == 0 || j != after.len() {
            return None;
        }
        for &c in after {
            if exp < 0x10000 {
                exp = 10 * exp + i64::from(c - b'0');
            }
        }
        if negative {
            exp = -exp;
        }
    }
    Some((int, frac, exp))
}

/// `inf`, `infinity` or `nan`, in any case.
fn special(s: &[u8], f: &Format) -> Option<u64> {
    let is = |word: &[u8]| s.len() == word.len() && s.iter().zip(word).all(|(c, w)| c | 0x20 == *w);
    if is(b"inf") || is(b"infinity") {
        Some(f.inf)
    } else if is(b"nan") {
        Some(f.nan)
    } else {
        None
    }
}

/// The correctly rounded bits of `int.frac × 10^exp`, unsigned.
fn value(int: &[u8], frac: &[u8], exp: i64, f: &Format) -> u64 {
    let len = int.len() + frac.len();
    let at = |i: usize| {
        if i < int.len() {
            int[i]
        } else {
            frac[i - int.len()]
        }
    };
    let lead = (0..len).take_while(|&i| at(i) == b'0').count();
    let end = (lead..len)
        .rev()
        .find(|&i| at(i) != b'0')
        .map_or(lead, |i| i + 1);
    let n = end - lead;
    if n == 0 {
        return 0;
    }
    // The significant digits D, read as an integer, times 10^e10.
    let e10 = int.len() as i64 - end as i64 + exp;
    let k = e10 + n as i64;
    if k <= f.min_k {
        return 0;
    }
    if k > f.max_k {
        return f.inf;
    }
    if n <= 19 {
        let d = (lead..end).fold(0u64, |d, i| d * 10 + u64::from(at(i) - b'0'));
        if d <= f.fast_mantissa && e10.abs() <= f.fast_exp {
            return fast(d, e10, f);
        }
        if e10.abs() <= 27 {
            return medium(d, e10, f);
        }
    }
    let kept = n.min(MAX_DIGITS);
    let mut num = Big::from_u64(0);
    for i in lead..lead + kept {
        num.mul_add(10, u32::from(at(i) - b'0'));
    }
    exact(num, e10 + (n - kept) as i64, n > kept, f)
}

fn fast(d: u64, e10: i64, f: &Format) -> u64 {
    // The fast-path bound makes each power exact, including the cast for f32.
    let mut exp = e10.unsigned_abs();
    let (mut p, mut base) = (1f64, 10.0f64);
    while exp > 0 {
        if exp & 1 != 0 {
            p *= base;
        }
        exp >>= 1;
        base *= base;
    }
    if f.p == F32.p {
        let (x, p) = (d as f32, p as f32);
        u64::from(if e10 < 0 { x / p } else { x * p }.to_bits())
    } else {
        let x = d as f64;
        if e10 < 0 { x / p } else { x * p }.to_bits()
    }
}

/// `d × 10^e10` for `|e10| <= 27`, exactly: `10^e10 = 5^e10 × 2^e10`, and
/// `5^27` fits a `u64`. A product `d × 5^e10` is an exact `u128`; a quotient
/// `d / 5^-e10`, taken with the dividend at the top of a `u128`, keeps at
/// least 65 bits and folds its remainder into the last bit, a sticky bit that
/// breaks exact ties the way the dropped digits would. One `as` conversion
/// (correctly rounded) makes the float; scaling by a power of two is exact,
/// because every result here is a normal float of either width.
fn medium(d: u64, e10: i64, f: &Format) -> u64 {
    let p5 = u128::from(5u64.pow(e10.unsigned_abs() as u32));
    let (n, e2) = if e10 >= 0 {
        (u128::from(d) * p5, e10 as i32)
    } else {
        let s = d.leading_zeros() + 64;
        let n = u128::from(d) << s;
        let q = n / p5;
        (q | u128::from(q * p5 != n), e10 as i32 - s as i32)
    };
    // Halves of a power of two, each normal: two exact multiplications.
    let (a, b) = (e2 / 2, e2 - e2 / 2);
    if f.p == F32.p {
        let two = |e: i32| f32::from_bits(((127 + e) as u32) << 23);
        u64::from((n as f32 * two(a) * two(b)).to_bits())
    } else {
        let two = |e: i32| f64::from_bits(((1023 + e) as u64) << 52);
        (n as f64 * two(a) * two(b)).to_bits()
    }
}

/// `num × 10^e10` (plus a nonzero tail when `truncated`), rounded half to
/// even into the format: `num / den` as an integer quotient of `p + 1` bits
/// and its remainder, found by long division.
fn exact(mut num: Big, e10: i64, truncated: bool, f: &Format) -> u64 {
    let mut den = Big::from_u64(1);
    if e10 >= 0 {
        num.mul_pow10(e10 as u32);
    } else {
        den.mul_pow10(-e10 as u32);
    }
    let p = f.p as i32;
    // num / den lies in (2^(nb-mb-1), 2^(nb-mb+1)), so this e2 puts the
    // quotient in [2^p, 2^(p+2)); one step up if it came out a bit long.
    let mut e2 = num.bits() as i32 - den.bits() as i32 - p - 1;
    let mut r = Big::from_u64(0);
    let mut d = Big::from_u64(0);
    let mut scratch = Big::from_u64(0);
    loop {
        let e = e2.max(f.min_e2);
        r.copy_from(&num);
        d.copy_from(&den);
        if e >= 0 {
            d.shl(e as u32);
        } else {
            r.shl(-e as u32);
        }
        let mut q = r.div_rem(&d, f.p + 1, &mut scratch);
        if e == e2 && q >> (f.p + 1) != 0 {
            e2 += 1;
            continue;
        }
        let mut e = e;
        let half = match r.cmp_twice(&d) {
            Ordering::Equal if truncated => Ordering::Greater,
            c => c,
        };
        if half == Ordering::Greater || (half == Ordering::Equal && q & 1 == 1) {
            q += 1;
            if q >> (f.p + 1) != 0 {
                q >>= 1;
                e += 1;
            }
        }
        if e > f.max_e2 {
            return f.inf;
        }
        return (((e - f.min_e2) as u64) << f.p) + q;
    }
}

/// Dragon and short decimal inputs fit inline. Long mantissas and high
/// `Fixed` precisions can spill to a vector.
const INLINE_LIMBS: usize = 40;

#[derive(Clone)]
enum BigStorage {
    Inline {
        limbs: [u32; INLINE_LIMBS],
        len: usize,
    },
    Heap(Vec<u32>),
}

/// A natural number, little-endian in base 2^32, with no high zero limbs
/// (zero is one zero limb).
#[derive(Clone)]
struct Big(BigStorage);

impl Big {
    fn from_u64(n: u64) -> Big {
        let mut limbs = [0u32; INLINE_LIMBS];
        limbs[0] = n as u32;
        let hi = (n >> 32) as u32;
        let len = if hi != 0 {
            limbs[1] = hi;
            2
        } else {
            1
        };
        Big(BigStorage::Inline { limbs, len })
    }

    fn as_slice(&self) -> &[u32] {
        match &self.0 {
            BigStorage::Inline { limbs, len } => &limbs[..*len],
            BigStorage::Heap(v) => v,
        }
    }

    fn as_mut_slice(&mut self) -> &mut [u32] {
        match &mut self.0 {
            BigStorage::Inline { limbs, len } => &mut limbs[..*len],
            BigStorage::Heap(v) => v,
        }
    }

    fn len(&self) -> usize {
        self.as_slice().len()
    }

    fn low_limb(&self) -> u32 {
        self.as_slice()[0]
    }

    fn ensure_cap(&mut self, needed: usize) {
        if needed <= INLINE_LIMBS {
            return;
        }
        if let BigStorage::Inline { limbs, len } = &self.0 {
            let mut v = Vec::with_capacity(needed);
            v.extend_from_slice(&limbs[..*len]);
            self.0 = BigStorage::Heap(v);
        }
    }

    fn push(&mut self, limb: u32) {
        let cur = self.len();
        self.ensure_cap(cur + 1);
        match &mut self.0 {
            BigStorage::Inline { limbs, len } => {
                limbs[*len] = limb;
                *len += 1;
            }
            BigStorage::Heap(v) => v.push(limb),
        }
    }

    fn truncate(&mut self, new_len: usize) {
        match &mut self.0 {
            BigStorage::Inline { len, .. } => *len = new_len,
            BigStorage::Heap(v) => v.truncate(new_len),
        }
    }

    /// The caller overwrites every new limb before reading it.
    fn resize_for_write(&mut self, size: usize) -> &mut [u32] {
        self.ensure_cap(size);
        match &mut self.0 {
            BigStorage::Inline { limbs, len } => {
                *len = size;
                &mut limbs[..size]
            }
            BigStorage::Heap(v) => {
                v.resize(size, 0);
                v
            }
        }
    }

    fn copy_from(&mut self, other: &Big) {
        self.resize_for_write(other.len())
            .copy_from_slice(other.as_slice());
    }

    /// Dragon's upper boundary is the mantissa plus one or two lower gaps.
    fn set_sum(&mut self, a: &Big, b: &Big, double_b: bool) {
        let (a, b) = (a.as_slice(), b.as_slice());
        let mut carry = 0u64;
        for (i, out) in self
            .resize_for_write(a.len().max(b.len()))
            .iter_mut()
            .enumerate()
        {
            let x = u64::from(a.get(i).copied().unwrap_or(0));
            let y = u64::from(b.get(i).copied().unwrap_or(0));
            let sum = x + (y << u32::from(double_b)) + carry;
            *out = sum as u32;
            carry = sum >> 32;
        }
        if carry != 0 {
            self.push(carry as u32);
        }
    }

    fn add_u32(&mut self, addend: u32) {
        let mut carry = u64::from(addend);
        for x in self.as_mut_slice() {
            let t = u64::from(*x) + carry;
            *x = t as u32;
            carry = t >> 32;
            if carry == 0 {
                return;
            }
        }
        if carry != 0 {
            self.push(carry as u32);
        }
    }

    fn shr(&mut self, n: u32) {
        let (limbs, bits) = ((n / 32) as usize, n % 32);
        let cur = self.len();
        if limbs >= cur {
            self.truncate(1);
            self.as_mut_slice()[0] = 0;
            return;
        }
        if limbs != 0 {
            self.as_mut_slice().copy_within(limbs.., 0);
            self.truncate(cur - limbs);
        }
        if bits != 0 {
            let mut carry = 0;
            for x in self.as_mut_slice().iter_mut().rev() {
                let next = *x << (32 - bits);
                *x = (*x >> bits) | carry;
                carry = next;
            }
        }
        self.trim();
    }

    /// Decimal digits, most significant first.
    fn to_decimal(&self) -> String {
        let mut work = self.clone();
        let mut chunks = Vec::with_capacity(self.len() * 10 / 9 + 1);
        while work.len() > 1 || work.low_limb() != 0 {
            let mut rem = 0u64;
            for x in work.as_mut_slice().iter_mut().rev() {
                let t = (rem << 32) | u64::from(*x);
                *x = (t / 1_000_000_000) as u32;
                rem = t % 1_000_000_000;
            }
            chunks.push(rem as u32);
            work.trim();
        }
        if chunks.is_empty() {
            return String::from("0");
        }
        let mut out = String::with_capacity(chunks.len() * 9);
        let mut buf = [0u8; 20];
        for (i, &chunk) in chunks.iter().rev().enumerate() {
            let text = crate::text::ascii(u64::from(chunk), &mut buf);
            if i > 0 {
                out.push_str(&"000000000"[..9 - text.len()]);
            }
            out.push_str(text);
        }
        out
    }

    fn mul_add(&mut self, m: u32, a: u32) {
        let mut carry = u64::from(a);
        for x in self.as_mut_slice() {
            let t = u64::from(*x) * u64::from(m) + carry;
            *x = t as u32;
            carry = t >> 32;
        }
        if carry != 0 {
            self.push(carry as u32);
        }
    }

    fn mul_pow10(&mut self, mut e: u32) {
        while e > 0 {
            let step = e.min(9);
            self.mul_add(10u32.pow(step), 0);
            e -= step;
        }
    }

    fn bits(&self) -> u32 {
        let s = self.as_slice();
        let top = s[s.len() - 1];
        (s.len() as u32 - 1) * 32 + (32 - top.leading_zeros())
    }

    fn shl(&mut self, n: u32) {
        let (shift_limbs, bits) = ((n / 32) as usize, n % 32);
        if bits != 0 {
            let mut carry = 0;
            for x in self.as_mut_slice() {
                let next = *x >> (32 - bits);
                *x = (*x << bits) | carry;
                carry = next;
            }
            if carry != 0 {
                self.push(carry);
            }
        }
        if shift_limbs != 0 && self.as_slice() != [0] {
            let old_len = self.len();
            let limbs = self.resize_for_write(old_len + shift_limbs);
            limbs.copy_within(0..old_len, shift_limbs);
            limbs[..shift_limbs].fill(0);
        }
    }

    fn shr1(&mut self) {
        let mut carry = 0;
        for x in self.as_mut_slice().iter_mut().rev() {
            let next = *x << 31;
            *x = (*x >> 1) | carry;
            carry = next;
        }
        self.trim();
    }

    fn trim(&mut self) {
        let s = self.as_slice();
        let mut n = s.len();
        while n > 1 && s[n - 1] == 0 {
            n -= 1;
        }
        self.truncate(n);
    }

    fn cmp(&self, other: &Big) -> Ordering {
        let (a, b) = (self.as_slice(), other.as_slice());
        a.len()
            .cmp(&b.len())
            .then_with(|| a.iter().rev().cmp(b.iter().rev()))
    }

    /// Compare `2 * self` against `other` without cloning or mutating `self`.
    fn cmp_twice(&self, other: &Big) -> Ordering {
        let (a, b) = (self.as_slice(), other.as_slice());
        let top_carry = a[a.len() - 1] >> 31;
        let a_len = a.len() + usize::from(top_carry != 0);
        let ord = a_len.cmp(&b.len());
        if ord != Ordering::Equal {
            return ord;
        }
        if top_carry != 0 {
            let ord = top_carry.cmp(&b[b.len() - 1]);
            if ord != Ordering::Equal {
                return ord;
            }
        }
        for i in (0..a.len()).rev() {
            let shifted = (a[i] << 1) | if i > 0 { a[i - 1] >> 31 } else { 0 };
            let ord = shifted.cmp(&b[i]);
            if ord != Ordering::Equal {
                return ord;
            }
        }
        Ordering::Equal
    }

    /// `self -= other`, for `self >= other`.
    fn sub(&mut self, other: &Big) {
        let b = other.as_slice();
        let mut borrow = 0i64;
        for (i, x) in self.as_mut_slice().iter_mut().enumerate() {
            let t = i64::from(*x) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
            *x = t as u32;
            borrow = i64::from(t < 0);
        }
        self.trim();
    }

    /// The quotient `self / den`, known to be below `2^(qbits + 1)`, leaving
    /// the remainder in `self`.
    fn div_rem(&mut self, den: &Big, qbits: u32, d: &mut Big) -> u64 {
        d.copy_from(den);
        d.shl(qbits);
        let mut q = 0u64;
        for _ in 0..=qbits {
            q <<= 1;
            if self.cmp(d) != Ordering::Less {
                self.sub(d);
                q |= 1;
            }
            d.shr1();
        }
        q
    }
}
