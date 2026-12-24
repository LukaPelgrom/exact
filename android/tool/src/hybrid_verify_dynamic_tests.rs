//! W1 seeded verification tests for dynamic-colour P9 DEX/symbol isolation and fail-closed
//! DEX table validation (`LLP 1095`, `LLP 1115.001`, `P9`, `P13`).

use super::{build_zip, minimal_dex, minimal_plan_bytes, resolve_expectations, MockTools};
use crate::hybrid_verify::{verify_hybrid_with, HybridExpectation, HybridVerifyOptions};
use crate::tests::elf;
use crate::PAGE;

#[test]
fn seeded_hybrid_verify_enforces_dynamic_colour_p9_isolation_and_strict_exports() {
    let so = host_library(29);
    let mut plain_dex = minimal_dex("Lexact/android/ExactActivity;");
    set_marker(&mut plain_dex, "D8", 29);
    let mut dyn_dex = minimal_dex("Lexact/android/DynamicPaletteNative;");
    set_marker(&mut dyn_dex, "D8", 29);
    let exp = HybridExpectation {
        package: "com.exact.dyn".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };
    let role_bytes = super::compile_android_plan_bytes(
        "component App:\n  view:\n    column border-top-width=1 border-top-style=\"solid\":\n      text \"Rule\"\n",
    );
    let role_plan = exact_plan::Plan::decode(&role_bytes).unwrap();
    let make_apk = |dexes: &[(&str, &[u8])]| {
        let mut entries: Vec<(&str, &[u8], u16)> = vec![
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("assets/app.plan", &role_bytes, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ];
        for (name, bytes) in dexes {
            entries.push((*name, *bytes, 0));
        }
        build_zip(&entries, true)
    };
    let opts_plain = HybridVerifyOptions::default();
    let opts_dyn = HybridVerifyOptions::for_host_pack(Some(&role_plan));
    let tools_plain = MockTools::plain("com.exact.dyn", false);
    let mut tools_dyn = MockTools::plain("com.exact.dyn", false);
    tools_dyn.android_symbols =
        "0000000000001000 T Java_exact_android_DynamicPaletteNative_setDynamicPalette\n".into();

    // Positive: dynamic-colour APK passes even without --unstripped-android (checks packaged .dynsym).
    verify_hybrid_with(
        &make_apk(&[("classes.dex", &dyn_dex)]),
        &opts_dyn,
        &exp,
        &tools_dyn,
    )
    .expect("dynamic-colour APK with class and exported dynamic symbol must pass");

    let plain = exact_plan::Plan::decode(super::minimal_plan_bytes()).unwrap();
    let stale = HybridVerifyOptions::for_host_pack(Some(&plain));
    assert!(!stale.expect_dynamic_colours);
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &plain_dex)]),
        &stale,
        &exp,
        &tools_plain,
    )
    .unwrap_err();
    assert!(err.contains("Stale Android host pack"), "{err}");

    // Seed 1: non-dynamic APK leaking DynamicPaletteNative in DEX refused (P9).
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &dyn_dex)]),
        &opts_plain,
        &exp,
        &tools_plain,
    )
    .unwrap_err();
    assert!(err.contains("DynamicPaletteNative"), "{err}");

    // Seed 2: non-dynamic APK leaking packaged .dynsym entry refused even without --unstripped-android (P9).
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &plain_dex)]),
        &opts_plain,
        &exp,
        &tools_dyn,
    )
    .unwrap_err();
    assert!(err.contains("setDynamicPalette"), "{err}");

    // Seed 3: dynamic APK missing DynamicPaletteNative in DEX refused (P13).
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &plain_dex)]),
        &opts_dyn,
        &exp,
        &tools_dyn,
    )
    .unwrap_err();
    assert!(
        err.contains("missing exact.android.DynamicPaletteNative"),
        "{err}"
    );

    // Seed 4: dynamic APK missing packaged exported symbol refused even without --unstripped-android (P13).
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &dyn_dex)]),
        &opts_dyn,
        &exp,
        &tools_plain,
    )
    .unwrap_err();
    assert!(err.contains("missing exported"), "{err}");

    // Seed 5: local (non-exported) `t` symbol refused when dynamic colours are expected (P13).
    let mut tools_local = MockTools::plain("com.exact.dyn", false);
    tools_local.android_symbols =
        "0000000000001000 t Java_exact_android_DynamicPaletteNative_setDynamicPalette\n".into();
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &dyn_dex)]),
        &opts_dyn,
        &exp,
        &tools_local,
    )
    .unwrap_err();
    assert!(err.contains("missing exported"), "{err}");

    // Seed 6: suffixed symbol containing expected name refused as exact-match miss (P13).
    let mut tools_suffixed = MockTools::plain("com.exact.dyn", false);
    tools_suffixed.android_symbols =
        "0000000000001000 T Java_exact_android_DynamicPaletteNative_setDynamicPalette_extra\n"
            .into();
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &dyn_dex)]),
        &opts_dyn,
        &exp,
        &tools_suffixed,
    )
    .unwrap_err();
    assert!(err.contains("missing exported"), "{err}");

    // Seed 7: unstripped library has symbol while packaged .so stripped/hid it -> refused (P13).
    let mut tools_mismatch = MockTools::plain("com.exact.dyn", false);
    tools_mismatch.android_symbols = tools_dyn.android_symbols.clone();
    tools_mismatch.android_dynamic_symbols =
        Some("0000000000001000 T Java_exact_android_Native_sessionCreate\n".into());
    let mut opts_dyn_unstripped = opts_dyn.clone();
    opts_dyn_unstripped.unstripped_android = Some(std::path::PathBuf::from("unstripped.so"));
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &dyn_dex)]),
        &opts_dyn_unstripped,
        &exp,
        &tools_mismatch,
    )
    .unwrap_err();
    assert!(err.contains("missing exported"), "{err}");

    // Seed 8: empty packaged .dynsym rejected even on non-dynamic APKs (P13).
    let mut tools_empty = MockTools::plain("com.exact.dyn", false);
    tools_empty.android_dynamic_symbols = Some(String::new());
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &plain_dex)]),
        &opts_plain,
        &exp,
        &tools_empty,
    )
    .unwrap_err();
    assert!(err.contains("zero parseable symbols"), "{err}");

    // Seed 9: non-dynamic APK leaking ExactDynamicPalette helper class (e.g. D8 packaging) refused (P9).
    let helper_dex = minimal_dex("Lexact/android/ExactDynamicPalette;");
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &helper_dex)]),
        &opts_plain,
        &exp,
        &tools_plain,
    )
    .unwrap_err();
    assert!(err.contains("ExactDynamicPalette"), "{err}");
}

