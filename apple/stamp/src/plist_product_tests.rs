use super::*;

#[test]
fn product_name_derives_safe_xcode_product_names() {
    assert_eq!(product_name("Notes"), "Notes");
    assert_eq!(product_name("Plant Life"), "Plant Life");
    assert_eq!(product_name("  ..Notes/App:1  "), "NotesApp1");
    assert_eq!(product_name(".. / .."), "Hello");
    assert_eq!(product_name("..."), "Hello");
    assert_eq!(product_name("   "), "Hello");
    assert_eq!(product_name("Assets"), "Assets App");
    assert_eq!(product_name("A\u{00DF}ets"), "A\u{00DF}ets App");
    assert_eq!(product_name("info.plist"), "info.plist App");
    assert_eq!(product_name("Info.pli\u{017F}t"), "Info.pli\u{017F}t App");
    assert_eq!(product_name("Framewor\u{212A}s"), "Framewor\u{212A}s App");
    assert_eq!(
        product_name("Foo.framewor\u{212A}"),
        "Foo.framewor\u{212A} App"
    );
    assert_eq!(product_name("hello.plan"), "hello.plan App");
    assert_eq!(
        product_name("delivery-assets.json"),
        "delivery-assets.json App"
    );
    assert_eq!(
        product_name("embedded.mobileprovision"),
        "embedded.mobileprovision App"
    );
    assert_eq!(product_name("Notes.app"), "Notes.app App");
    assert_eq!(product_name("Cash $USD"), "Cash USD");
    let long = "é".repeat(150);
    let bounded = product_name(&long);
    assert!(bounded.len() <= 240 && bounded.is_char_boundary(bounded.len()));
}

#[test]
fn product_module_name_derives_unicode_xid_swift_module_and_avoids_collisions() {
    assert_eq!(product_module_name("Notes"), "Notes");
    assert_eq!(product_module_name("Plant Life"), "Plant_Life");
    assert_eq!(product_module_name("24x7"), "_4x7");
    assert_eq!(product_module_name("123"), "_23");
    assert_eq!(product_module_name("Café"), "Café");
    assert_eq!(product_module_name("Cafe\u{0301}"), "Café");
    assert_eq!(product_module_name("日"), "日");
    assert_eq!(product_module_name("\u{FF21}pp"), "\u{FF21}pp");
    assert_eq!(product_module_name(""), "ExactApp");
    assert_eq!(product_module_name("!"), "ExactApp");
    assert_eq!(product_module_name("___"), "ExactApp");
    assert_eq!(product_module_name("class"), "classApp");
    assert_eq!(product_module_name("Self"), "SelfApp");
    assert_eq!(product_module_name("UIKit"), "UIKitApp");
    assert_eq!(product_module_name("Foundation"), "FoundationApp");
    assert_eq!(product_module_name("Swift"), "SwiftApp");
    assert_eq!(product_module_name("ExactVectors"), "ExactVectorsApp");
    assert_eq!(product_module_name("_Concurrency"), "_ConcurrencyApp");
    assert_eq!(product_module_name("@Concurrency"), "_ConcurrencyApp");
    assert_eq!(product_module_name("BackgroundTasks"), "BackgroundTasksApp");
    assert_eq!(
        product_module_name("ExactBackgroundAdapter"),
        "ExactBackgroundAdapterApp"
    );
}

/// Swift ignores imports that match the app's own module name.
#[test]
fn every_module_the_apple_host_sources_import_is_reserved() {
    use std::fs;
    use std::path::{Path, PathBuf};

    fn swift_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || matches!(&*name, "tests" | "test" | "fixtures" | "target") {
                continue;
            }
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                swift_files(&entry.path(), out);
            } else if kind.is_file() && name.ends_with(".swift") && !name.ends_with("Tests.swift") {
                out.push(entry.path());
            }
        }
    }

    fn imported_module(line: &str) -> Option<&str> {
        let mut words = line.split_whitespace().skip_while(|word| {
            word.starts_with('@')
                || matches!(
                    *word,
                    "public" | "package" | "internal" | "fileprivate" | "private"
                )
        });
        if words.next()? != "import" {
            return None;
        }
        let path = match words.next()? {
            "class" | "struct" | "enum" | "func" | "protocol" | "typealias" | "var" | "let" => {
                words.next()?
            }
            path => path,
        };
        path.split('.').next()
    }

    assert_eq!(
        imported_module("public import struct ExactModules.CallContext"),
        Some("ExactModules")
    );
    let apple = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    swift_files(apple, &mut files);
    let mut imports: BTreeMap<String, BTreeSet<&Path>> = BTreeMap::new();
    for file in &files {
        let source = fs::read_to_string(file).unwrap();
        for module in source.lines().filter_map(imported_module) {
            imports
                .entry(module.to_owned())
                .or_default()
                .insert(file.strip_prefix(apple).unwrap());
        }
    }
    assert!(imports.contains_key("UIKit") && imports.contains_key("BackgroundTasks"));
    imports.retain(|module, _| product_module_name(module) == *module);
    assert!(imports.is_empty(), "unreserved Swift imports: {imports:?}");
}

