//! Bit-exact parity tests for `exact_core_eval::lists` sorting, joining, and scanning.
use exact_core_eval::lists::{self, JoinError};
use exact_plan::Value;

#[test]
fn sort_by_matches_reference_stable_order_across_edge_cases() {
    // Sorted, reverse, shuffled, and tie-heavy numeric inputs with NaN, -0.0, +0.0, +/-inf.
    let edge_keys = [
        f64::INFINITY,
        3.0,
        f64::NAN,
        -0.0,
        0.0,
        -1.5,
        f64::NEG_INFINITY,
        3.0,
        f64::NAN,
        -0.0,
    ];
    let xs: Vec<Value> = (0..edge_keys.len())
        .map(|i| Value::Number(i as f64))
        .collect();
    let ks: Vec<Value> = edge_keys.iter().map(|&k| Value::Number(k)).collect();
    for desc in [false, true] {
        let got: Vec<usize> = lists::sort_by(&xs, &ks, desc)
            .unwrap()
            .iter()
            .map(|v| v.as_number().unwrap() as usize)
            .collect();
        let mut want: Vec<usize> = (0..edge_keys.len()).collect();
        let norm = |x: f64| if x.is_nan() || x == 0.0 { 0.0 } else { x };
        want.sort_by(|&a, &b| {
            let (ka, kb) = (norm(edge_keys[a]), norm(edge_keys[b]));
            if desc {
                kb.total_cmp(&ka)
            } else {
                ka.total_cmp(&kb)
            }
        });
        assert_eq!(got, want, "edge numeric sort desc={desc}");
    }

    // Already-sorted ascending and descending fast paths (including NaN/-0/+0 ties).
    let asc_keys = [
        Value::Number(-5.0),
        Value::Number(f64::NAN),
        Value::Number(-0.0),
        Value::Number(0.0),
        Value::Number(2.0),
        Value::Number(2.0),
        Value::Number(9.0),
    ];
    let asc_xs: Vec<Value> = (0..asc_keys.len())
        .map(|i| Value::Number(i as f64))
        .collect();
    assert_eq!(lists::sort_by(&asc_xs, &asc_keys, false).unwrap(), asc_xs);
    let desc_keys: Vec<Value> = asc_keys.iter().rev().cloned().collect();
    assert_eq!(lists::sort_by(&asc_xs, &desc_keys, true).unwrap(), asc_xs);

    // String keys: already-sorted fast path and UTF-16 code-unit order (U+1F600 < U+FF5E).
    let str_keys = [
        Value::str(""),
        Value::str("a"),
        Value::str("a"),
        Value::str("ab"),
        Value::str("😀"),
        Value::str("～"),
    ];
    let str_xs: Vec<Value> = (0..str_keys.len())
        .map(|i| Value::Number(i as f64))
        .collect();
    assert_eq!(lists::sort_by(&str_xs, &str_keys, false).unwrap(), str_xs);
    assert_eq!(
        lists::sort_by(&str_xs, &str_keys, true).unwrap(),
        [5, 4, 3, 1, 2, 0].map(|i| str_xs[i].clone())
    );
    let rev_str_keys: Vec<Value> = str_keys.iter().rev().cloned().collect();
    assert_eq!(
        lists::sort_by(&str_xs, &rev_str_keys, true).unwrap(),
        str_xs
    );

    // Mixed key types still rejected even on the sorted fast path.
    assert_eq!(
        lists::sort_by(&asc_xs[..2], &[Value::Number(1.0), Value::str("a")], false),
        None
    );
    assert_eq!(
        lists::sort_by(&asc_xs[..2], &[Value::str("a"), Value::Number(1.0)], false),
        None
    );
}

#[test]
fn join_does_not_reserve_the_first_string_for_every_item() {
    let mut items = vec![Value::str(""); 4096];
    let first = "x".repeat(16 * 1024);
    items[0] = Value::str(&first);
    let mut out = String::from("prefix");
    lists::join_into(&items, ",", exact_plan::strings::MAX_STRING, &mut out).unwrap();
    assert_eq!(out, format!("prefix{first}{}", ",".repeat(items.len() - 1)));
    assert!(
        out.capacity() <= 2 * out.len(),
        "reserved {} bytes",
        out.capacity()
    );
}

#[test]
fn join_into_and_position_preserve_exact_semantics_and_limits() {
    let items = vec![
        Value::str("alpha"),
        Value::Number(-0.0),
        Value::Number(42.5),
        Value::Bool(true),
        Value::Bool(false),
        Value::str("long-heap-string-item"),
    ];
    let mut out = String::new();
    lists::join_into(&items, " | ", 1024, &mut out).unwrap();
    assert_eq!(
        out,
        "alpha | 0 | 42.5 | true | false | long-heap-string-item"
    );

    // Tight limit refuses without over-allocating.
    let mut small = String::new();
    let many = vec![Value::str("abcdefghij"); 10_000];
    assert_eq!(
        lists::join_into(&many, ",", 15, &mut small),
        Err(JoinError::TooLong)
    );
    assert!(small.capacity() < 64);

    // Type mismatch refused.
    let mut bad = String::new();
    assert_eq!(
        lists::join_into(&[Value::Unit], ",", 64, &mut bad),
        Err(JoinError::Type)
    );

    // position vs index_of on NaN, -0.0, bool, inline & heap strings.
    let haystack = vec![
        Value::Number(f64::NAN),
        Value::Number(-0.0),
        Value::Bool(false),
        Value::str("short"),
        Value::str("heap-string-exceeds-14-bytes"),
    ];
    assert_eq!(
        lists::position(&haystack, &Value::Number(f64::NAN)),
        Some(0)
    );
    assert_eq!(lists::index_of(&haystack, &Value::Number(f64::NAN)), None);
    assert_eq!(lists::position(&haystack, &Value::Number(0.0)), Some(1));
    assert_eq!(lists::index_of(&haystack, &Value::Number(0.0)), Some(1));
    assert_eq!(lists::position(&haystack, &Value::Bool(false)), Some(2));
    assert_eq!(lists::index_of(&haystack, &Value::Bool(false)), Some(2));
    assert_eq!(lists::position(&haystack, &Value::str("short")), Some(3));
    assert_eq!(
        lists::index_of(&haystack, &Value::str("heap-string-exceeds-14-bytes")),
        Some(4)
    );
    assert_eq!(lists::position(&haystack, &Value::Unit), None);
    assert_eq!(lists::index_of(&haystack, &Value::Unit), None);
}
