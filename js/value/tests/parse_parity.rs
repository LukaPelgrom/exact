//! Bit-exact parity tests for `exact_js_value::json::parse` float fast path,
//! SWAR UTF-8 string scanning, and hash-tagged key interning.
use exact_js_value::json::{self, Json, Number};

#[test]
fn float_fast_path_matches_exact_num_bit_for_bit() {
    let cases = [
        "0.0",
        "-0.0",
        "0.0000000000000000000000",
        "-0.0e999999999999",
        "0.1",
        "-0.1",
        "0.2",
        "0.3",
        "0.123456789012345",
        "123456789012345.0",
        "9007199254740991.0",
        "9007199254740992.0",
        "9007199254740993.0",
        "-9007199254740992.0",
        "-9007199254740993.0",
        "9007199254740991e-22",
        "9007199254740991e22",
        "9007199254740991e-23",
        "9007199254740991e23",
        "1e-22",
        "1e-23",
        "1e22",
        "1e23",
        "1.7976931348623157e308",
        "2.2250738585072014e-308",
        "5e-324",
        "0.00000000000000000000123",
        "1.230000000000000000000000",
        "37.774901",
        "-122.419416",
        "18446744073709551615",
        "18446744073709551616",
        "-9223372036854775808",
        "-9223372036854775809",
    ];
    for text in cases {
        let parsed = json::parse(text.as_bytes()).unwrap();
        let Json::Number(num) = parsed else {
            panic!("expected number for {text}");
        };
        if let Number::Float(got) = num {
            let want = exact_num::parse_f64(text).unwrap();
            assert_eq!(got.to_bits(), want.to_bits(), "bit mismatch for {text}");
        }
    }

    // Deterministic sweep across mantissas, fractional lengths, and exponents.
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    for i in 0..5000u32 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mant = (state >> 10) % 10_000_000_000_000_000; // up to 16 digits
        let neg = if (state & 1) != 0 { "-" } else { "" };
        let frac = (state >> 2) % 100_000;
        let exp = ((i as i32) % 55) - 27;
        let text = match i % 3 {
            0 => format!("{neg}{mant}.{frac:05}"),
            1 => format!(
                "{neg}0.{:0>width$}{}",
                "",
                mant % 99999 + 1,
                width = (i % 24) as usize
            ),
            _ => format!("{neg}{}.{frac:03}e{exp}", mant % 999999999),
        };
        let Json::Number(Number::Float(got)) = json::parse(text.as_bytes()).unwrap() else {
            panic!("expected float for {text}");
        };
        let want = exact_num::parse_f64(&text).unwrap();
        assert_eq!(got.to_bits(), want.to_bits(), "bit mismatch for {text}");
    }

    // Overflow still refused with NumberOutOfRange.
    assert!(json::parse(b"1e309").is_err());
    assert!(json::parse(b"-1e309").is_err());
}

#[test]
fn a_long_fraction_cannot_cancel_a_saturated_exponent() {
    for digits in [655_359, 655_360] {
        let text = format!("-0.{}1e{digits}", "0".repeat(digits - 1));
        let Json::Number(Number::Float(got)) = json::parse(text.as_bytes()).unwrap() else {
            panic!("expected a float with {digits} fractional digits");
        };
        let expected = exact_num::parse_f64(&text).unwrap();
        assert_eq!(got.to_bits(), expected.to_bits(), "{digits} digits");
    }
}

#[test]
fn utf8_strings_and_wide_key_objects_roundtrip_exactly() {
    // Strings with UTF-8 and escapes at every byte alignment 0..16.
    for pad in 0..=16usize {
        let s = format!("{}café🚀\\\"line\n\t漢字", "x".repeat(pad));
        let encoded = serde_json::to_string(&s).unwrap();
        let parsed = json::parse(encoded.as_bytes()).unwrap();
        assert_eq!(parsed.as_str(), Some(s.as_str()));
    }

    // Wide object (>128 distinct keys) repeated to exercise hash-tagged interning & collisions.
    let mut buf = String::from("[");
    for row in 0..4usize {
        if row > 0 {
            buf.push(',');
        }
        buf.push('{');
        for k in 0..150usize {
            if k > 0 {
                buf.push(',');
            }
            buf.push_str(&format!("\"k{k}\":{k}"));
        }
        buf.push('}');
    }
    buf.push(']');
    let parsed = json::parse(buf.as_bytes()).unwrap();
    let arr = parsed.as_array().unwrap();
    assert_eq!(arr.len(), 4);
    for obj in arr {
        for k in 0..150usize {
            assert_eq!(
                obj.get(&format!("k{k}")).and_then(Json::as_u64),
                Some(k as u64)
            );
        }
    }
}

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

#[test]
fn declared_replies_skip_unselected_rows_without_allocating_for_them() {
    use exact_js_value::declared::{http_reason, project};
    use exact_plan::{builder::PlanBuilder, TypeKind, Value};

    let mut b = PlanBuilder::new(0, 0);
    let number = b.primitive(TypeKind::Number);
    let src = b.source("count", &[], number);
    for body in ["json", "graphql"] {
        b.fetch(src, "POST", "/", "", &[], &[], body, "", "/data/a~1b");
    }
    let plan = b.plan();
    let ignored = r#"{"escaped":"\uD83D\uDE80","n":0},"#.repeat(400);
    let body = format!(r#"{{"reason":"ok","data":{{"a/b":7}},"rows":[{ignored}null]}}"#);
    for row in &plan.fetches {
        let (value, count, bytes, _) =
            allocations::measure(|| project(plan, row, number, body.as_bytes()));
        assert_eq!(value.ok(), Some(Value::Number(7.0)));
        assert_eq!(count, 0, "{} allocated {bytes} bytes", plan.str(row.body));
    }
    let (reason, count, _, _) = allocations::measure(|| http_reason(body.as_bytes()));
    assert_eq!(reason, "ok");
    assert_eq!(count, 1, "only the reason needs storage");
}