#[test]
fn plist_xml_validation_rejects_illegal_xml_scalars_and_keeps_valid_punctuation() {
    assert!(validate_plist_xml_string("short_name", "R&D").is_ok());
    assert!(validate_plist_xml_string("name", "Notes\t1").is_ok());
    let err = validate_plist_xml_string("short_name", "N\u{0001}otes").unwrap_err();
    assert!(err.contains("short_name") && err.contains("U+0001"));
    let nonchar = validate_plist_xml_string("name", "Bad\u{FFFF}").unwrap_err();
    assert!(nonchar.contains("name") && nonchar.contains("U+FFFF"));
}

#[test]
fn manifest_display_name_skips_blank_short_name() {
    let mut manifest = contract::Manifest::default();
    manifest.name = "App Fallback".into();
    manifest.json = serde_json::json!({"short_name": "   ", "name": "Top Display"});
    assert_eq!(manifest_display_entry(&manifest), ("name", "Top Display"));
    assert_eq!(manifest_display_name(&manifest), "Top Display");
    manifest.json = serde_json::json!({"short_name": "Short", "name": "Top Display"});
    assert_eq!(manifest_display_entry(&manifest), ("short_name", "Short"));
    assert_eq!(manifest_display_name(&manifest), "Short");
    manifest.json = serde_json::json!({"app": {"id": "org.example.notes", "name": "Notes"}, "short_name": " ", "name": "N\u{0001}otes"});
    manifest.id = "org.example.notes".into();
    manifest.name = "Notes".into();
    let err =
        options_from_manifest(&manifest, BundleOverrides::default(), "Hello", None).unwrap_err();
    assert_eq!(err.code, "stamp.invalid-manifest");
    assert!(err.message.contains("`name`") && err.message.contains("U+0001"));
    manifest.json["name"] = serde_json::json!("R&D");
    let opts = options_from_manifest(&manifest, BundleOverrides::default(), "Hello", None).unwrap();
    assert!(
        render_info_plist(&opts).contains("<key>CFBundleDisplayName</key><string>R&amp;D</string>")
    );
    // Valid short_name must not mask an XML-illegal app.name serialized to CFBundleName (B3).
    manifest.json = serde_json::json!({
        "app": {"id": "org.example.notes", "name": "N\u{0001}otes"},
        "short_name": "Notes"
    });
    manifest.name = "N\u{0001}otes".into();
    let bad_native =
        options_from_manifest(&manifest, BundleOverrides::default(), "Hello", None).unwrap_err();
    assert_eq!(bad_native.code, "stamp.invalid-manifest");
    assert!(bad_native.message.contains("`app.name`") && bad_native.message.contains("U+0001"));
}

fn ios_options(ios: Value) -> Result<PlistOptions, StampError> {
    PlistOptions::minimal("org.example.music", "Music").with_manifest(&contract::Manifest {
        json: serde_json::json!({"host": {"ios": ios}}),
        ..Default::default()
    })
}

#[test]
fn seeded_manifest_checks_device_families_and_local_network_text() {
    use serde_json::json;

    assert_eq!(ios_options(json!({})).unwrap().device_family, [1, 2]);
    for (family, id) in [("iphone", 1), ("ipad", 2)] {
        let opts = ios_options(json!({"deviceFamily": [family]})).unwrap();
        assert_eq!(opts.device_family, [id]);
    }
    let bad = ios_options(json!({"deviceFamily": ["phone"]})).unwrap_err();
    assert!(bad.message.contains("host.ios.deviceFamily"));
    let bad = ios_options(json!({"localNetworking": "Bad\u{1}"})).unwrap_err();
    assert!(bad.message.contains("host.ios.localNetworking") && bad.message.contains("U+0001"));
}

#[test]
fn seeded_local_network_description_preserves_explicit_transport_settings() {
    use serde_json::json;

    let render = |ats| {
        let opts = ios_options(json!({
            "localNetworking": "Sync music & photos.",
            "appTransportSecurity": ats
        }))
        .unwrap();
        let xml = render_info_plist(&opts);
        assert!(xml.contains(
            "<key>NSLocalNetworkUsageDescription</key><string>Sync music &amp; photos.</string>"
        ));
        xml
    };
    assert!(render(json!({})).contains("<key>NSAllowsLocalNetworking</key><true/>"));
    assert!(!render(json!({"allowsLocalNetworking": false})).contains("NSAppTransportSecurity"));
    for ats in [
        json!({"allowsArbitraryLoads": true}),
        json!({"allowsArbitraryLoads": true, "allowsLocalNetworking": true}),
    ] {
        let xml = render(ats);
        assert!(xml.contains("<key>NSAllowsArbitraryLoads</key><true/>"));
        assert!(!xml.contains("NSAllowsLocalNetworking"), "{xml}");
    }
}

