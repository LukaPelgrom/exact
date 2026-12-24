#![cfg(feature = "intl")]
//! ECMA-402 defaults to three fraction digits at most, with ties rounded
//! away from zero. A phrase such as "tomorrow" requires an exact match
//! before rounding.

use exact_js_api::{EngineConfig, JsEngine};
use exact_js_ibex::IbexEngine;
use exact_js_ibex_compile::compile_module;
use exact_js_intl_pack::{pack_base, PackFilter};
use exact_plan::Value;

fn check(cases: impl Iterator<Item = (String, &'static str)>) {
    let blob = pack_base(&PackFilter {
        locales: Some(&["en", "de", "ru", "ar", "fr", "cs"]),
        calendars: Some(&["gregory"]),
    })
    .unwrap();
    let mut engine = IbexEngine::new(EngineConfig::default())
        .unwrap()
        .with_intl_postcard(&blob)
        .unwrap();
    let (calls, expected): (Vec<_>, Vec<_>) = cases.unzip();
    let body = calls.join(", ");
    let source = format!("export function check() {{ return [{body}].join(\"\\n\"); }}");
    let module = compile_module("rounding.js", &source).unwrap();
    let out = engine.call_stateless(&module, "check", &[], None).unwrap();
    let result = Value::from_bytes(&out.value_bytes).unwrap();
    let mut actual = result.text().split('\n');
    for (call, want) in calls.iter().zip(expected) {
        assert_eq!(actual.next(), Some(want), "{call}");
    }
    assert_eq!(actual.next(), None);
}

#[test]
fn plural_rules_round_to_three_fraction_digits() {
    let cases = [
        ("en", "cardinal", "1.0001", "one"),
        ("en", "cardinal", "-1.0001", "one"),
        ("en", "cardinal", "0.9995", "one"),
        ("en", "cardinal", "1.0005", "other"),
        ("en", "cardinal", "1.5", "other"),
        ("ru", "cardinal", "2.0001", "few"),
        ("en", "ordinal", "3.0004", "few"),
        ("ar", "cardinal", "0.0001", "zero"),
        ("ar", "cardinal", "0.00049", "zero"),
        ("fr", "cardinal", "1.9999", "other"),
        ("cs", "cardinal", "1.0001", "one"),
    ];
    check(cases.into_iter().map(|(locale, kind, value, want)| {
        let call =
            format!("new Intl.PluralRules({locale:?}, {{ type: {kind:?} }}).select({value})");
        (call, want)
    }));
}

#[test]
fn relative_time_rounds_and_reads_negative_zero_as_now() {
    const AUTO: &str = r#"{ numeric: "auto" }"#;
    let cases = [
        ("en", "{}", "1.23456", "day", "in 1.235 days"),
        ("en", "{}", "1.0001", "day", "in 1 day"),
        ("en", "{}", "1.0005", "day", "in 1.001 days"),
        ("en", "{}", "-1.0005", "day", "1.001 days ago"),
        ("de", "{}", "-2.0004", "day", "vor 2 Tagen"),
        ("en", "{}", "1000.0004", "day", "in 1,000 days"),
        (
            "en",
            r#"{ style: "short" }"#,
            "2.71828",
            "hour",
            "in 2.718 hr.",
        ),
        ("en", "{}", "-0", "day", "0 days ago"),
        ("en", AUTO, "-0", "day", "today"),
        ("en", AUTO, "-0", "year", "this year"),
        ("en", AUTO, "0", "day", "today"),
        ("en", AUTO, "0.0001", "day", "in 0 days"),
        ("en", AUTO, "-0.0001", "day", "0 days ago"),
        ("en", AUTO, "1", "day", "tomorrow"),
        ("en", AUTO, "1.0001", "day", "in 1 day"),
        ("en", AUTO, "-0.9995", "day", "1 day ago"),
        ("en", AUTO, "1.5", "day", "in 1.5 days"),
    ];
    check(
        cases
            .into_iter()
            .map(|(locale, options, value, unit, want)| {
                let call = format!(
                    "new Intl.RelativeTimeFormat({locale:?}, {options}).format({value}, {unit:?})"
                );
                (call, want)
            }),
    );
}
