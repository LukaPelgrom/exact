use exact_js_intl_catalogue::{BlobBuilder, PostcardBlobProvider};
use icu_decimal::provider::DecimalSymbolsV1;
use icu_locale_core::locale;
use icu_provider::prelude::*;

#[test]
fn blob_provider_exact_prefix_dedup_and_missing_parity() {
    let mut b = BlobBuilder::new();
    let marker = DecimalSymbolsV1::INFO;
    b.insert_entry(marker, Some(7), "en", "", b"en-default".to_vec());
    b.insert_entry(marker, Some(7), "en", "latn", b"en-latn".to_vec());
    b.insert_entry(marker, Some(7), "en", "latn-ext", b"en-latn-ext".to_vec());
    b.insert_entry(marker, Some(7), "en", "z", b"en-z".to_vec());
    b.insert_entry(marker, Some(7), "fr", "arab", b"fr-arab".to_vec());
    b.insert_entry(marker, Some(7), "und", "", b"und-root".to_vec());
    // Deduplicated payload sharing bytes with "en"/"latn"
    b.insert_entry(marker, Some(7), "de", "latn", b"en-latn".to_vec());
    let bytes = b.finish().expect("encode blob");

    let provider = PostcardBlobProvider::from_bytes(&bytes).expect("decode blob");
    assert_eq!(provider.marker_count(), 1);
    assert_eq!(provider.unique_payload_count(), 6);

    let load = |loc: DataLocale, attr: &str, prefix: bool| {
        let mut req = DataRequest {
            id: DataIdentifierBorrowed::for_marker_attributes_and_locale(
                DataMarkerAttributes::from_str_or_panic(attr),
                &loc,
            ),
            ..Default::default()
        };
        req.metadata.attributes_prefix_match = prefix;
        provider.load_data(marker, req)
    };

    // Exact hits (including deduplicated payload)
    assert_eq!(
        load(locale!("en").into(), "", false).unwrap().payload.get(),
        b"en-default"
    );
    let en = load(locale!("en").into(), "latn", false).unwrap().payload;
    let de = load(locale!("de").into(), "latn", false).unwrap().payload;
    assert_eq!(en.get(), b"en-latn");
    assert!(
        std::ptr::eq(*en.get(), *de.get()),
        "duplicate payload was copied"
    );
    // Prefix match hits first lexicographic entry starting with prefix
    assert_eq!(
        load(locale!("en").into(), "lat", true)
            .unwrap()
            .payload
            .get(),
        b"en-latn"
    );
    assert_eq!(
        load(locale!("en").into(), "latn-", true)
            .unwrap()
            .payload
            .get(),
        b"en-latn-ext"
    );
    // Prefix miss must not match unrelated lexicographically greater attribute ("z")
    assert!(load(locale!("en").into(), "m", true).is_err());
    // Exact miss without prefix match fails when "und" also lacks that attribute
    assert!(load(locale!("en").into(), "lat", false).is_err());
    // Missing locale falls back to "und" root when attribute matches
    assert_eq!(
        load(locale!("ja").into(), "", false).unwrap().payload.get(),
        b"und-root"
    );
    // Marker byte breakdown counts deduplicated bytes once
    let breakdown = provider.marker_byte_breakdown();
    assert_eq!(breakdown.len(), 1);
    assert_eq!(breakdown[0].1, 7);
    assert_eq!(
        breakdown[0].2,
        b"en-default".len()
            + b"en-latn".len()
            + b"en-latn-ext".len()
            + b"en-z".len()
            + b"fr-arab".len()
            + b"und-root".len()
    );
}

#[test]
fn repeated_marker_hashes_use_the_last_wire_entry() {
    // Interleave enough markers to exercise more than a single short sort run.
    let markers: Vec<_> = (0..256u32)
        .map(|i| {
            (
                [(i * 13 % 32) as u8; 4],
                None::<u64>,
                false,
                vec![("und", "", i)],
            )
        })
        .collect();
    let payloads: Vec<_> = (1..=256).map(|n| vec![0u8; n]).collect();
    let mut bytes = b"EXICU02\0".to_vec();
    bytes.extend(postcard::to_allocvec(&(payloads, markers)).unwrap());
    let provider = PostcardBlobProvider::from_bytes(&bytes).unwrap();
    let sizes: Vec<_> = provider
        .marker_byte_breakdown()
        .into_iter()
        .map(|(_, _, n)| n)
        .collect();
    assert_eq!(sizes, (225..=256).rev().collect::<Vec<_>>());
}
