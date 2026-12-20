use exact_js_intl_catalogue::{
    CurrencyDisplay, DateTimeOptions, IntlCatalogue, ListKind, ListWidth, NumberNotation,
    NumberOptions, NumberStyle, PluralKind, RelativeNumeric, RelativeUnit, RelativeWidth,
    StyleLength, MAX_FORMATTER_CACHE_ENTRIES,
};
use exact_js_intl_pack::{pack_base, PackFilter};

#[test]
fn catalogue_fast_path_matches_canonicalization_and_preserves_errors() {
    let locales = ["en-US", "fr-FR", "de-DE", "ja-JP"];
    let blob = pack_base(&PackFilter {
        locales: Some(&locales),
        calendars: Some(&["gregory"]),
    })
    .expect("pack base");
    let mut cat = IntlCatalogue::from_postcard(&blob).expect("open catalogue");

    let usd_upper = NumberOptions {
        style: NumberStyle::Currency {
            code: "USD".into(),
            display: CurrencyDisplay::Symbol,
        },
        notation: NumberNotation::CompactLong,
        ..Default::default()
    };
    let usd_lower = NumberOptions {
        style: NumberStyle::Currency {
            code: "usd".into(),
            display: CurrencyDisplay::Symbol,
        },
        notation: NumberNotation::CompactShort,
        ..Default::default()
    };
    let a = cat.format_number("en-US", &usd_upper, 12_500.0).unwrap();
    let builds_after_first = cat.formatter_builds();
    // Lowercase currency code and non-canonical locale variants must hit the same cached entry.
    let b = cat.format_number("en-US", &usd_lower, 12_500.0).unwrap();
    let c = cat
        .format_number("en-us-x-private", &usd_lower, 12_500.0)
        .unwrap();
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert_eq!(cat.formatter_builds(), builds_after_first);

    // format_*_into must match format_* byte-for-byte.
    let mut scratch = String::new();
    cat.format_number_into("en-US", &usd_upper, 12_500.0, &mut scratch)
        .unwrap();
    assert_eq!(scratch, a);

    // UTC aliases and repeated IANA time zones must agree and invalid zones must still error.
    let dt_none = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_style: Some(StyleLength::Short),
        time_zone: None,
        ..Default::default()
    };
    let dt_utc = DateTimeOptions {
        time_zone: Some("UTC".into()),
        ..dt_none.clone()
    };
    let dt_etc = DateTimeOptions {
        time_zone: Some("Etc/UTC".into()),
        ..dt_none.clone()
    };
    let dt_ny = DateTimeOptions {
        time_zone: Some("America/New_York".into()),
        ..dt_none.clone()
    };
    let dt_bad = DateTimeOptions {
        time_zone: Some("Mars/Olympus_Mons".into()),
        ..dt_none.clone()
    };
    let ts = 1_700_000_000_000i64;
    let d_none = cat.format_datetime("en-US", &dt_none, ts).unwrap();
    let d_utc = cat.format_datetime("en-US", &dt_utc, ts).unwrap();
    let d_etc = cat.format_datetime("en-US", &dt_etc, ts).unwrap();
    assert!(!d_none.contains("UTC"));
    assert_eq!(d_utc, d_etc);
    assert!(d_utc.contains("UTC"));
    let d_ny1 = cat.format_datetime("en-US", &dt_ny, ts).unwrap();
    let d_ny2 = cat.format_datetime("en-US", &dt_ny, ts).unwrap();
    assert_eq!(d_ny1, d_ny2);
    scratch.clear();
    cat.format_datetime_into("en-US", &dt_ny, ts, &mut scratch)
        .unwrap();
    assert_eq!(scratch, d_ny1);
    assert!(cat.format_datetime("en-US", &dt_bad, ts).is_err());

    // Invalid locales must still be refused after warm cache hits.
    assert!(cat
        .format_number("not_a_valid_locale!!!", &usd_upper, 1.0)
        .is_err());
    assert!(cat
        .select_plural("not_a_valid_locale!!!", PluralKind::Cardinal, f64::NAN)
        .is_err());

    // List and relative-time *_into parity.
    let list_str = cat
        .format_list(
            "fr-FR",
            ListKind::Conjunction,
            ListWidth::Long,
            &["un", "deux", "trois"],
        )
        .unwrap();
    scratch.clear();
    cat.format_list_into(
        "fr-FR",
        ListKind::Conjunction,
        ListWidth::Long,
        &["un", "deux", "trois"],
        &mut scratch,
    )
    .unwrap();
    assert_eq!(scratch, list_str);

    let rel_str = cat
        .format_relative_time(
            "de-DE",
            RelativeUnit::Day,
            RelativeWidth::Long,
            RelativeNumeric::Auto,
            -1.0,
        )
        .unwrap();
    scratch.clear();
    cat.format_relative_time_into(
        "de-DE",
        RelativeUnit::Day,
        RelativeWidth::Long,
        RelativeNumeric::Auto,
        -1.0,
        &mut scratch,
    )
    .unwrap();
    assert_eq!(scratch, rel_str);

    // Fill the FIFO and wrap once. Only the oldest key should need rebuilding.
    let currency = |i: usize| {
        let code = format!(
            "{}{}{}",
            (b'A' + (i % 26) as u8) as char,
            (b'A' + ((i / 26) % 26) as u8) as char,
            'X'
        );
        NumberOptions {
            style: NumberStyle::Currency {
                code,
                display: CurrencyDisplay::Code,
            },
            ..Default::default()
        }
    };
    for i in 0..=MAX_FORMATTER_CACHE_ENTRIES {
        cat.format_number("en-US", &currency(i), 1.0).unwrap();
    }
    assert_eq!(cat.cache_len().0, MAX_FORMATTER_CACHE_ENTRIES);
    let builds = cat.formatter_builds();
    cat.format_number("en-US", &currency(1), 1.0).unwrap();
    assert_eq!(cat.formatter_builds(), builds);
    cat.format_number("en-US", &currency(0), 1.0).unwrap();
    assert_eq!(cat.formatter_builds(), builds + 1);
}
