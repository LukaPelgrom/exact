//! Explicit shared numeric formatting table for Rust and Web JS (`LLP 1210.000` D3.2).
//!
//! Avoids locale- and runtime-divergent `Intl.NumberFormat` so native (`#![no_std]` + `libm`)
//! and browser outputs agree byte-for-byte on formatted numbers, currency, percentages,
//! and compact values.

use alloc::string::String;

/// Closed numeric format specifier shared verbatim with `web/src/sdui/cell-graph.mjs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NumFmt {
    Plain = 0,
    Fixed0 = 1,
    Fixed1 = 2,
    Fixed2 = 3,
    Usd = 4,
    UsdWhole = 5,
    Percent0 = 6,
    Percent1 = 7,
    Percent2 = 8,
    Compact = 9,
}

impl NumFmt {
    pub fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Plain),
            1 => Some(Self::Fixed0),
            2 => Some(Self::Fixed1),
            3 => Some(Self::Fixed2),
            4 => Some(Self::Usd),
            5 => Some(Self::UsdWhole),
            6 => Some(Self::Percent0),
            7 => Some(Self::Percent1),
            8 => Some(Self::Percent2),
            9 => Some(Self::Compact),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        crate::vocab::CANONICAL_NUM_FMTS
            .iter()
            .find_map(|&(fmt, n)| (n == name).then_some(fmt))
            .or_else(|| {
                crate::vocab::NUM_FMT_ALIASES
                    .iter()
                    .find_map(|&(alias, fmt)| (alias == name).then_some(fmt))
            })
    }
}

/// Canonicalize `-0.0` to `+0.0` and non-finite values for deterministic formatting and equality.
#[inline]
pub fn canonical_f64(v: f64) -> f64 {
    if v == 0.0 {
        0.0
    } else if v.is_nan() {
        f64::NAN
    } else {
        v
    }
}

/// Bit-exact canonical equality (`-0.0 == +0.0`, `NaN == NaN` for early-cutoff memoization).
#[inline]
pub fn canonical_eq(a: f64, b: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        true
    } else {
        canonical_f64(a).to_bits() == canonical_f64(b).to_bits()
    }
}

const DEC_PAIR: &[u8; 200] = b"\
00010203040506070809\
10111213141516171819\
20212223242526272829\
30313233343536373839\
40414243444546474849\
50515253545556575859\
60616263646566676869\
70717273747576777879\
80818283848586878889\
90919293949596979899";

/// Round half away from zero at `decimals` fractional digits (deterministic across Rust and JS).
#[inline]
fn round_scaled(abs_val: f64, decimals: u32) -> (u128, u32) {
    let (scale, div) = match decimals {
        0 => (1.0, 1u64),
        1 => (10.0, 10u64),
        2 => (100.0, 100u64),
        _ => (1000.0, 1000u64),
    };
    let scaled = libm::floor(abs_val * scale + 0.5 + 1e-12);
    if scaled < 18_446_744_073_709_551_616.0 {
        let n = scaled as u64;
        (u128::from(n / div), (n % div) as u32)
    } else {
        let capped = if scaled >= 1e30 { 1e30 } else { scaled } as u128;
        let div128 = u128::from(div);
        (capped / div128, (capped % div128) as u32)
    }
}

// The 1e30 cap permits at most 31 whole digits and ten grouping commas.
// The sign, currency marker, decimal point and fractional digits also fit.
struct StackBuf<'a> {
    buf: &'a mut [u8; 64],
    len: usize,
}

