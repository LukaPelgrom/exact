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

    // A style selects the pattern. All zones share it, including the default.
    let ts = 1_700_000_000_000i64;
    for (style, name_count) in [
        (StyleLength::Short, 0),
        (StyleLength::Medium, 0),
        (StyleLength::Long, 1),
        (StyleLength::Full, 1),
    ] {
        let options = DateTimeOptions {
            date_style: Some(StyleLength::Medium),
            time_style: Some(style),
            ..Default::default()
        };
        let in_zone = |name: &str| DateTimeOptions {
            time_zone: Some(name.into()),
            ..options
        };
        let utc = cat.format_datetime("en-US", &options, ts).unwrap();
        let builds = cat.formatter_builds();
        for name in ["UTC", "Etc/UTC"] {
            assert_eq!(
                cat.format_datetime("en-US", &in_zone(name), ts).unwrap(),
                utc
            );
        }
        let ny = in_zone("America/New_York");
        let local = cat.format_datetime("en-US", &ny, ts).unwrap();
        assert_ne!(local, utc);
        assert_eq!(cat.format_datetime("en-US", &ny, ts).unwrap(), local);
        scratch.clear();
        cat.format_datetime_into("en-US", &ny, ts, &mut scratch)
            .unwrap();
        assert_eq!(scratch, local);
        for (opts, expected) in [(&options, utc), (&ny, local)] {
            let parts = cat.format_datetime_parts("en-US", opts, ts).unwrap();
            let names = parts.iter().filter(|p| p.part_type == "timeZoneName");
            assert_eq!(names.count(), name_count, "{style:?}: {parts:?}");
            assert!(parts.iter().all(|p| !p.value.is_empty()));
            assert_eq!(
                parts.into_iter().map(|p| p.value).collect::<String>(),
                expected
            );
        }
        assert_eq!(cat.formatter_builds(), builds, "{style:?}");
        assert!(cat
            .format_datetime("en-US", &in_zone("Mars/Olympus_Mons"), ts)
            .is_err());
    }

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
