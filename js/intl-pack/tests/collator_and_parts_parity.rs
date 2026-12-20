//! Parity tests for `CollatorCatalogue` bounded FIFO cache, `IntlCatalogue`
//! UTC civil-date fast path, non-canonical warm hits, parts formatting, and
//! `PostcardBlobProvider` sorted marker binary search.

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_js_intl_catalogue::{
    DateTimeOptions, IntlCatalogue, ListKind, ListWidth, NumberOptions, NumberStyle,
    PostcardBlobProvider, RelativeNumeric, RelativeUnit, RelativeWidth, StyleLength,
    MAX_FORMATTER_CACHE_ENTRIES,
};
use exact_js_intl_collator::{CollatorCatalogue, CollatorOptions, CollatorSensitivity};
use exact_js_intl_pack::{pack_base, pack_collator, PackFilter};
use std::cmp::Ordering;

#[test]
fn collator_canonicalization_eviction_and_options_parity() {
    let locales = ["en-US", "fr-FR", "de-DE", "ja-JP"];
    let blob = pack_collator(Some(&locales)).unwrap();
    let mut cat = CollatorCatalogue::from_postcard(&blob).unwrap();
    let default_opts = CollatorOptions::default();

    // Canonical, mixed-case, and distinct private-use tags share one build.
    assert_eq!(
        cat.compare("en-US", &default_opts, "a", "b").unwrap(),
        Ordering::Less
    );
    assert_eq!(cat.formatter_builds(), 1);
    assert_eq!(
        cat.compare("en-us-x-sidebar", &default_opts, "a", "b")
            .unwrap(),
        Ordering::Less
    );
    assert_eq!(
        cat.compare("EN-us-x-other", &default_opts, "a", "b")
            .unwrap(),
        Ordering::Less
    );
    assert_eq!(cat.formatter_builds(), 1);

    let (_, calls, bytes, _) = allocations::measure(|| {
        for tag in ["en-US", "EN-us"] {
            assert_eq!(
                cat.compare(tag, &default_opts, "a", "b").unwrap(),
                Ordering::Less
            );
        }
    });
    println!("warm collators {calls} allocations, {bytes} bytes");
    assert_eq!(calls, 0);

    // A canonical key longer than the inline buffer must retain the final subtag.
    let long = "en-Latn-US-u-ca-gregory-co-standard-kf-upper-kn-nu-latn-tz-usnyc-va-posix";
    cat.compare(long, &default_opts, "a", "b").unwrap();
    let builds = cat.formatter_builds();
    cat.compare(&long.to_ascii_uppercase(), &default_opts, "a", "b")
        .unwrap();
    assert_eq!(cat.formatter_builds(), builds);

    cat.compare(&long.replace("posix", "other"), &default_opts, "a", "b")
        .unwrap();
    assert_eq!(cat.formatter_builds(), builds + 1);

    // Numeric ordering distinguishes "item 2" < "item 10".
    let numeric_opts = CollatorOptions {
        numeric: true,
        sensitivity: CollatorSensitivity::Variant,
    };
    assert_eq!(
        cat.compare("en-US", &numeric_opts, "item 2", "item 10")
            .unwrap(),
        Ordering::Less
    );
    assert_eq!(
        cat.compare("en-US", &default_opts, "item 2", "item 10")
            .unwrap(),
        Ordering::Greater
    );

    // Base sensitivity equates case and accents.
    let base_opts = CollatorOptions {
        sensitivity: CollatorSensitivity::Base,
        numeric: false,
    };
    assert_eq!(
        cat.compare("fr-FR", &base_opts, "cafe", "CAFÉ").unwrap(),
        Ordering::Equal
    );

    // Invalid BCP-47 tags fail cleanly.
    assert!(cat
        .compare("not a locale!!!", &default_opts, "a", "b")
        .is_err());

    // Bounded FIFO cache evicts past MAX_FORMATTER_CACHE_ENTRIES without unbounded growth.
    let mut evict_cat = CollatorCatalogue::from_postcard(&blob).unwrap();
    for i in 0..(MAX_FORMATTER_CACHE_ENTRIES + 8) {
        let region = format!("{:03}", 1 + (i % 900));
        let tag = format!("en-{region}");
        let _ = evict_cat
            .compare(&tag, &default_opts, "alpha", "beta")
            .unwrap();
    }
    assert_eq!(
        evict_cat.formatter_builds(),
        (MAX_FORMATTER_CACHE_ENTRIES + 8) as u64
    );
    assert_eq!(evict_cat.cache_len(), MAX_FORMATTER_CACHE_ENTRIES);
    // Oldest entry ("en-001") was evicted and rebuilds on reuse.
    let _ = evict_cat
        .compare("en-001", &default_opts, "alpha", "beta")
        .unwrap();
    assert_eq!(
        evict_cat.formatter_builds(),
        (MAX_FORMATTER_CACHE_ENTRIES + 9) as u64
    );
}