impl StackBuf<'_> {
    #[inline]
    fn push_byte(&mut self, b: u8) {
        self.buf[self.len] = b;
        self.len += 1;
    }

    #[inline]
    fn push_bytes(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }

    #[inline]
    fn push_u64(&mut self, mut n: u64, grouped: bool) {
        if n < 10 {
            self.push_byte(b'0' + n as u8);
            return;
        }
        let mut tmp = [0u8; 32];
        let mut pos = tmp.len();
        if !grouped {
            while n >= 100 {
                let rem = ((n % 100) as usize) * 2;
                n /= 100;
                pos -= 2;
                tmp[pos] = DEC_PAIR[rem];
                tmp[pos + 1] = DEC_PAIR[rem + 1];
            }
            if n >= 10 {
                let rem = (n as usize) * 2;
                pos -= 2;
                tmp[pos] = DEC_PAIR[rem];
                tmp[pos + 1] = DEC_PAIR[rem + 1];
            } else {
                pos -= 1;
                tmp[pos] = b'0' + n as u8;
            }
        } else {
            let mut count = 0usize;
            while n > 0 {
                if count > 0 && count % 3 == 0 {
                    pos -= 1;
                    tmp[pos] = b',';
                }
                pos -= 1;
                tmp[pos] = b'0' + (n % 10) as u8;
                n /= 10;
                count += 1;
            }
        }
        self.push_bytes(&tmp[pos..]);
    }

    #[inline]
    fn push_u128(&mut self, mut n: u128, grouped: bool) {
        if n <= u128::from(u64::MAX) {
            self.push_u64(n as u64, grouped);
            return;
        }
        let mut tmp = [0u8; 56];
        let mut pos = tmp.len();
        let mut count = 0usize;
        while n > 0 {
            if grouped && count > 0 && count % 3 == 0 {
                pos -= 1;
                tmp[pos] = b',';
            }
            pos -= 1;
            tmp[pos] = b'0' + (n % 10) as u8;
            n /= 10;
            count += 1;
        }
        self.push_bytes(&tmp[pos..]);
    }

    #[inline]
    fn push_fixed(&mut self, value: f64, decimals: u32, grouped: bool) {
        let v = canonical_f64(value);
        if !v.is_finite() {
            self.push_bytes("—".as_bytes());
            return;
        }
        let neg = v.is_sign_negative();
        let (whole, frac) = round_scaled(libm::fabs(v), decimals);
        if neg && (whole > 0 || frac > 0) {
            self.push_byte(b'-');
        }
        self.push_u128(whole, grouped);
        match decimals {
            0 => {}
            1 => {
                self.push_byte(b'.');
                self.push_byte(b'0' + frac as u8);
            }
            2 => {
                self.push_bytes(&[b'.', b'0' + (frac / 10) as u8, b'0' + (frac % 10) as u8]);
            }
            _ => {
                self.push_bytes(&[
                    b'.',
                    b'0' + (frac / 100) as u8,
                    b'0' + ((frac / 10) % 10) as u8,
                    b'0' + (frac % 10) as u8,
                ]);
            }
        }
    }
}

