use super::*;

#[test]
fn seeded_resource_inventory_refuses_replaced_files_and_unrelated_providers() {
    use verify::Entry;
    let record = |table: &'static [u8], value: Option<&'static [u8]>| {
        let mut receipt = Receipt::default();
        for (name, data) in [
            ("resources.arsc", Some(table)),
            ("res/layout/card.xml", value),
        ] {
            if let Some(data) = data {
                receipt
                    .record(&Entry {
                        name,
                        data,
                        uncompressed_len: data.len(),
                        method: 0,
                    })
                    .unwrap();
            }
        }
        receipt
    };
    let modules = b"local/card";
    let mut reference = record(b"table", Some(b"view"));
    reference.modules = digest(modules);
    let receipt = serde_json::to_vec(&reference).unwrap();
    let verify = |r: Receipt| r.verify(Some(&receipt), Some(modules));
    verify(record(b"table", Some(b"view"))).unwrap();
    assert!(verify(record(b"other", Some(b"view"))).is_err());
    assert!(verify(record(b"table", Some(b"edit"))).is_err());
    assert!(verify(record(b"table", None)).is_err());
    assert!(record(b"table", Some(b"view"))
        .verify(Some(&receipt), Some(b"other"))
        .is_err());
    assert!(record(b"table", Some(b"view")).verify(None, None).is_err());
}

#[test]
fn preview_reads_only_the_declared_entries() {
    let mut apk = crate::hybrid_fixture::build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"table", 0),
            ("res/layout/card.xml", b"view", 0),
        ],
        false,
    );
    let counts = apk.len() - 14;
    apk[counts..counts + 4].copy_from_slice(&[2, 0, 2, 0]);
    let receipt = Receipt::preview(&apk, b"modules").unwrap();
    assert_eq!(receipt.files.len(), 1);
    assert!(receipt.files.contains_key("resources.arsc"));
}

#[test]
fn app_launcher_mipmap_icon_passes_without_library_inventory() {
    use verify::Entry;
    let mut receipt = Receipt::default();
    for (name, data) in [
        ("resources.arsc", &b"table"[..]),
        ("res/mipmap-xxxhdpi/ic_launcher.png", &b"png"[..]),
        ("res/mipmap-xxxhdpi/ic_launcher_foreground.png", &b"fg"[..]),
        ("res/mipmap-anydpi-v26/ic_launcher.xml", &b"xml"[..]),
        ("res/mipmap-anydpi-v26/ic_launcher_round.xml", &b"rxml"[..]),
    ] {
        receipt
            .record(&Entry {
                name,
                data,
                uncompressed_len: data.len(),
                method: 0,
            })
            .unwrap();
    }
    receipt.verify(None, None).unwrap();
}