#[test]
fn plist_minimal_keeps_prebuilt_defaults_and_renders_parameterized_scene_delegate() {
    let mut opts = PlistOptions::minimal("org.example.plant-life", "Plant Life");
    assert_eq!(opts.bundle_name, "Plant Life");
    assert_eq!(opts.executable_name, "Hello");
    assert_eq!(opts.module_name, "ExactHello");

    let default_xml = render_info_plist(&opts);
    assert!(default_xml.contains("<key>CFBundleExecutable</key><string>Hello</string>"));
    assert!(default_xml
        .contains("<key>UISceneDelegateClassName</key><string>ExactHello.SceneDelegate</string>"));

    opts.executable_name = product_name(&opts.bundle_name);
    opts.module_name = product_module_name(&opts.executable_name);
    opts.display_name = Some("R&D".into());
    let xml = render_info_plist(&opts);
    assert!(xml.contains("<key>CFBundleExecutable</key><string>Plant Life</string>"));
    assert!(xml.contains("<key>CFBundleName</key><string>Plant Life</string>"));
    assert!(xml.contains("<key>CFBundleDisplayName</key><string>R&amp;D</string>"));
    assert!(xml
        .contains("<key>UISceneDelegateClassName</key><string>Plant_Life.SceneDelegate</string>"));
}

#[test]
fn manifest_background_tasks_derive_physical_slots_and_leave_plain_apps_unchanged() {
    let empty = contract::Manifest::default();
    let plain = PlistOptions::minimal("com.example.dash", "Dash")
        .with_background_tasks(&empty)
        .unwrap();
    let plain_xml = render_info_plist(&plain);
    assert!(!plain_xml.contains("UIBackgroundModes"));
    assert!(!plain_xml.contains("BGTaskSchedulerPermittedIdentifiers"));

    let mut manifest = contract::Manifest::default();
    manifest.json = serde_json::json!({
        "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" },
            { "id": "weather", "kind": "refresh", "handler": "refreshWeather" },
            { "id": "index", "kind": "processing", "handler": "rebuildIndex", "constraints": { "network": "any" } },
            { "id": "outbox", "kind": "processing", "handler": "drainOutbox", "constraints": { "network": "connected" } },
            { "id": "vacuum", "kind": "processing", "handler": "vacuumDb", "constraints": { "network": "any", "ios": { "requiresExternalPower": true } } },
            { "id": "backup", "kind": "processing", "handler": "backupMedia", "constraints": { "network": "unmetered", "ios": { "requiresExternalPower": true } } }
        ]
    });
    let specs = background_tasks_from_manifest("com.example.dash", &manifest).unwrap();
    assert_eq!(specs.len(), 6);
    assert_eq!(
        specs
            .iter()
            .find(|s| s.id == "vehicle")
            .unwrap()
            .slot_identifier,
        "com.example.dash.refresh"
    );
    assert_eq!(
        specs
            .iter()
            .find(|s| s.id == "weather")
            .unwrap()
            .slot_identifier,
        "com.example.dash.refresh"
    );

    let wired = PlistOptions::minimal("com.example.dash", "Dash")
        .with_background_tasks(&manifest)
        .unwrap();
    let xml = render_info_plist(&wired);
    assert!(xml.contains(
        "<key>UIBackgroundModes</key><array><string>fetch</string><string>processing</string></array>"
    ));
    assert!(xml.contains(
        "<key>BGTaskSchedulerPermittedIdentifiers</key><array>\
         <string>com.example.dash.processing</string>\
         <string>com.example.dash.processing.network</string>\
         <string>com.example.dash.processing.network-power</string>\
         <string>com.example.dash.processing.power</string>\
         <string>com.example.dash.refresh</string>\
         </array>"
    ));

    for bad in [
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "a" },
            { "id": "vehicle", "kind": "refresh", "handler": "b" }
        ]}),
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "refresh" }
        ]}),
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "1bad" }
        ]}),
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "run", "constraints": { "ios": { "requiresExternalPower": true } } }
        ]}),
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "run", "unknown": 1 }
        ]}),
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "run", "constraints": null }
        ]}),
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "processing", "handler": "run", "constraints": { "ios": { "requiresExternalPower": null } } }
        ]}),
        serde_json::json!({ "background_tasks": [
            { "id": "vehicle", "kind": "processing", "handler": "run", "constraints": { "android": { "charging": "yes" } } }
        ]}),
    ] {
        let mut m = contract::Manifest::default();
        m.json = bad;
        assert!(PlistOptions::minimal("com.example.dash", "Dash")
            .with_background_tasks(&m)
            .is_err());
    }
}