fn format_into_stack(buf: &mut StackBuf<'_>, value: f64, fmt: NumFmt) {
    let v = canonical_f64(value);
    if !v.is_finite() {
        buf.push_bytes("—".as_bytes());
        return;
    }
    match fmt {
        NumFmt::Plain => {
            let abs = libm::fabs(v);
            if abs < 1e15 && libm::fabs(v - libm::trunc(v)) < 1e-12 {
                buf.push_fixed(v, 0, false);
            } else {
                let neg = v.is_sign_negative();
                let (whole, frac) = round_scaled(abs, 2);
                if neg && (whole > 0 || frac > 0) {
                    buf.push_byte(b'-');
                }
                buf.push_u128(whole, false);
                if frac != 0 {
                    buf.push_byte(b'.');
                    buf.push_byte(b'0' + (frac / 10) as u8);
                    let last = (frac % 10) as u8;
                    if last != 0 {
                        buf.push_byte(b'0' + last);
                    }
                }
            }
        }
        NumFmt::Fixed0 => buf.push_fixed(v, 0, false),
        NumFmt::Fixed1 => buf.push_fixed(v, 1, false),
        NumFmt::Fixed2 => buf.push_fixed(v, 2, false),
        NumFmt::Usd => {
            let neg = v < 0.0;
            let (whole, frac) = round_scaled(libm::fabs(v), 2);
            if neg && (whole > 0 || frac > 0) {
                buf.push_byte(b'-');
            }
            buf.push_byte(b'$');
            buf.push_u128(whole, true);
            buf.push_bytes(&[b'.', b'0' + (frac / 10) as u8, b'0' + (frac % 10) as u8]);
        }
        NumFmt::UsdWhole => {
            let neg = v < 0.0;
            let (whole, _) = round_scaled(libm::fabs(v), 0);
            if neg && whole > 0 {
                buf.push_byte(b'-');
            }
            buf.push_byte(b'$');
            buf.push_u128(whole, true);
        }
        NumFmt::Percent0 => {
            buf.push_fixed(v * 100.0, 0, false);
            buf.push_byte(b'%');
        }
        NumFmt::Percent1 => {
            buf.push_fixed(v * 100.0, 1, false);
            buf.push_byte(b'%');
        }
        NumFmt::Percent2 => {
            buf.push_fixed(v * 100.0, 2, false);
            buf.push_byte(b'%');
        }
        NumFmt::Compact => {
            let abs = libm::fabs(v);
            if abs >= 1_000_000_000.0 {
                if v < 0.0 {
                    buf.push_byte(b'-');
                }
                buf.push_fixed(abs / 1_000_000_000.0, 1, false);
                buf.push_byte(b'B');
            } else if abs >= 1_000_000.0 {
                if v < 0.0 {
                    buf.push_byte(b'-');
                }
                buf.push_fixed(abs / 1_000_000.0, 1, false);
                buf.push_byte(b'M');
            } else if abs >= 1_000.0 {
                if v < 0.0 {
                    buf.push_byte(b'-');
                }
                buf.push_fixed(abs / 1_000.0, 1, false);
                buf.push_byte(b'K');
            } else {
                buf.push_fixed(v, 0, false);
            }
        }
    }
}

/// Formats `value` directly into a caller-supplied 64-byte stack buffer.
pub(crate) fn format_number_buf(value: f64, fmt: NumFmt, out: &mut [u8; 64]) -> &str {
    let mut stack = StackBuf { buf: out, len: 0 };
    format_into_stack(&mut stack, value, fmt);
    core::str::from_utf8(&stack.buf[..stack.len]).expect("number formatting emits valid UTF-8")
}

/// Appends the formatted representation of `value` directly into `out` without an intermediate
/// `String` allocation.
pub fn format_number_into(value: f64, fmt: NumFmt, out: &mut String) {
    let mut buf = [0u8; 64];
    out.push_str(format_number_buf(value, fmt, &mut buf));
}

/// Formats `value` using the explicit cross-host formatting table.
/// Non-finite inputs (`NaN`, `±Inf`) deterministically yield `"—"`.
pub fn format_number(value: f64, fmt: NumFmt) -> String {
    String::from(format_number_buf(value, fmt, &mut [0; 64]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_number_into_matches_format_number_across_u64_and_u128_ranges() {
        let fmts = [
            NumFmt::Plain,
            NumFmt::Usd,
            NumFmt::UsdWhole,
            NumFmt::Percent0,
            NumFmt::Percent1,
            NumFmt::Percent2,
            NumFmt::Compact,
            NumFmt::Fixed0,
            NumFmt::Fixed1,
            NumFmt::Fixed2,
        ];
        let values = [
            0.0,
            -0.0,
            -0.004,
            -0.006,
            42.5,
            1_234_567.89,
            1e19,
            -1e19,
            1e307,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut out = String::new();
        for &v in &values {
            for fmt in fmts {
                out.clear();
                out.push_str("pfx:");
                format_number_into(v, fmt, &mut out);
                assert_eq!(&out[4..], format_number(v, fmt));
            }
        }
    }
}
