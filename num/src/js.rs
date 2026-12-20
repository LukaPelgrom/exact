//! A number as JavaScript prints it: `Number.prototype.toString()`
//! (ECMA-262 Number::toString), which the runner's `toString`, template
//! interpolation and the compiler's constant folding all print.
//!
//! The digits are the shortest that read back as the value, as [`crate::Shortest`]
//! finds them. Of two equally near shortest forms ECMA-262 takes the one
//! whose last digit is even, where core's printer may take the other
//! (`1469358899709795.25` prints `…795.2` in JavaScript, `…795.3` in Rust);
//! that choice is made directly during shortest-digit selection.

use crate::text::{ascii, push_zeros, shortest_f64_even};
use alloc::string::String;

/// [`push_js`] into a new string.
pub fn js(n: f64) -> String {
    let mut out = String::with_capacity(25);
    push_js(n, &mut out);
    out
}

/// `n` as JavaScript's `String(n)` prints it, appended to `out`.
pub fn push_js(n: f64, out: &mut String) {
    if n.is_nan() {
        out.push_str("NaN");
        return;
    }
    if n == 0.0 {
        out.push('0');
        return;
    }
    if n.is_infinite() {
        out.push_str(if n > 0.0 { "Infinity" } else { "-Infinity" });
        return;
    }
    if n < 0.0 {
        out.push('-');
    }
    let (raw_digits, exp) = shortest_f64_even(n.abs().to_bits());
    let mut buf = [0u8; 20];
    let digits = ascii(raw_digits, &mut buf);
    layout(digits, exp - 1, out);
}

/// ECMA-262's layout of `digits × 10^(exponent − len + 1)`.
fn layout(digits: &str, exponent: i32, out: &mut String) {
    let k = digits.len() as i32;
    let point = exponent + 1;
    if k <= point && point <= 21 {
        out.push_str(digits);
        push_zeros(out, (point - k) as usize);
    } else if 0 < point && point <= 21 {
        out.push_str(&digits[..point as usize]);
        out.push('.');
        out.push_str(&digits[point as usize..]);
    } else if -6 < point && point <= 0 {
        out.push_str("0.");
        push_zeros(out, (-point) as usize);
        out.push_str(digits);
    } else {
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exponent < 0 { '-' } else { '+' });
        let mut ebuf = [0u8; 20];
        out.push_str(ascii(u64::from(exponent.unsigned_abs()), &mut ebuf));
    }
}

#[cfg(test)]
mod tests {
    use super::js;

    #[test]
    fn prints_as_javascript_does() {
        for (n, text) in [
            (0.0, "0"),
            (-0.0, "0"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (1e-7, "1e-7"),
            (0.000001, "0.000001"),
            (5e-324, "5e-324"),
            (-2.5, "-2.5"),
            (123456789012345680000.0, "123456789012345680000"),
            (f64::MAX, "1.7976931348623157e+308"),
        ] {
            assert_eq!(js(n), text, "{n:e}");
        }
    }

    #[test]
    fn a_tie_takes_the_even_shortest_form() {
        for (bits, text) in [
            (0x4314_e17f_1d0f_1d8d_u64, "1469358899709795.2"),
            (0x42bc_bf5b_965b_6990, "31608200911721.562"),
            (0xc2e6_a575_0d63_7d24, "-199199113812969.12"),
        ] {
            assert_eq!(js(f64::from_bits(bits)), text);
        }
    }

    #[test]
    fn javascript_numbers_roundtrip_across_ranges() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            seed ^= seed >> 12;
            seed ^= seed << 25;
            seed ^= seed >> 27;
            seed.wrapping_mul(0x2545_f491_4f6c_dd1d)
        };
        let mut samples = alloc::vec![
            f64::MIN_POSITIVE,
            f64::MAX,
            f64::MIN,
            5e-324,
            1e-308,
            1e-6,
            9.999999999999999e-7,
            1e20,
            9.999999999999999e20,
            1e21,
            (1u64 << 53) as f64,
            ((1u64 << 53) + 2) as f64,
        ];
        // Powers of two and their immediate neighbours.
        for exp in -1074i32..=1023 {
            let v = if exp < -1022 {
                f64::from_bits(1u64 << (exp + 1074))
            } else {
                f64::from_bits(((exp + 1023) as u64) << 52)
            };
            samples.push(v);
            if v.to_bits() > 1 {
                samples.push(f64::from_bits(v.to_bits() - 1));
            }
            if v.to_bits() < f64::MAX.to_bits() {
                samples.push(f64::from_bits(v.to_bits() + 1));
            }
        }
        // Sample short runs near powers of two at several decimal scales.
        for e in -20i32..=55 {
            let base = if e >= 0 {
                (1u64 << 52) as f64 * (1u64 << (e.min(50) as u32)) as f64
            } else {
                1.0 / (1u64 << ((-e) as u32)) as f64
            };
            let b = base.to_bits();
            for off in 0..8u64 {
                let candidate = f64::from_bits(b.wrapping_add(off * 17));
                if candidate.is_finite() {
                    samples.push(candidate);
                }
            }
        }
        for _ in 0..2000 {
            let v = f64::from_bits(next());
            if v.is_finite() {
                samples.push(v);
            }
        }
        crate::tests::par(&samples, |&v| {
            let s = js(v);
            let parsed = s
                .parse::<f64>()
                .unwrap_or_else(|e| panic!("failed on {v:e} -> {s}: {e}"));
            assert_eq!(crate::parse_f64(&s).unwrap().to_bits(), parsed.to_bits());
            if v == 0.0 {
                assert_eq!(s, "0");
            } else {
                assert_eq!(
                    parsed.to_bits(),
                    v.to_bits(),
                    "roundtrip mismatch for {v:e}: {s}"
                );
                assert!(!s.ends_with(".0"), "spurious trailing .0 for {v:e}: {s}");
            }
        });
    }
}