#[test]
fn datetime_utc_fast_path_parts_and_noncanon_cache_parity() {
    let locales = ["en-US", "fr-FR", "de-DE"];
    let blob = pack_base(&PackFilter {
        locales: Some(&locales),
        calendars: Some(&["gregory"]),
    })
    .unwrap();
    let provider = PostcardBlobProvider::from_bytes(&blob).unwrap();
    assert!(provider.marker_count() > 0);
    assert!(provider.unique_payload_count() > 0);
    assert!(!provider.marker_byte_breakdown().is_empty());

    let mut cat = IntlCatalogue::from_postcard(&blob).unwrap();
    let utc_opts = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_style: Some(StyleLength::Medium),
        time_zone: Some("UTC".into()),
        ..Default::default()
    };
    let gmt_opts = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_style: Some(StyleLength::Medium),
        time_zone: Some("Etc/GMT".into()),
        ..Default::default()
    };

    let reyk_opts = DateTimeOptions {
        date_style: Some(StyleLength::Medium),
        time_style: Some(StyleLength::Medium),
        time_zone: Some("Atlantic/Reykjavik".into()),
        ..Default::default()
    };

    // Check UTC fast path across pre-1970, epoch, leap years (1900/2000/2024/2100), and DST dates.
    let samples = [
        (-2_208_988_800_000i64, "Jan 1, 1900"),
        (-2_203_891_200_000, "Mar 1, 1900"),
        (-1_000, "Dec 31, 1969"),
        (-1, "Dec 31, 1969"),
        (0, "Jan 1, 1970"),
        (951_782_400_000, "Feb 29, 2000"),
        (1_709_164_800_000, "Feb 29, 2024"),
        (4_107_542_400_000, "Mar 1, 2100"),
    ];
    for (ts, expected_date) in samples {
        let formatted_utc = cat.format_datetime("en-US", &utc_opts, ts).unwrap();
        let formatted_gmt = cat.format_datetime("en-US", &gmt_opts, ts).unwrap();
        assert_eq!(
            formatted_utc.strip_suffix(" UTC").unwrap(),
            formatted_gmt.strip_suffix(" GMT").unwrap(),
            "ts={ts}"
        );
        if ts >= 0 {
            let formatted_reyk = cat.format_datetime("en-US", &reyk_opts, ts).unwrap();
            assert_eq!(
                formatted_utc.strip_suffix(" UTC").unwrap(),
                formatted_reyk.strip_suffix(" GMT").unwrap(),
                "non-UTC chrono parity ts={ts}"
            );
        }
        assert!(
            formatted_utc.contains(expected_date),
            "expected {expected_date} in {formatted_utc} for ts={ts}"
        );
        let parts = cat.format_datetime_parts("en-US", &utc_opts, ts).unwrap();
        let joined: String = parts.iter().map(|p| p.value.as_str()).collect();
        assert_eq!(joined, formatted_utc, "parts join mismatch for ts={ts}");
    }

    // Non-canonical locale tags hit cached number formatter without extra builds.
    let num_opts = NumberOptions {
        style: NumberStyle::Decimal,
        ..Default::default()
    };
    let a = cat.format_number("en-US", &num_opts, 123_456.78).unwrap();
    let builds_after_first = cat.formatter_builds();
    let b = cat
        .format_number("en-us-x-sidebar", &num_opts, 123_456.78)
        .unwrap();
    assert_eq!(a, b);
    assert_eq!(cat.formatter_builds(), builds_after_first);
    let num_parts = cat
        .format_number_parts("en-us-x-sidebar", &num_opts, 123_456.78)
        .unwrap();
    let num_joined: String = num_parts.iter().map(|p| p.value.as_str()).collect();
    assert_eq!(num_joined, a);

    // List and relative time formatting parity.
    assert_eq!(
        cat.format_list(
            "en-US",
            ListKind::Conjunction,
            ListWidth::Long,
            &["a", "b", "c"]
        )
        .unwrap(),
        "a, b, and c"
    );
    let rel = cat
        .format_relative_time(
            "en-US",
            RelativeUnit::Minute,
            RelativeWidth::Short,
            RelativeNumeric::Auto,
            -5.0,
        )
        .unwrap();
    assert!(rel.contains("5"), "{rel}");
}
