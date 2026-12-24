//! Android provider staging and signed carrier selection (LLP 1172.008.003 D2–D3).

use crate::hybrid_verify::{
    parse_verify_hybrid_args, verify_hybrid_with, HybridExpectation, HybridVerifyOptions,
};
use crate::hybrid_verify_tests::{build_zip, minimal_dex, MockTools};
use crate::native_views::stage_android_native_views;
use crate::tests::elf;
use crate::PAGE;
use std::ffi::OsString;

fn compile_app(
    manifest_json: &str,
    source: &str,
) -> (tempfile::TempDir, exact_plan::Plan, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(app.join("app.json"), manifest_json).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let bytes = contract::compile_path(&app.join("app.contract"))
        .expect("compile contract")
        .encode();
    let plan = exact_plan::Plan::decode(&bytes).expect("decode plan");
    (dir, plan, bytes)
}

#[test]
fn source_link_stages_the_custom_tab_only_when_reached() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("staged");
    let stage = |app: &std::path::Path| {
        let (plan, _) = contract::compile_path_for_build(
            &app.join("app.contract"),
            Default::default(),
            Some("android"),
        )
        .unwrap()
        .compiled
        .0
        .unwrap();
        stage_android_native_views(&plan, app, &out).unwrap()
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert_eq!(stage(&root.join("apps/hello")), 0);
    assert!(!out.exists());
    let reader = root.join("modules/packages/in-app-browser/tests/reader");
    assert_eq!(stage(&reader), 1);
    let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
    let manifest = read("AndroidManifest.xml");
    assert!(manifest.contains("android.support.customtabs.action.CustomTabsService"));
    assert!(manifest.contains("android.intent.action.VIEW"));
    assert!(manifest.contains(r#"android:scheme="https""#));
    assert!(read("Browser.kt").contains("android.support.customtabs.extra.SESSION"));
    assert!(read("calls.kt").contains("local/@exact/in-app-browser/openBrowser"));
}

fn multi_class_dex(descriptors: &[&str]) -> Vec<u8> {
    let n = descriptors.len() as u32;
    let string_ids_off = 0x70usize;
    let type_ids_off = string_ids_off + descriptors.len() * 4;
    let class_defs_off = type_ids_off + descriptors.len() * 4;
    let mut data_off = class_defs_off + descriptors.len() * 32;
    let mut string_offsets = Vec::with_capacity(descriptors.len());
    let mut strings_blob = Vec::new();
    for desc in descriptors {
        string_offsets.push(data_off as u32);
        strings_blob.push(desc.len() as u8);
        strings_blob.extend_from_slice(desc.as_bytes());
        strings_blob.push(0);
        data_off += 1 + desc.len() + 1;
    }
    let mut dex = vec![0u8; data_off.max(256)];
    dex[..8].copy_from_slice(b"dex\n039\0");
    let dex_len = dex.len() as u32;
    dex[0x20..0x24].copy_from_slice(&dex_len.to_le_bytes());
    dex[0x24..0x28].copy_from_slice(&0x70u32.to_le_bytes());
    dex[0x28..0x2c].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    dex[0x38..0x3c].copy_from_slice(&n.to_le_bytes());
    dex[0x3c..0x40].copy_from_slice(&(string_ids_off as u32).to_le_bytes());
    dex[0x40..0x44].copy_from_slice(&n.to_le_bytes());
    dex[0x44..0x48].copy_from_slice(&(type_ids_off as u32).to_le_bytes());
    dex[0x60..0x64].copy_from_slice(&n.to_le_bytes());
    dex[0x64..0x68].copy_from_slice(&(class_defs_off as u32).to_le_bytes());
    for (i, off) in string_offsets.iter().enumerate() {
        let s = string_ids_off + i * 4;
        dex[s..s + 4].copy_from_slice(&off.to_le_bytes());
        let t = type_ids_off + i * 4;
        dex[t..t + 4].copy_from_slice(&(i as u32).to_le_bytes());
        let c = class_defs_off + i * 32;
        dex[c..c + 4].copy_from_slice(&(i as u32).to_le_bytes());
    }
    let blob_start = class_defs_off + descriptors.len() * 32;
    dex[blob_start..blob_start + strings_blob.len()].copy_from_slice(&strings_blob);
    dex
}

#[test]
fn seeded_parse_verify_hybrid_args_refuses_conflicting_native_view_flags() {
    let args = |xs: &[&str]| xs.iter().map(OsString::from).collect::<Vec<_>>();
    let err = parse_verify_hybrid_args(
        &args(&["app.apk", "--expect-native-views", "--no-native-views"]),
        "usage",
    )
    .unwrap_err();
    assert!(err.contains("conflicting"), "{err}");
    let err = parse_verify_hybrid_args(
        &args(&["app.apk", "--no-native-views", "--expect-native-views"]),
        "usage",
    )
    .unwrap_err();
    assert!(err.contains("conflicting"), "{err}");
    assert_eq!(
        parse_verify_hybrid_args(&args(&["app.apk", "--expect-native-views"]), "usage")
            .unwrap()
            .expect_native_views,
        Some(true)
    );
}

#[test]
fn resolves_two_namespaces_without_parsing_kotlin_and_only_grants_selected_permissions() {
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    for slug in ["one", "two"] {
        let dir = app.join("modules").join(slug);
        std::fs::create_dir_all(dir.join("android")).unwrap();
        std::fs::write(dir.join("module.contract"),
            "module:\n  async read(z: string, a: number) -> unit\n  async unused() -> number\n  async verify(key: Id<Meter>) -> Id<Meter>\n  present open() -> string\n  stream live: string lossless(3)\n  stream newest: string latest-value\n  view meter-box:\n    prop label: string\n").unwrap();
        std::fs::write(
            dir.join("android/Meter.kt"),
            format!(
                "package exact.local.{slug}\n// fun exactModule( ... Kotlin checks the signature\n"
            ),
        )
        .unwrap();
    }
    let manifest =
        r#"{"app":{"id":"dev.exact.meters","name":"Meters"},"packages":["local/one","local/two"]}"#;
    std::fs::write(app.join("app.json"), manifest).unwrap();
    std::fs::write(
        app.join("app.contract"),
        r#"use read as left, meter-box as meter-left from "local/one"
use read as right, meter-box as meter-right from "local/two"
component App:
  action sample:
    left(a=1,z="left")
    right(a=2,z="right")
  view:
    column:
      meter-left label="a" height=40
      meter-right label="b" height=40
      button "Read" press=sample
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    let out = tmp.path().join("staged");
    let plain = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    assert_eq!(stage_android_native_views(&plain, &app, &out).unwrap(), 0);
    assert!(!out.exists());
    assert!(stage_android_native_views(&plan, &app, &app.join("nested")).is_err());

    let fragment = app.join("modules/two/android/AndroidManifest.xml");
    std::fs::write(&fragment, r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android"><uses-permission android:name="android.permission.CAMERA"/></manifest>"#).unwrap();
    assert!(stage_android_native_views(&plan, &app, &out)
        .unwrap_err()
        .contains("android.permissions"));
    assert!(!out.exists());
    let mut approved: serde_json::Value = serde_json::from_str(manifest).unwrap();
    approved["android"] = serde_json::json!({"permissions":["android.permission.CAMERA"]});
    std::fs::write(app.join("app.json"), approved.to_string()).unwrap();
    // The app also requests the permission. Only the second module may prompt for it.
    std::fs::create_dir(app.join("android")).unwrap();
    std::fs::copy(&fragment, app.join("android/AndroidManifest.xml")).unwrap();
    assert_eq!(stage_android_native_views(&plan, &app, &out).unwrap(), 2);
    let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
    for slug in ["one", "two"] {
        assert!(read("nv_entry.kt").contains(&format!("local-s3-{slug}-meter-box")));
        assert!(read("calls.kt").contains(&format!("exact.local.{slug}.invokeExact")));
    }
    let record: exact_module_schema::local::Release =
        serde_json::from_str(&read("ExactModules.json")).unwrap();
    assert_eq!(record.implementations.len(), 2);
    let body = read("bindings_0.kt");
    assert!(body.find("args.number()").unwrap() < body.find("args.text()").unwrap());
    assert!(body.contains("`read`(context, a0, a1)"));
    assert!(read("calls.kt").contains(r#""local/one/open" -> setOf<String>()"#));
    assert!(read("calls.kt")
        .contains(r#""local/two/open" -> setOf<String>("android.permission.CAMERA")"#));
    assert!(body.contains("`unused`(context)"));
    let verify = body.split_once("\"verify\" -> {").unwrap().1;
    assert!(verify.contains("val a0: String = args.text()"));
    assert!(verify.contains("val value: String = exact.local.one.`verify`(context, a0)"));
    assert!(verify.contains("out.text(value)"));
    assert!(body.contains("`live`(context)"));
    assert!(body.contains("emit(out.finish(), true)"));
    assert!(body.contains("emit(out.finish(), false)"));
    assert!(read("AndroidManifest.xml").contains("android.permission.CAMERA"));
    assert!(stage_android_native_views(&plan, &app, &out).is_err());
    assert_eq!(read("bindings_0.kt"), body);
    std::fs::write(
        fragment,
        r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android">
            <application>
                <service android:name="example.RecorderService"/>
                <receiver/>
            </application>
        </manifest>"#,
    )
    .unwrap();
    let bad = tmp.path().join("bad");
    let report = stage_android_native_views(&plan, &app, &bad).unwrap_err();
    assert_eq!(crate::check_manifests(&plan, &app, 29).unwrap_err(), report);
    for child in ["service example.RecorderService", "receiver"] {
        assert!(
            report
                .lines()
                .any(|line| line.contains("local/two -> AndroidManifest.xml")
                    && line.contains(child)
                    && line.contains("LLP 1172.008.003 D2–D3")),
            "{report}"
        );
    }
    assert!(!bad.exists());
}

#[test]
fn seeded_hybrid_verify_enforces_native_view_p9_isolation_and_presence() {
    let so = elf(PAGE);
    let exp = HybridExpectation {
        package: "dev.exact.mapapp".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };

    let (_, _, plain_plan_bytes) = compile_app(
        r#"{"name":"Plain","app":{"id":"dev.exact.mapapp","name":"Plain"}}"#,
        "component App:\n  view:\n    text \"Hello\"\n",
    );
    let map_manifest = r#"{"name":"MapApp","app":{"id":"dev.exact.mapapp","name":"MapApp"},"modules":["map-box"]}"#;
    let (map, nv_plan, nv_plan_bytes) = compile_app(
        map_manifest,
        "component App:\n  view:\n    map-box city=\"sf\" width=200 height=120\n",
    );

    // The APK below supplies synthetic provider DEX. A bare tag by itself supplies no Kotlin.
    let err =
        stage_android_native_views(&nv_plan, &map.path().join("app"), &map.path().join("stage"))
            .unwrap_err();
    assert!(err.contains("local/<slug>"), "{err}");

    let mut nv_so_tools = MockTools::plain("dev.exact.mapapp", false);
    nv_so_tools.android_dynamic_symbols = Some(format!(
        "{}0000000000001100 T Java_exact_android_ExactNativeViewHost_nativeCapability\n",
        nv_so_tools.android_symbols
    ));
    nv_so_tools
        .android_symbols
        .push_str("0000000000002000 t exact_android::native_views::encode_native_views_tail\n");

    // Seed 1: Non-native-view APK leaking any native-view class in DEX refused (P9).
    for leaked_desc in [
        "Lexact/android/ExactModule;",
        "Lexact/android/ExactNativeInstance;",
        "Lexact/android/ExactNativeEvents;",
        "Lexact/android/ExactNativeContainer;",
        "Lexact/android/ExactNativeViewHost$NativeBinding;",
        "Lexact/android/app/GeneratedExactModuleEntry;",
    ] {
        let leaked_dex = minimal_dex(leaked_desc);
        let apk = build_zip(
            &[
                ("AndroidManifest.xml", b"manifest", 0),
                ("resources.arsc", b"res", 0),
                ("classes.dex", &leaked_dex, 0),
                ("assets/app.plan", &plain_plan_bytes, 0),
                ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ],
            true,
        );
        let err = verify_hybrid_with(
            &apk,
            &HybridVerifyOptions::default(),
            &exp,
            &MockTools::plain("dev.exact.mapapp", false),
        )
        .unwrap_err();
        assert!(
            err.contains("zero-native-view isolation"),
            "expected P9 refusal for {leaked_desc}, got: {err}"
        );
    }

    // Seed 2: Non-native-view APK leaking capability export in shipped .so refused even without --unstripped-android.
    let plain_dex = minimal_dex("Lexact/android/ExactActivity;");
    let plain_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &plain_dex, 0),
            ("assets/app.plan", &plain_plan_bytes, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &plain_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &nv_so_tools,
    )
    .unwrap_err();
    assert!(err.contains("zero-native-view isolation"), "{err}");

    // Seed 3: Non-native-view APK leaking exact_android::native_views symbols in unstripped .so refused.
    let mut leaked_unstripped_only = MockTools::plain("dev.exact.mapapp", false);
    leaked_unstripped_only
        .android_symbols
        .push_str("0000000000002000 t exact_android::native_views::encode_native_views_tail\n");
    let err = verify_hybrid_with(
        &plain_apk,
        &HybridVerifyOptions {
            unstripped_android: Some("android.so".into()),
            ..Default::default()
        },
        &exp,
        &leaked_unstripped_only,
    )
    .unwrap_err();
    assert!(err.contains("zero-native-view isolation"), "{err}");

    // Seed 4: Corrupt assets/app.plan fails closed (P13).
    let corrupt_plan_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &plain_dex, 0),
            ("assets/app.plan", b"NOT-A-VALID-PLAN", 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &corrupt_plan_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("dev.exact.mapapp", false),
    )
    .unwrap_err();
    assert!(err.contains("assets/app.plan decode failed"), "{err}");

    // Seed 5: Malformed DEX header, unsupported version, trailing bytes, non-descriptor class,
    // missing primary classes.dex, and numbering gap all fail closed (P13).
    let mut bad_header_dex = plain_dex.clone();
    bad_header_dex[0x24..0x28].copy_from_slice(&0x50u32.to_le_bytes());
    let mut bad_version_dex = plain_dex.clone();
    bad_version_dex[4..7].copy_from_slice(b"099");
    let mut v041_legacy_dex = plain_dex.clone();
    v041_legacy_dex[4..7].copy_from_slice(b"041");
    let mut trailing_dex = plain_dex.clone();
    trailing_dex.extend_from_slice(&[0u8; 4]);
    let bad_desc_dex = minimal_dex("NOT_A_DESCRIPTOR");
    for bad_dex in [
        b"NOT-A-DEX".as_slice(),
        &bad_header_dex,
        &bad_version_dex,
        &v041_legacy_dex,
        &trailing_dex,
        &bad_desc_dex,
    ] {
        let apk = build_zip(
            &[
                ("AndroidManifest.xml", b"manifest", 0),
                ("resources.arsc", b"res", 0),
                ("classes.dex", bad_dex, 0),
                ("assets/app.plan", &plain_plan_bytes, 0),
                ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ],
            true,
        );
        let err = verify_hybrid_with(
            &apk,
            &HybridVerifyOptions::default(),
            &exp,
            &MockTools::plain("dev.exact.mapapp", false),
        )
        .unwrap_err();
        assert!(err.contains("malformed DEX"), "{err}");
    }
    let only_classes2 = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes2.dex", &plain_dex, 0),
            ("assets/app.plan", &plain_plan_bytes, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &only_classes2,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("dev.exact.mapapp", false),
    )
    .unwrap_err();
    assert!(err.contains("canonical contiguous"), "{err}");

    let gap_dex_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &plain_dex, 0),
            ("classes3.dex", &plain_dex, 0),
            ("assets/app.plan", &plain_plan_bytes, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &gap_dex_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("dev.exact.mapapp", false),
    )
    .unwrap_err();
    assert!(err.contains("canonical contiguous"), "{err}");

    // Seed 5b: Duplicate class definitions across DEX files are refused (P13).
    let dup_dex_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &plain_dex, 0),
            ("classes2.dex", &plain_dex, 0),
            ("assets/app.plan", &plain_plan_bytes, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &dup_dex_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("dev.exact.mapapp", false),
    )
    .unwrap_err();
    assert!(err.contains("duplicate DEX class definitions"), "{err}");

    // Seed 6: Omit one required class at a time from an otherwise valid APK.
    let all_nv_descs = [
        ("Lexact/android/SceneOverflowIndex;", "SceneOverflowIndex"),
        ("Lexact/android/ExactNativeViewHost;", "ExactNativeViewHost"),
        ("Lexact/android/ExactModule;", "ExactModule"),
        ("Lexact/android/ExactNativeInstance;", "ExactNativeInstance"),
        ("Lexact/android/ExactNativeEvents;", "ExactNativeEvents"),
        (
            "Lexact/android/ExactNativeContainer;",
            "ExactNativeContainer",
        ),
        ("Lexact/android/ExactModuleEntry;", "ExactModuleEntry"),
        (
            "Lexact/android/app/GeneratedExactModuleEntry;",
            "GeneratedExactModuleEntry",
        ),
    ];
    let nv_apk = |plan: &[u8], omit: Option<&str>| {
        let mut descs = vec!["Lexact/android/ExactActivity;"];
        for (desc, name) in all_nv_descs {
            if Some(name) != omit {
                descs.push(desc);
            }
        }
        build_zip(
            &[
                ("AndroidManifest.xml", b"manifest", 0),
                ("resources.arsc", b"res", 0),
                ("classes.dex", &multi_class_dex(&descs), 0),
                ("assets/app.plan", plan, 0),
                ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ],
            true,
        )
    };
    let verify =
        |apk: &[u8]| verify_hybrid_with(apk, &HybridVerifyOptions::default(), &exp, &nv_so_tools);
    let (_, _, mixed) = compile_app(
        map_manifest,
        r#"component App:
  view:
    column:
      scroll overflow-x="auto" overflow-y="hidden":
        row:
          for label in ["One", "Two", "Three", "Four"] key=label:
            text label width=240 flex-shrink=0
      map-box city="sf" width=200 height=120
"#,
    );
    verify(&nv_apk(&mixed, None)).unwrap();
    let err = verify(&nv_apk(&mixed, Some("SceneOverflowIndex"))).unwrap_err();
    assert!(err.contains("SceneOverflowIndex"), "{err}");
    for (_, expected_name) in all_nv_descs {
        let err = verify(&nv_apk(&nv_plan_bytes, Some(expected_name))).unwrap_err();
        assert!(
            err.contains(expected_name),
            "omitting {expected_name} must fail closed, got: {err}"
        );
    }

    // Seed 7: Native-view APK whose shipped .so lacks dynamic capability export refused even without --unstripped-android.
    let valid_nv_apk = nv_apk(&nv_plan_bytes, None);
    let err = verify_hybrid_with(
        &valid_nv_apk,
        &HybridVerifyOptions {
            expect_native_views: Some(true),
            ..Default::default()
        },
        &exp,
        &MockTools::plain("dev.exact.mapapp", false),
    )
    .unwrap_err();
    assert!(
        err.contains("Java_exact_android_ExactNativeViewHost_nativeCapability"),
        "{err}"
    );

    // Seed 8: Expectation flag mismatch against assets/app.plan refused (P13).
    let err = verify_hybrid_with(
        &valid_nv_apk,
        &HybridVerifyOptions {
            expect_native_views: Some(false),
            ..Default::default()
        },
        &exp,
        &nv_so_tools,
    )
    .unwrap_err();
    assert!(err.contains("disagrees"), "{err}");

    // Seed 9: DEX MUTF-8 decodes supplementary Unicode surrogate pairs and rejects wrong utf16_size.
    let mut mutf8_dex = vec![0u8; 256];
    mutf8_dex[..8].copy_from_slice(b"dex\n039\0");
    let mutf8_len = mutf8_dex.len() as u32;
    mutf8_dex[0x20..0x24].copy_from_slice(&mutf8_len.to_le_bytes());
    mutf8_dex[0x24..0x28].copy_from_slice(&0x70u32.to_le_bytes());
    mutf8_dex[0x28..0x2c].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    mutf8_dex[0x38..0x3c].copy_from_slice(&1u32.to_le_bytes());
    mutf8_dex[0x3c..0x40].copy_from_slice(&0x70u32.to_le_bytes());
    mutf8_dex[0x40..0x44].copy_from_slice(&1u32.to_le_bytes());
    mutf8_dex[0x44..0x48].copy_from_slice(&0x74u32.to_le_bytes());
    mutf8_dex[0x60..0x64].copy_from_slice(&1u32.to_le_bytes());
    mutf8_dex[0x64..0x68].copy_from_slice(&0x80u32.to_le_bytes());
    mutf8_dex[0x70..0x74].copy_from_slice(&0xa0u32.to_le_bytes());
    mutf8_dex[0x74..0x78].copy_from_slice(&0u32.to_le_bytes());
    // "Lmyapp/V" (8) + U+1F600 as MUTF-8 surrogate pair (2 UTF-16 units, 6 bytes) + ";" (1) = 11 UTF-16 units.
    let mutf8_bytes: &[u8] = &[
        b'L', b'm', b'y', b'a', b'p', b'p', b'/', b'V', 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80, b';',
    ];
    mutf8_dex[0xa0] = 11;
    mutf8_dex[0xa1..0xa1 + mutf8_bytes.len()].copy_from_slice(mutf8_bytes);
    mutf8_dex[0xa1 + mutf8_bytes.len()] = 0;
    let mutf8_ok_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &mutf8_dex, 0),
            ("assets/app.plan", &plain_plan_bytes, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    verify_hybrid_with(
        &mutf8_ok_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("dev.exact.mapapp", false),
    )
    .expect("valid MUTF-8 supplementary Unicode DEX class descriptor must pass");

    mutf8_dex[0xa0] = 10; // wrong declared UTF-16 code-unit length
    let mutf8_bad_apk = build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &mutf8_dex, 0),
            ("assets/app.plan", &plain_plan_bytes, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ],
        true,
    );
    let err = verify_hybrid_with(
        &mutf8_bad_apk,
        &HybridVerifyOptions::default(),
        &exp,
        &MockTools::plain("dev.exact.mapapp", false),
    )
    .unwrap_err();
    assert!(err.contains("malformed DEX"), "{err}");

    // Seed 10: Plain APK DEX leaking optional OcclusionSyncCache classes (e.g. D8 build) refused (P9).
    for leaked_desc in [
        "Lexact/android/OcclusionSyncCache;",
        "Lexact/android/OcclusionSyncCache$ParentIndex;",
        "Lexact/android/OcclusionSyncCacheKt;",
    ] {
        let leaked_cache_dex = multi_class_dex(&["Lexact/android/ExactActivity;", leaked_desc]);
        let leaked_cache_apk = build_zip(
            &[
                ("AndroidManifest.xml", b"manifest", 0),
                ("resources.arsc", b"res", 0),
                ("classes.dex", &leaked_cache_dex, 0),
                ("assets/app.plan", &plain_plan_bytes, 0),
                ("lib/arm64-v8a/libexact_android.so", &so, 0),
            ],
            true,
        );
        let err = verify_hybrid_with(
            &leaked_cache_apk,
            &HybridVerifyOptions {
                expect_native_views: Some(false),
                ..Default::default()
            },
            &exp,
            &MockTools::plain("dev.exact.mapapp", false),
        )
        .unwrap_err();
        assert!(
            err.contains("OcclusionSyncCache") && err.contains("P9"),
            "leaked {leaked_desc} must fail closed, got: {err}"
        );
    }

    // Valid native-view APK passes when the plan, DEX and both libraries agree.
    verify_hybrid_with(
        &valid_nv_apk,
        &HybridVerifyOptions {
            expect_native_views: Some(true),
            unstripped_android: Some("android.so".into()),
            ..Default::default()
        },
        &exp,
        &nv_so_tools,
    )
    .expect("valid native-view APK must pass");
}

#[test]
fn seeded_module_abi_and_license_text_must_match_the_provider_dex() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    let module = root.join("modules/meter");
    fs::create_dir_all(module.join("android")).unwrap();
    fs::write(root.join("app.json"), r#"{"app":{"id":"example.meter","name":"Meter"},"packages":["local/meter"],"link":["local/meter"]}"#).unwrap();
    fs::write(
        root.join("app.contract"),
        "component App:\n  view:\n    text \"Meter\"\n",
    )
    .unwrap();
    fs::write(
        module.join("android/Meter.kt"),
        "package exact.local.meter\n",
    )
    .unwrap();
    let aar = crate::tests::zip(
        &[
            ("AndroidManifest.xml", b"<manifest/>", 0),
            ("third_party_licenses.txt", b"Terms", 8),
        ],
        false,
        None,
    );
    fs::write(module.join("android/meter.aar"), aar).unwrap();
    let stage = |ty: &str| {
        fs::write(
            module.join("module.contract"),
            format!("module:\n  async read() -> {ty}\n"),
        )
        .unwrap();
        let plan = contract::compile_path(&root.join("app.contract")).unwrap();
        let out = tmp.path().join(ty);
        stage_android_native_views(&plan, &root, &out).unwrap();
        let marker = fs::read_to_string(out.join("release.kt")).unwrap();
        let class = marker.split_whitespace().last().unwrap();
        let dex = multi_class_dex(&[
            &format!("Lexact/android/app/{class};"),
            "Lexact/android/app/GeneratedLocalCalls;",
            "Lexact/android/LocalCalls;",
        ]);
        (
            plan.encode(),
            fs::read(out.join("ExactModules.json")).unwrap(),
            dex,
        )
    };

    let expected = HybridExpectation {
        package: "example.meter".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };
    let mut tools = MockTools::plain(&expected.package, false);
    for method in ["take", "complete", "sample"] {
        tools.android_symbols.push_str(&format!(
            "0000000000001100 T Java_exact_android_LocalCalls_{method}\n"
        ));
    }
    let verify = |plan: &[u8], release: &[u8], dex: &[u8], notices: Option<&[u8]>| {
        let so = elf(PAGE);
        let mut entries = vec![
            ("AndroidManifest.xml", &b"manifest"[..], 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", dex, 0),
            ("assets/app.plan", plan, 0),
            ("assets/ExactModules.json", release, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ];
        if let Some(text) = notices {
            entries.push(("assets/ExactNotices.txt", text, 8));
        }
        let apk = crate::tests::zip(&entries, true, None);
        verify_hybrid_with(&apk, &HybridVerifyOptions::default(), &expected, &tools)
    };
    let (old_plan, old, before) = stage("string");
    let (new_plan, new, after) = stage("number");
    let notices = Some(&b"meter.aar\nTerms\n"[..]);
    verify(&old_plan, &old, &before, notices).unwrap();
    verify(&new_plan, &new, &after, notices).unwrap();
    for result in [
        verify(&new_plan, &new, &before, notices),
        verify(&old_plan, &old, &after, notices),
        verify(&new_plan, &new, &after, None),
        verify(&new_plan, &new, &after, Some(b"Other terms")),
    ] {
        let err = result.unwrap_err();
        assert!(err.contains("provider DEX disagrees"), "{err}");
    }
}

#[test]
fn seeded_protocol_handlers_stage_only_custom_routes_without_module_code() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("app");
    fs::create_dir(&root).unwrap();
    let plan = contract::compile(
        r#"routes nav:
  home "/":
    order "/item"
    payment "/return"

component App:
  derive link = searchParam(top(nav), "url")
  view:
    text link
"#,
    )
    .unwrap();
    let out = tmp.path().join("staged");
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"dev.exact.orders","name":"Orders"}}"#,
    )
    .unwrap();
    assert_eq!(stage_android_native_views(&plan, &root, &out).unwrap(), 0);
    assert!(!out.exists());
    fs::write(
        root.join("app.json"),
        r#"{
        "app":{"id":"dev.exact.orders","name":"Orders"},
        "protocol_handlers":[
            {"protocol":"shop","url":"/item?url=%s"},
            {"protocol":"shop+return","url":"/return?url=%s"},
            {"protocol":"archive","url":"/archived?url=%s","distribution_only":true}
        ]
    }"#,
    )
    .unwrap();
    assert_eq!(stage_android_native_views(&plan, &root, &out).unwrap(), 0);
    let xml = fs::read_to_string(out.join("AndroidManifest.xml")).unwrap();
    for marker in [
        "android.intent.action.VIEW",
        "android.intent.category.DEFAULT",
        "android.intent.category.BROWSABLE",
        "android:scheme=",
    ] {
        assert_eq!(xml.matches(marker).count(), 2, "{xml}");
    }
    for s in ["shop", "shop+return"] {
        assert!(xml.contains(&format!("android:scheme=\"{s}\"")));
    }
    // Android delivers a link to onNewIntent when this activity tops its task.
    assert!(xml.contains(r#"android:launchMode="singleTop""#), "{xml}");
    assert!(!xml.contains("ExactDocumentActivity"));
    assert!(!xml.contains("archive"));
    let kt = fs::read_to_string(out.join("ExactProtocol.kt")).unwrap();
    assert!(
        kt.contains(r#""shop" -> "/item?url=%s""#)
            && kt.contains(r#""shop+return" -> "/return?url=%s""#),
        "{kt}"
    );
    assert!(!kt.contains("archived"));
    assert_eq!(fs::read_dir(out).unwrap().count(), 2);
}

fn protocol_windows() -> (tempfile::TempDir, exact_plan::Plan, Vec<u8>) {
    compile_app(
        r#"{"app":{"id":"dev.exact.orders","name":"Orders"},"orientation":"portrait","protocol_handlers":[{"protocol":"shop","url":"/item?url=%s"}]}"#,
        r#"routes nav:
  home "/":
    order "/item"
component App:
  derive link = searchParam(top(nav), "url")
  action newWindow:
    openWindow(path("home"), reuse=false)
  view:
    button press=newWindow:
      text link
"#,
    )
}

const PROTOCOL_LAUNCHER: &str = r#"          E: activity (line=15)
            A: http://schemas.android.com/apk/res/android:name(0x01010003)="exact.android.ExactActivity" (Raw: "exact.android.ExactActivity")
            A: http://schemas.android.com/apk/res/android:exported(0x01010010)=true
            A: http://schemas.android.com/apk/res/android:launchMode(0x0101001d)=1
              E: intent-filter (line=25)
                  E: action (line=26)
                    A: http://schemas.android.com/apk/res/android:name(0x01010003)="android.intent.action.VIEW" (Raw: "android.intent.action.VIEW")
                  E: category (line=27)
                    A: http://schemas.android.com/apk/res/android:name(0x01010003)="android.intent.category.DEFAULT" (Raw: "android.intent.category.DEFAULT")
                  E: category (line=28)
                    A: http://schemas.android.com/apk/res/android:name(0x01010003)="android.intent.category.BROWSABLE" (Raw: "android.intent.category.BROWSABLE")
                  E: data (line=29)
                    A: http://schemas.android.com/apk/res/android:scheme(0x01010027)="shop" (Raw: "shop")
"#;

const PROTOCOL_EXPORTS: &str = "Java_exact_android_Native_appCreate T 00001000 00000010\n\
                   Java_exact_android_Native_createInApp T 00001100 00000010\n\
                   Java_exact_android_Native_open T 00001200 00000010\n";

fn protocol_apk(plan: &[u8], document: bool) -> Vec<u8> {
    let classes = [
        "Lexact/android/ExactActivity;",
        "Lexact/android/ExactDocumentActivity;",
    ];
    let dex = multi_class_dex(if document { &classes } else { &classes[..1] });
    build_zip(
        &[
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", plan, 0),
            ("lib/arm64-v8a/libexact_android.so", &elf(PAGE), 0),
        ],
        true,
    )
}

fn verify_protocol(
    tmp: &tempfile::TempDir,
    apk: &[u8],
    fragment: &str,
    exports: &str,
) -> crate::Result<()> {
    let expected = HybridExpectation {
        package: "dev.exact.orders".into(),
        world: None,
        min_sdk: 29,
        allow_cleartext: false,
    };
    let mut tools = MockTools::plain(&expected.package, false).with_android_exports(exports);
    tools.tree.push_str(fragment);
    verify_hybrid_with(
        apk,
        &HybridVerifyOptions {
            app_dir: Some(tmp.path().join("app")),
            ..Default::default()
        },
        &expected,
        &tools,
    )
    .map(drop)
}

#[test]
fn seeded_android_window_links_open_before_root_navigation() {
    for (target, opens) in [
        (r#"target="_blank""#, true),
        (r#"window="new""#, true),
        (r#"window="reuse""#, true),
        (r#"window="auto""#, true),
        (r#"target="_self""#, false),
        (r#"target="editor""#, false),
    ] {
        let (tmp, plan, _) = compile_app(
            r#"{"app":{"id":"dev.exact.orders","name":"Orders"},"protocol_handlers":[{"protocol":"shop","url":"/item?url=%s"}]}"#,
            &format!(
                r#"routes nav:
  home "/":
    order "/item"
component App:
  derive link = searchParam(top(nav), "url")
  action follow(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=`${{top(nav).id}}` navigate=follow:
      link "Order" href="/item" {target}
      text link
"#
            ),
        );
        let out = tmp.path().join("staged");
        stage_android_native_views(&plan, &tmp.path().join("app"), &out).unwrap();
        assert_eq!(out.join("document-activity").exists(), opens, "{target}");
    }
}

#[test]
fn seeded_protocol_windows_keep_a_private_standard_document_activity() {
    let (tmp, plan, _) = protocol_windows();
    let out = tmp.path().join("staged");
    stage_android_native_views(&plan, &tmp.path().join("app"), &out).unwrap();
    let xml = std::fs::read_to_string(out.join("AndroidManifest.xml")).unwrap();
    let manifest = roxmltree::Document::parse(&xml).unwrap();
    let ns = "http://schemas.android.com/apk/res/android";
    let mut activities = manifest
        .descendants()
        .filter(|n| n.has_tag_name("activity"));
    let primary = activities.next().unwrap();
    let document = activities
        .next()
        .expect("singleTop would reuse the primary window");
    assert!(activities.next().is_none());
    assert_eq!(primary.attribute((ns, "launchMode")), Some("singleTop"));
    assert_eq!(
        document.attribute((ns, "name")),
        Some("exact.android.ExactDocumentActivity")
    );
    assert_eq!(document.attribute((ns, "exported")), Some("false"));
    assert_eq!(document.attribute((ns, "launchMode")), None);
    assert_eq!(
        document.attribute((ns, "screenOrientation")),
        Some("sensorPortrait")
    );
    assert!(!document.children().any(|n| n.is_element()));
    assert!(out.join("document-activity").is_file());
}

#[test]
fn seeded_packaged_protocol_routes_match_the_exported_activity() {
    let (tmp, _, plan) = compile_app(
        r#"{"app":{"id":"dev.exact.orders","name":"Orders"},"protocol_handlers":[{"protocol":"shop","url":"/open?url=%s"}]}"#,
        "routes nav:\n  home \"/\":\n    order \"/open\"\ncomponent App:\n  derive link = searchParam(top(nav), \"url\")\n  view:\n    text link\n",
    );
    let apk = protocol_apk(&plan, false);
    let check = |fragment: &str, exports: &str| verify_protocol(&tmp, &apk, fragment, exports);
    let fragment = PROTOCOL_LAUNCHER;
    let exports = PROTOCOL_EXPORTS;
    let leaked = verify_protocol(&tmp, &protocol_apk(&plan, true), fragment, exports).unwrap_err();
    assert!(leaked.contains("document activity in DEX"), "{leaked}");
    for required in ["appCreate", "createInApp", "open"] {
        let err = check(fragment, &exports.replace(required, "missing")).unwrap_err();
        assert!(err.contains(required), "{err}");
    }
    let verify = |fragment: &str| check(fragment, exports);
    verify(fragment).unwrap();
    let private = r#"          E: activity (line=30)
            A: http://schemas.android.com/apk/res/android:name(0x01010003)="example.Proxy"
            A: http://schemas.android.com/apk/res/android:exported(0x01010010)=false
"#;
    verify(&format!("{fragment}{private}")).unwrap();
    let filters = &fragment[fragment.find("              E: intent-filter").unwrap()..];
    for bad in [
        String::new(),
        fragment.replace("shop", "other"),
        fragment.replace("action.VIEW", "action.SEND"),
        fragment.replace("category.BROWSABLE", "category.HOME"),
        fragment.replace("ExactActivity", "OtherActivity"),
        fragment.replace("=true", "=false"),
        fragment.replace("launchMode(0x0101001d)=1", "launchMode(0x0101001d)=2"),
        fragment.replace("launchMode", "unrelated"),
        fragment.trim_end().rsplit_once('\n').unwrap().0.to_owned(),
        format!("{fragment}{filters}"),
        format!("{fragment}{}", private.replace("=false", "=true")),
        format!("{fragment}{private}{filters}"),
        format!("{fragment}{}", filters.replace("shop", "other")),
    ] {
        let err = verify(&bad).unwrap_err();
        assert!(err.contains("protocol"), "{err}");
    }
    let manifest = tmp.path().join("app/app.json");
    let json = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, json.replace("?url=", "?missing=")).unwrap();
    let error = verify(fragment).unwrap_err();
    assert!(error.contains("/open?missing=%s"), "{error}");

    std::fs::write(
        manifest,
        r#"{"app":{"id":"dev.exact.orders","name":"Orders"}}"#,
    )
    .unwrap();
    let launcher = fragment.strip_suffix(filters).unwrap();
    verify(&format!("{launcher}{private}")).unwrap();
    for altered in [
        private.replace("=false", "=true"),
        private.lines().take(2).collect::<Vec<_>>().join("\n"),
    ] {
        let error = verify(&format!("{launcher}{altered}")).unwrap_err();
        assert!(error.contains("exported"), "{error}");
    }
}

#[test]
fn seeded_packaged_protocol_windows_require_matching_manifest_and_dex() {
    let (tmp, _, plan) = protocol_windows();
    let apk = protocol_apk(&plan, true);
    let settings = r#"            A: http://schemas.android.com/apk/res/android:screenOrientation(0x0101001e)=7
            A: http://schemas.android.com/apk/res/android:configChanges(0x0101001f)=0x40000fa4
            A: http://schemas.android.com/apk/res/android:windowSoftInputMode(0x0101022b)=0x00000012
            A: http://schemas.android.com/apk/res/android:resizeableActivity(0x010104f6)=true
"#;
    let (attrs, filters) = PROTOCOL_LAUNCHER.split_at(
        PROTOCOL_LAUNCHER
            .find("              E: intent-filter")
            .unwrap(),
    );
    let launcher = format!("{attrs}{settings}{filters}");
    let document = format!(
        r#"          E: activity (line=32)
            A: http://schemas.android.com/apk/res/android:name(0x01010003)="exact.android.ExactDocumentActivity" (Raw: "exact.android.ExactDocumentActivity")
            A: http://schemas.android.com/apk/res/android:exported(0x01010010)=false
{settings}"#
    );
    let tree = format!("{launcher}{document}");
    let verify = |tree: &str| verify_protocol(&tmp, &apk, tree, PROTOCOL_EXPORTS);
    verify(&tree).unwrap();
    let missing =
        verify_protocol(&tmp, &protocol_apk(&plan, false), &tree, PROTOCOL_EXPORTS).unwrap_err();
    assert!(missing.contains("document activity in DEX"), "{missing}");
    let moved = verify(&format!("{attrs}{settings}{document}{filters}")).unwrap_err();
    assert!(moved.contains("intent filter"), "{moved}");
    let mode = "            A: http://schemas.android.com/apk/res/android:launchMode(0x0101001d)=";
    for bad in [
        String::new(),
        document.replace("ExactDocumentActivity", "OtherActivity"),
        document.replace("=false", "=true"),
        format!("{document}{mode}1\n"),
        format!("{document}{document}"),
    ] {
        let err = verify(&format!("{launcher}{bad}")).unwrap_err();
        assert!(err.contains("protocol"), "{err}");
    }
    for setting in settings.lines() {
        let bad = document.replace(&format!("{setting}\n"), "");
        let err = verify(&format!("{launcher}{bad}")).expect_err(setting);
        assert!(err.contains("protocol"), "{err}");
    }
    verify(&format!("{tree}{mode}0\n")).unwrap();
    verify(&format!("{document}{launcher}")).unwrap();
}

#[test]
fn seeded_protocol_destination_must_open_before_staging() {
    let manifest = r#"{"app":{"id":"dev.exact.orders","name":"Orders"},"protocol_handlers":[{"protocol":"shop","url":"/item?url=%s"}]}"#;
    for routes in [
        "",
        "routes nav:\n  home \"/\":\n    order \"/missing\"\n",
        "routes nav:\n  home \"/\":\n    order \"/item\"\n",
    ] {
        let source = format!("{routes}component App:\n  view:\n    text \"Orders\"\n");
        let (tmp, plan, _) = compile_app(manifest, &source);
        let out = tmp.path().join("staged");
        let error = stage_android_native_views(&plan, &tmp.path().join("app"), &out).unwrap_err();
        assert!(
            error.contains("shop") && error.contains("/item?url=%s"),
            "{error}"
        );
        assert!(!out.exists());
    }
}

#[test]
fn seeded_window_extensions_are_optional_and_only_staged_for_fold_consumers() {
    let split = r#"routes nav:
  inbox "/" split Inbox width=240 minWidth=600:
    item "/item" Item
component App:
  view:
    main:
      outlet
component Inbox:
  view:
    text "Inbox"
component Item:
  view:
    text "Item"
"#;
    let style = r#"type V = { safeAreaLeft: number }
component App:
  resource v = exactViewport() as shape V
  derive size = `calc(env(viewport-segment-width 0 0) - ${v.safeAreaLeft}px)`
  view:
    column width=size:
      text "Item"
"#;
    let check = |source: &str, needs_fold: bool| {
        let (dir, plan, _) = compile_app(
            r#"{"name":"Fold","app":{"id":"dev.exact.fold","name":"Fold"}}"#,
            source,
        );
        let out = dir.path().join("staged");
        stage_android_native_views(&plan, &dir.path().join("app"), &out).unwrap();
        if !needs_fold {
            assert!(!out.exists());
            return;
        }
        let manifest = std::fs::read_to_string(out.join("AndroidManifest.xml"))
            .expect("fold consumers need Window Extensions on the app class path");
        let (_, app) = manifest.split_once("<application").unwrap();
        let (children, _) = app.split_once("</application>").unwrap();
        assert!(children.contains(
            r#"<uses-library android:name="androidx.window.extensions" android:required="false" />"#
        ));
    };
    check(split, true);
    check(style, true);
    check(
        r#"component App:
  state size = "env(viewport-segment-height 0 0)"
  view:
    column height=size:
      text "Item"
"#,
        true,
    );
    for (field, needs_fold) in [
        ("devicePosture: string", true),
        ("horizontalViewportSegments: number", true),
        ("verticalViewportSegments: number", true),
        ("segments: Segment[]", true),
        ("width: number", false),
    ] {
        let source = format!(
            r#"type Segment = {{ x: number, y: number, width: number, height: number }}
type V = {{ {field} }}
component App:
  resource v = exactViewport() as shape V
  view:
    text "viewport-segment-width"
"#
        );
        check(&source, needs_fold);
    }
}

#[test]
fn orientation_is_staged_on_the_launch_activity_without_any_module() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    fs::create_dir(&app).unwrap();
    let plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    for (word, android) in [
        ("any", "fullUser"),
        ("portrait", "sensorPortrait"),
        ("landscape", "sensorLandscape"),
        ("portrait-primary", "portrait"),
        ("portrait-secondary", "reversePortrait"),
        ("landscape-primary", "landscape"),
        ("landscape-secondary", "reverseLandscape"),
        ("natural", "nosensor"),
    ] {
        fs::write(
            app.join("app.json"),
            serde_json::json!({"orientation":word}).to_string(),
        )
        .unwrap();
        let out = tmp.path().join(word);
        assert_eq!(stage_android_native_views(&plan, &app, &out).unwrap(), 0);
        assert_eq!(out.join("natural-orientation").exists(), word == "natural");
        let xml = fs::read_to_string(out.join("AndroidManifest.xml"))
            .expect("an orientation needs a manifest");
        let (_, activity) = xml
            .split_once("android:name=\"exact.android.ExactActivity\"")
            .unwrap();
        let (attrs, _) = activity.split_once('>').unwrap();
        assert!(!xml.contains("android:launchMode"), "{attrs}");
        assert!(
            attrs.contains(&format!("android:screenOrientation=\"{android}\"")),
            "{word}: {attrs}"
        );
    }
    fs::write(app.join("app.json"), "{}").unwrap();
    let absent = tmp.path().join("absent");
    stage_android_native_views(&plan, &app, &absent).unwrap();
    assert!(!absent.exists());
}

#[test]
fn packaged_orientation_belongs_to_the_launcher() {
    let activity = |name: &str, attr: &str| {
        format!(
        "          E: activity (line=2)\n            A: http://schemas.android.com/apk/res/android:name(0x01010003)=\"{name}\" (Raw: \"{name}\")\n{attr}"
    )
    };
    let attr = "            A: http://schemas.android.com/apk/res/android:screenOrientation(0x0101001e)=8\n";
    let launcher = "exact.android.ExactActivity";
    let app = tempfile::tempdir().unwrap();
    let check = |tree: &str, word: Option<&str>| {
        let manifest = word.map_or_else(
            || serde_json::json!({}),
            |word| serde_json::json!({"orientation": word}),
        );
        std::fs::write(app.path().join("app.json"), manifest.to_string()).unwrap();
        crate::activity::verify_orientation(tree, launcher, Some(app.path()))
    };
    let other = activity("org.example.Camera", attr);
    assert!(check(
        &format!("{other}{}", activity(launcher, attr)),
        Some("landscape-secondary")
    )
    .is_ok());
    let absent = format!("{other}{}", activity(launcher, ""));
    assert!(check(&absent, Some("landscape-secondary")).is_err());
    assert!(check(&absent, None).is_ok());
    assert!(check(&activity(launcher, attr), Some("landscape-primary")).is_err());
    assert!(check(&activity(launcher, attr), None).is_err());
}

#[test]
fn open_url_stages_only_outbound_grants_and_refuses_unwired_products() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    fs::create_dir(&app).unwrap();
    let out = tmp.path().join("out");
    let compile = |args: &str| {
        contract::compile(&format!(
            "routes nav:\n  home \"/\":\n    item \"/item\"\n\ncomponent App:\n  derive link = searchParam(top(nav), \"url\")\n  action go:\n    openURL({args})\n  view:\n    button id=\"status\" press=go:\n      text link\n"
        )).unwrap()
    };
    let plan = compile("\"app-settings:\"");
    let stage = |plan: &exact_plan::Plan| stage_android_native_views(plan, &app, &out);
    let reply = compile("\"https://example.com\", \"status\"");
    assert!(stage(&reply).unwrap_err().contains("command.openURL.reply"));
    let manifest = app.join("app.json");
    fs::write(&manifest, r#"{"worlds":{"world":"game"}}"#).unwrap();
    assert!(stage(&plan).unwrap_err().contains("command.openURL"));
    for schemes in [
        r#""sms""#,
        r#"["sms",1]"#,
        r#"["sms","1chat"]"#,
        r#"["sms","é"]"#,
        r#"["sms","bad:"]"#,
    ] {
        let json = format!(r#"{{"open_url":{{"schemes":{schemes}}}}}"#);
        fs::write(&manifest, json).unwrap();
        let error = stage(&plan).unwrap_err();
        assert!(error.contains("open_url.schemes"), "{schemes}: {error}");
        assert!(!out.exists());
    }
    fs::write(&manifest, r#"{"open_url":{"schemes":["editor","sms"]}}"#).unwrap();
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    stage(&hello).unwrap();
    assert!(!out.exists());
    fs::write(
        &manifest,
        r#"{
        "open_url":{"schemes":["Editor","sms","Tool+v2.alpha-beta"]},
        "protocol_handlers":[
            {"protocol":"own+app","url":"/item?url=%s"},
            {"protocol":"archive","url":"/item?url=%s","distribution_only":true}
        ]
    }"#,
    )
    .unwrap();
    stage(&plan).unwrap();
    let grants = fs::read_to_string(out.join("url/OpenUrlGrants.kt")).unwrap();
    assert!(grants.contains("\"editor\"") && grants.contains("\"sms\""));
    assert!(grants.contains("\"tool+v2.alpha-beta\""));
    let xml = fs::read_to_string(out.join("AndroidManifest.xml")).unwrap();
    assert!(grants.contains("\"own+app\"") && !grants.contains("archive"));
    assert!(xml.contains("android:scheme=\"own+app\""));
    assert!(!xml.contains("editor") && !xml.contains("<queries>"));
}

#[test]
fn account_plan_stages_a_browser_session_and_rejects_missing_userinfo() {
    let app = include_str!("../../hybrid/tests/fixtures/account/app.json");
    let source = include_str!("../../hybrid/tests/fixtures/account/app.contract");
    let (dir, plan, _) = compile_app(app, source);
    let root = dir.path().join("app");
    let out = dir.path().join("out");
    stage_android_native_views(&plan, &root, &out).unwrap();
    let calls = std::fs::read_to_string(out.join("calls.kt")).unwrap();
    assert!(calls.contains("exactSignIn") && calls.contains("exactAccount"));
    assert!(calls.contains("resource=https%3A%2F%2Fexample.org%2Fbooks"));
    let provider = std::fs::read_to_string(out.join("Account.kt")).unwrap();
    assert!(provider.contains("invalid_userinfo") && provider.contains("userinfo_unavailable"));
    let mut missing: serde_json::Value = serde_json::from_str(app).unwrap();
    missing["auth"]
        .as_object_mut()
        .unwrap()
        .remove("userInfoEndpoint");
    std::fs::write(root.join("app.json"), missing.to_string()).unwrap();
    let error = stage_android_native_views(&plan, &root, &dir.path().join("bad")).unwrap_err();
    assert!(error.contains("userInfoEndpoint"), "{error}");
}

fn stage_recording(app: &std::path::Path, out: &std::path::Path) {
    let compile = contract::compile_path_for_build(
        &app.join("app.contract"),
        Default::default(),
        Some("android"),
    )
    .unwrap();
    let (plan, _) = compile.compiled.0.unwrap();
    stage_android_native_views(&plan, app, out).unwrap();
}

#[test]
fn recording_level_uses_the_packaged_recorder_and_no_camera() {
    let dir = tempfile::tempdir().unwrap();
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/packages/media/tests/meter");
    let out = dir.path().join("meter");
    stage_recording(&app, &out);
    assert!(out.join("RecordingLevel.kt").is_file());
    assert!(!std::fs::read_to_string(out.join("MediaBindings.kt"))
        .unwrap()
        .contains("pcmTap"));
    let manifest = std::fs::read_to_string(out.join("AndroidManifest.xml")).unwrap();
    assert!(manifest.contains("android.permission.RECORD_AUDIO"));
    assert!(!manifest.contains("android.permission.CAMERA"));

    let voice = dir.path().join("voice");
    std::fs::create_dir(&voice).unwrap();
    std::fs::copy(app.join("app.json"), voice.join("app.json")).unwrap();
    std::fs::write(
        voice.join("app.contract"),
        r#"use startAudioRecording from "@exact/media"
component App:
  action record:
    startAudioRecording()
  view:
    button "Record" press=record
"#,
    )
    .unwrap();
    let plain = dir.path().join("plain");
    stage_recording(&voice, &plain);
    assert!(plain.join("RecordingProvider.kt").is_file());
    assert!(!plain.join("RecordingLevel.kt").exists());
}

#[path = "../../hybrid/tests/jvm/tools.rs"]
mod tools;

#[test]
#[ignore = "requires the Android SDK, Kotlin and Java 17 or newer"]
fn recording_level_through_generated_calls() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixtures = root.join("../../modules/packages/media/tests");
    let host = root.join("../hybrid/app/src/main/java/exact/android");
    let staged = dir.path().join("meter");
    stage_recording(&fixtures.join("meter"), &staged);
    let jdk = tools::Jdk::resolve(&["java"]);
    let sdk = tools::android_jar(36, true);
    let (kotlinc, stdlib) = tools::kotlin(&jdk);
    let classes = dir.path().join("classes");
    let mut compile = kotlinc();
    compile
        .args(["-jvm-target", "17", "-no-stdlib", "-no-reflect", "-cp"])
        .arg(std::env::join_paths([&sdk, &stdlib]).unwrap())
        .arg("-d")
        .arg(&classes)
        .arg(staged)
        .arg(host.join("nativeviews/ExactNativeApi.kt"))
        .arg(host.join("localcalls/ExactLocalCalls.kt"))
        .arg(fixtures.join("android"));
    let mut run = jdk.command("java");
    run.current_dir(dir.path())
        .arg("-cp")
        .arg(std::env::join_paths([&classes, &stdlib, &sdk]).unwrap())
        .arg("exact.android.RecordingTestKt");
    for mut command in [compile, run] {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            tools::diagnostic(&output.stderr)
        );
    }
}