#[test]
fn seeded_hybrid_verify_refuses_malformed_dex_tables_and_secondary_dex() {
    let so = elf(PAGE);
    let plain_dex = minimal_dex("Lexact/android/ExactActivity;");
    let exp = HybridExpectation {
        package: "com.exact.dyn".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };
    let opts = HybridVerifyOptions::default();
    let tools = MockTools::plain("com.exact.dyn", false);
    let make_apk = |dexes: &[(&str, &[u8])]| {
        let mut entries: Vec<(&str, &[u8], u16)> = vec![
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("assets/app.plan", super::minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ];
        for (name, bytes) in dexes {
            entries.push((*name, *bytes, 0));
        }
        build_zip(&entries, true)
    };

    // Seed 1: bad magic / short header.
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", b"not-a-dex")]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("malformed DEX"), "{err}");

    // Seed 2: 112-byte valid magic header whose class_defs table extends past EOF.
    let mut bad_extent = plain_dex.clone();
    bad_extent[0x60..0x64].copy_from_slice(&999u32.to_le_bytes());
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &bad_extent)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("class_defs table"), "{err}");

    // Seed 3: out-of-range descriptor_idx in type_ids table.
    let mut bad_desc = plain_dex.clone();
    bad_desc[0x74..0x78].copy_from_slice(&42u32.to_le_bytes());
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &bad_desc)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("descriptor_idx"), "{err}");

    // Seed 4: valid primary classes.dex paired with corrupt secondary classes2.dex.
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &plain_dex), ("classes2.dex", &bad_desc)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("malformed DEX"), "{err}");

    // Seed 5: zero declared file_size rejected.
    let mut zero_size = plain_dex.clone();
    zero_size[0x20..0x24].copy_from_slice(&0u32.to_le_bytes());
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &zero_size)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("file_size"), "{err}");

    // Seed 6: declared file_size != actual entry length (undeclared trailing bytes) rejected.
    let mut short_extent = plain_dex.clone();
    short_extent[0x20..0x24].copy_from_slice(&0x90u32.to_le_bytes());
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &short_extent)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("file_size"), "{err}");

    // Seed 7: invalid header_size != 0x70 rejected.
    let mut bad_hdr = plain_dex.clone();
    bad_hdr[0x24..0x28].copy_from_slice(&0x60u32.to_le_bytes());
    let err = verify_hybrid_with(&make_apk(&[("classes.dex", &bad_hdr)]), &opts, &exp, &tools)
        .unwrap_err();
    assert!(err.contains("header_size"), "{err}");

    // Seed 8: header-pointing string_data_off = 0 rejected instead of reading DEX magic.
    let mut hdr_str = plain_dex.clone();
    hdr_str[0x70..0x74].copy_from_slice(&0u32.to_le_bytes());
    let err = verify_hybrid_with(&make_apk(&[("classes.dex", &hdr_str)]), &opts, &exp, &tools)
        .unwrap_err();
    assert!(err.contains("string_data_off"), "{err}");

    // Seed 9: ULEB128 utf16_size mismatch against NUL-terminated MUTF-8 payload rejected.
    let mut bad_utf16 = plain_dex.clone();
    bad_utf16[0xa0] = 3; // descriptor is 29 bytes, not 3
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &bad_utf16)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("utf16_size"), "{err}");

    // Seed 10: game::defines propagates the malformed DEX cause rather than hiding it (P13).
    let err = crate::game::defines(&hdr_str, "exact.android.ExactActivity").unwrap_err();
    assert!(
        err.contains("string_data_off"),
        "defines must preserve malformed DEX cause, got: {err}"
    );

    // Seed 11: unsupported DEX version (e.g. 099) fails closed.
    let mut bad_ver = plain_dex.clone();
    bad_ver[4..7].copy_from_slice(b"099");
    let err = verify_hybrid_with(&make_apk(&[("classes.dex", &bad_ver)]), &opts, &exp, &tools)
        .unwrap_err();
    assert!(err.contains("unsupported version"), "{err}");

    // Seed 12: overlong 2-byte MUTF-8 (0xC0 0x81) and overlong 3-byte MUTF-8 (0xE0 0x80 0x80) fail closed.
    let mut overlong2 = plain_dex.clone();
    // Descriptor starts at 0xa1 (`Lexact/android/ExactActivity;`, 29 bytes); shorten utf16_size by 1
    // and replace first two bytes with overlong 2-byte sequence `0xC0 0x81`.
    overlong2[0xa0] = 28;
    overlong2[0xa1] = 0xC0;
    overlong2[0xa2] = 0x81;
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &overlong2)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("overlong 2-byte"), "{err}");

    let mut overlong3 = plain_dex.clone();
    overlong3[0xa0] = 27;
    overlong3[0xa1] = 0xE0;
    overlong3[0xa2] = 0x80;
    overlong3[0xa3] = 0x80;
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &overlong3)]),
        &opts,
        &exp,
        &tools,
    )
    .unwrap_err();
    assert!(err.contains("overlong 3-byte"), "{err}");

    // Seed 13: single-section DEX 041 with 0x78 container header succeeds when container_size/header_offset match.
    let mut dex041 = vec![0u8; 0x78];
    dex041[..8].copy_from_slice(b"dex\n041\0");
    dex041[0x24..0x28].copy_from_slice(&0x78u32.to_le_bytes());
    dex041[0x28..0x2c].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    // Shift all tables + string payload from 0x70 to 0x78 (+8 bytes).
    dex041.extend_from_slice(&plain_dex[0x70..]);
    let len041 = dex041.len() as u32;
    dex041[0x20..0x24].copy_from_slice(&len041.to_le_bytes());
    dex041[0x38..0x3c].copy_from_slice(&plain_dex[0x38..0x3c]);
    dex041[0x3c..0x40].copy_from_slice(&(0x78u32).to_le_bytes()); // string_ids_off
    dex041[0x40..0x44].copy_from_slice(&plain_dex[0x40..0x44]);
    dex041[0x44..0x48].copy_from_slice(&(0x7cu32).to_le_bytes()); // type_ids_off
    dex041[0x60..0x64].copy_from_slice(&plain_dex[0x60..0x64]);
    dex041[0x64..0x68].copy_from_slice(&(0x80u32).to_le_bytes()); // class_defs_off
    dex041[0x70..0x74].copy_from_slice(&len041.to_le_bytes()); // container_size
    dex041[0x74..0x78].copy_from_slice(&0u32.to_le_bytes()); // header_offset
    dex041[0x78..0x7c].copy_from_slice(&(0xa8u32).to_le_bytes()); // string_data_off (+8)
    assert!(crate::game::defines(&dex041, "exact.android.ExactActivity").is_ok());

    // Seed 14: DEX 041 rejects header_size 0x70, non-zero header_offset, and mismatched container_size.
    let mut dex041_bad_hdr = plain_dex.clone();
    dex041_bad_hdr[4..7].copy_from_slice(b"041");
    assert!(
        crate::game::defines(&dex041_bad_hdr, "exact.android.ExactActivity")
            .unwrap_err()
            .contains("header_size")
    );
    let mut dex041_bad_off = dex041.clone();
    dex041_bad_off[0x74..0x78].copy_from_slice(&0x10u32.to_le_bytes());
    assert!(
        crate::game::defines(&dex041_bad_off, "exact.android.ExactActivity")
            .unwrap_err()
            .contains("DEX 041 container")
    );
    let mut dex041_bad_csize = dex041.clone();
    dex041_bad_csize[0x70..0x74].copy_from_slice(&(len041 + 8).to_le_bytes());
    assert!(
        crate::game::defines(&dex041_bad_csize, "exact.android.ExactActivity")
            .unwrap_err()
            .contains("DEX 041 container")
    );

    // Seed 15: non-canonical overlong ULEB128 string length (0x9D 0x00 for 29) fails closed.
    let mut overlong_uleb = plain_dex.clone();
    overlong_uleb.insert(0xa1, 0x00);
    overlong_uleb[0xa0] = 0x80 | 29;
    let uleb_len = overlong_uleb.len() as u32;
    overlong_uleb[0x20..0x24].copy_from_slice(&uleb_len.to_le_bytes());
    assert!(
        crate::game::defines(&overlong_uleb, "exact.android.ExactActivity")
            .unwrap_err()
            .contains("overlong ULEB128")
    );

    // Seed 16: non-empty nm output with zero parseable defined symbols (including 4-token
    // noise, non-hex 3-token warnings, addressless 2-token definitions/undefineds, or
    // non-alphabetic single-char fields) fails closed (P13).
    let mut garbage_nm_tools = MockTools::plain("com.exact.dyn", false);
    garbage_nm_tools.android_symbols =
        "llvm-nm: warning: unrecognized flag\nno symbols here\n00001000 ? foo extra\nwarning: 1 foo\nwarning: T Java_exact_android_DynamicPaletteNative_setDynamicPalette\nT Java_exact_android_DynamicPaletteNative_setDynamicPalette\nU anything\n00001000 U anything\n"
            .into();
    let err = verify_hybrid_with(
        &make_apk(&[("classes.dex", &plain_dex)]),
        &opts,
        &exp,
        &garbage_nm_tools,
    )
    .unwrap_err();
    assert!(err.contains("zero parseable symbols"), "{err}");
}

#[test]
fn seeded_host_jars_require_host_and_runtime_definitions_across_dex_files() {
    let options = HybridVerifyOptions {
        from_host_jars: true,
        ..HybridVerifyOptions::for_host_pack(None)
    };
    let classes = [
        "exact.android.ExactApplication",
        "exact.android.ExactActivity",
        "exact.android.Native",
        "kotlin.jvm.internal.Intrinsics",
    ];
    let names = [
        "classes.dex",
        "classes2.dex",
        "classes3.dex",
        "classes4.dex",
    ];
    let verify = |omit, api, expected: &HybridExpectation, tools: &MockTools| {
        let so = host_library(expected.min_sdk);
        let mut dex = classes.map(|class| minimal_dex(&format!("L{};", class.replace('.', "/"))));
        set_marker(&mut dex[usize::from(omit == Some(0))], "D8", api);
        let mut entries: Vec<(&str, &[u8], u16)> = vec![
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("assets/app.plan", minimal_plan_bytes(), 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ];
        let included = dex.iter().enumerate().filter(|(i, _)| Some(*i) != omit);
        for (name, (_, bytes)) in names.into_iter().zip(included) {
            entries.push((name, bytes, 0));
        }
        verify_hybrid_with(&build_zip(&entries, true), &options, expected, tools)
    };
    let expected = resolve_expectations(&options).unwrap();
    let tools = MockTools::plain(&expected.package, false);
    verify(None, 29, &expected, &tools).unwrap();
    let error = verify(None, 30, &expected, &tools).unwrap_err();
    assert!(error.contains("D8") && error.contains("29"), "{error}");
    for (i, class) in classes.iter().enumerate() {
        let error = verify(Some(i), 29, &expected, &tools).unwrap_err();
        assert!(error.contains(class), "{error}");
    }

    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"host":{"android":{"minSdkVersion":30}}}"#,
    )
    .unwrap();
    let raised = resolve_expectations(&HybridVerifyOptions {
        app_dir: Some(app.path().into()),
        ..Default::default()
    })
    .unwrap();
    let current = MockTools::new(&raised.package, 30, false, false);
    verify(None, 30, &raised, &current).unwrap();
    assert!(verify(None, 29, &raised, &current)
        .unwrap_err()
        .contains("D8"));
    assert!(verify(None, 30, &raised, &tools)
        .unwrap_err()
        .contains("minSdk"));
}

fn set_marker(primary: &mut [u8], compiler: &str, api: u32) {
    let marker = format!(r#"~~{compiler}{{"min-api":{api}}}"#);
    primary[0x38..0x3c].copy_from_slice(&2u32.to_le_bytes());
    primary[0x40..0x44].copy_from_slice(&1u32.to_le_bytes());
    primary[0x44..0x48].copy_from_slice(&0x78u32.to_le_bytes());
    primary[0x74..0x78].copy_from_slice(&0xd0u32.to_le_bytes());
    primary[0xd0] = marker.len() as u8;
    primary[0xd1..0xd1 + marker.len()].copy_from_slice(marker.as_bytes());
}

fn host_library(api: u32) -> Vec<u8> {
    let mut so = elf(PAGE);
    so[56..58].copy_from_slice(&3u16.to_le_bytes());
    so.resize(232, 0);
    so[176..180].copy_from_slice(&4u32.to_le_bytes()); // PT_NOTE
    so[184..192].copy_from_slice(&232u64.to_le_bytes());
    so[208..216].copy_from_slice(&24u64.to_le_bytes());
    so.extend_from_slice(b"\x08\0\0\0\x04\0\0\0\x01\0\0\0Android\0");
    so.extend_from_slice(&api.to_le_bytes());
    so
}

#[test]
fn seeded_relink_requires_both_executables_at_the_declared_minimum() {
    let options = HybridVerifyOptions::for_host_pack(None);
    for (selected, stale) in [(29, 30), (30, 29)] {
        let mut expected = resolve_expectations(&options).unwrap();
        expected.min_sdk = selected;
        let tools = MockTools::new(&expected.package, selected, false, false);
        let verify = |compiler, dex_api, native_api| {
            let mut dex = minimal_dex("Lexact/android/ExactActivity;");
            set_marker(&mut dex, compiler, dex_api);
            let apk = build_zip(
                &[
                    ("AndroidManifest.xml", b"manifest", 0),
                    ("resources.arsc", b"res", 0),
                    ("assets/app.plan", minimal_plan_bytes(), 0),
                    (
                        "lib/arm64-v8a/libexact_android.so",
                        &host_library(native_api),
                        0,
                    ),
                    ("classes.dex", &dex, 0),
                ],
                true,
            );
            verify_hybrid_with(&apk, &options, &expected, &tools)
        };
        for compiler in ["D8", "R8"] {
            verify(compiler, selected, selected).unwrap();
            for (dex, native, entry) in [
                (stale, selected, "DEX"),
                (selected, stale, "ELF"),
                (stale, stale, "Restage"),
            ] {
                let error = verify(compiler, dex, native).unwrap_err();
                assert!(
                    error.contains("Restage")
                        && error.contains(entry)
                        && error.contains(&selected.to_string()),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn seeded_child_order_requires_matching_library_and_reader() {
    check_wire_pair(
        "ChildOrder",
        "EXACT_CHILD_ORDER",
        "child order",
        minimal_plan_bytes(),
        None,
    );
}

#[test]
fn seeded_backdrop_requires_matching_plan_library_and_reader() {
    let glass = contract::compile(
        r##"component App:
  view:
    box backgroundMaterial="glass" -exact-glass-tint="#ffffff40"
"##,
    )
    .unwrap()
    .encode();
    for (plan, selected) in [(&glass[..], true), (minimal_plan_bytes(), false)] {
        check_wire_pair(
            "MaterialBackdrop",
            "EXACT_MATERIAL_BACKDROP",
            "material backdrop",
            plan,
            Some(selected),
        );
    }
}

fn check_wire_pair(class: &str, marker: &str, label: &str, plan: &[u8], selected: Option<bool>) {
    let opts = HybridVerifyOptions::default();
    let expected = resolve_expectations(&opts).unwrap();
    let so = host_library(expected.min_sdk);
    let mut activity = minimal_dex("Lexact/android/ExactActivity;");
    set_marker(&mut activity, "R8", expected.min_sdk);
    let order = minimal_dex(&format!("Lexact/android/{class};"));
    for reader in [false, true] {
        let mut entries = vec![
            ("AndroidManifest.xml", b"manifest".as_slice(), 0),
            ("resources.arsc", b"res", 0),
            ("assets/app.plan", plan, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ("classes.dex", &activity, 0),
        ];
        if reader {
            entries.push(("classes2.dex", &order, 0));
        }
        let apk = build_zip(&entries, true);
        for encoder in [false, true] {
            let mut tools = MockTools::plain(&expected.package, false);
            if encoder {
                tools
                    .android_exports
                    .push_str(&format!("{marker} R 00002000 00000001\n"));
            }
            let zip = crate::verify::zip_directory(std::io::Cursor::new(&apk)).unwrap();
            let entries = zip.entries(&apk, None, "invalid test archive");
            let pack = crate::windows_host::check_host_api(
                entries,
                &tools.android_exports,
                expected.min_sdk,
                false,
            );
            for result in [
                pack,
                verify_hybrid_with(&apk, &opts, &expected, &tools).map(drop),
            ] {
                if reader == encoder && selected.is_none_or(|v| v == reader) {
                    result.unwrap();
                } else {
                    assert!(result.is_err_and(|e| e.contains(label)), "{label} accepted or misdiagnosed reader={reader} encoder={encoder} plan={selected:?}");
                }
            }
        }
    }
}

fn product_apk(body: &str, full: bool) -> Vec<u8> {
    let source = format!("component App:\n  state plain = true\n  view:\n    {body}\n");
    let plan = contract::compile(&source).unwrap().encode();
    let so = host_library(29);
    let activity = minimal_dex("Lexact/android/ExactActivity;");
    let controller = minimal_dex("Lexact/android/GestureController$StyleSlot;");
    let mut entries = vec![
        ("AndroidManifest.xml", b"manifest".as_slice(), 0),
        ("resources.arsc", b"res", 0),
        ("assets/app.plan", &plan, 0),
        ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ("classes.dex", &activity, 0),
    ];
    if full {
        entries.push(("classes2.dex", &controller, 0));
    }
    build_zip(&entries, true)
}

#[test]
fn seeded_gesture_controller_must_match_the_packaged_plan() {
    let mut opts = HybridVerifyOptions::default();
    let expected = resolve_expectations(&opts).unwrap();
    for (body, needs) in [
        ("column", false),
        (r#"column transition="opacity 1s, translate 300ms""#, true),
        (r#"column gesture="swipe(both, knee=64, commit=110)""#, true),
    ] {
        for full in [false, true] {
            let apk = product_apk(body, full);
            for (kind, style) in [("T", "T"), ("U", "U"), ("T", "U"), ("U", "T")] {
                let mut tools = MockTools::plain(&expected.package, false);
                tools.android_symbols.push_str(&format!(
                    "00002000 {kind} Java_exact_android_Native_gestureCreate\n\
                     00002010 {style} Java_exact_android_Native_gestureSetBoxStyle\n"
                ));
                for host_dev in [false, true] {
                    opts.host_dev = host_dev;
                    let result = verify_hybrid_with(&apk, &opts, &expected, &tools);
                    if (host_dev || needs) == full && full == (kind == "T") && kind == style {
                        result.unwrap();
                    } else {
                        assert!(result.unwrap_err().contains("gesture"));
                    }
                }
            }
        }
    }
}

#[test]
fn seeded_markdown_must_be_present_in_the_packaged_library() {
    let opts = HybridVerifyOptions::default();
    let expected = resolve_expectations(&opts).unwrap();
    for markup in [
        r#""none""#,
        r#""markdown""#,
        r#"(plain ? "none" : "markdown")"#,
    ] {
        let apk = product_apk(&format!(r#"text "**A**" markup={markup}"#), false);
        let mut tools = MockTools::plain(&expected.package, false);
        let result = verify_hybrid_with(&apk, &opts, &expected, &tools);
        if markup == r#""none""# {
            result.unwrap();
        } else {
            assert!(result.unwrap_err().contains("Markdown"));
        }
        tools
            .android_symbols
            .push_str("00002000 R EXACT_MARKDOWN\n");
        verify_hybrid_with(&apk, &opts, &expected, &tools).unwrap();
    }
}
