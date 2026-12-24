use super::admission::{executable, universal};
use super::*;

#[test]
fn seeded_module_link_publishes_signing_inputs_with_the_binary_and_ipa() {
    use exact_apple_stamp::stamp::{assemble, Tools};
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"com.example.scan","name":"Scan"},"packages":["local/barcode"],
            "grants":["signin.apple"],
            "host":{"ios":{"associatedDomains":["applinks:example.org"]}},
            "protocol_handlers":[{"protocol":"scan","url":"/open?source=%s"}]}),
    );
    let module = app.path().join("modules/barcode");
    fs::create_dir_all(module.join("ios")).unwrap();
    fs::write(module.join("ios/Barcode.swift"), "// provider").unwrap();
    fs::write(
        module.join("module.contract"),
        "module:\n  requires signin.apple\n  async read() -> string\n",
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"use read from "local/barcode"
component App:
  mutation answer as shape string
  action start:
    send answer = read()
  view:
    button "Start" press=start
"#,
    )
    .unwrap();
    let path = app.path().join("app.json");
    let original = fs::read(&path).unwrap();
    let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
    for (modes, supported) in [
        (serde_json::json!(["audio", "voip"]), false),
        (serde_json::json!(["audio"]), true),
    ] {
        manifest["host"]["ios"]["backgroundModes"] = modes;
        fs::write(&path, manifest.to_string()).unwrap();
        for sdk in [SdkTarget::Simulator, SdkTarget::Device] {
            let plan = classify_template(app.path(), sdk, &HostPackManifest::default_for(sdk));
            assert!(!plan.stampable);
            assert_eq!(plan.module_link, supported, "{plan:?}");
        }
    }
    fs::write(&path, original).unwrap();
    build_host_pack(pack.path(), SdkTarget::Device, COMMIT_A, "core");
    let req = StampRequest {
        app_dir: app.path(),
        out_dir: out.path(),
        host_pack_dir: pack.path(),
        sdk: SdkTarget::Device,
        host_target: Target::MacArm64,
        host_env: HostEnvironment::default(),
        expected_commit: Some(COMMIT_A),
        allow_unpinned_host_pack: false,
        bundle_id_override: Some("org.example.override"),
        version_override: None,
        build_number_override: None,
        part_pin: None,
    };
    assert_eq!(stamp(&req, |_| {}).unwrap_err().code, "stamp.not-stampable");
    let run = || {
        assemble(
            &req,
            |_| {},
            Tools {
                link: Some(&|input| {
                    assert_eq!(input.plan.modules.len(), 1);
                    assert!(!input.bundle.join("Hello").exists());
                    fs::write(input.bundle.join(&input.plist.executable_name), b"linked").unwrap();
                    fs::write(input.bundle.join("ExactModules.json"), b"receipt").unwrap();
                    for name in ["Z", "A"] {
                        fs::create_dir_all(
                            input.bundle.join(format!("Frameworks/{name}.framework")),
                        )
                        .unwrap();
                    }
                    Ok(())
                }),
                prepare_signer: None,
                archive: Some(&|bundle, dest| {
                    assert_eq!(
                        fs::read(bundle.join("vectors.bin")).unwrap(),
                        0u32.to_le_bytes()
                    );
                    assert!(bundle.join("exact-cohort.json").exists());
                    fs::write(dest, fs::read(bundle.join("ExactModules.json")).unwrap()).unwrap();
                    Ok(())
                }),
            },
        )
    };
    let result = run().unwrap();
    assert_eq!(
        result.cohort.executable_sha256,
        format!("{:x}", Sha256::digest(b"linked"))
    );
    assert!(!result.classification.stampable);
    let group = "$(AppIdentifierPrefix)org.example.override";
    let xml = fs::read_to_string(result.entitlements_path).unwrap();
    assert!(
        xml.contains(
            "<key>com.apple.developer.applesignin</key><array><string>Default</string></array>"
        ),
        "{xml}"
    );
    assert!(
        xml.contains("keychain-access-groups") && xml.contains(group),
        "{xml}"
    );
    let product: serde_json::Value =
        serde_json::from_slice(&fs::read(result.product_path).unwrap()).unwrap();
    assert_eq!(product["signed"], false);
    assert_eq!(
        product["signing_inputs"],
        serde_json::json!({
            "entitlements": {
                "get-task-allow": true,
                "com.apple.developer.associated-domains": ["applinks:example.org"],
                "com.apple.developer.applesignin": ["Default"],
                "application-identifier": group,
                "com.apple.developer.team-identifier": "$(TeamIdentifier)",
                "keychain-access-groups": [group]
            },
            "nested_code": ["Frameworks/A.framework", "Frameworks/Z.framework"]
        })
    );
    fs::write(result.product.bundle.join("Frameworks/unlisted.dylib"), b"").unwrap();
    assert_eq!(
        exact_apple_stamp::stamp::nested_code(&result.product.bundle)
            .unwrap_err()
            .code,
        "stamp.unexpected-code"
    );
    let path = result.product.ipa.unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"receipt");
    fs::write(
        module.join("module.contract"),
        "module:\n  async read() -> string\n",
    )
    .unwrap();
    let plain = run().unwrap();
    assert!(!plain.classification.entitlements.contains("applesignin"));
    fs::create_dir(app.path().join("worlds")).unwrap();
    assert!(run().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"receipt");
}

#[test]
fn seeded_account_origin_and_hello_request_only_their_own_groups() {
    let manifest = HostPackManifest::default_for(SdkTarget::Device);
    for (app, keychain) in [("hello", false), ("notes/release", true)] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps")
            .join(app);
        let classified = classify(&ClassifyRequest {
            app_dir: &root,
            sdk: SdkTarget::Device,
            overrides: Default::default(),
            host_target: Target::LinuxX64,
            host_env: HostEnvironment::default(),
            development_host: Some(DevelopmentHost {
                manifest: &manifest,
                part_pin: None,
            }),
        })
        .unwrap();
        let xml = classified.entitlements;
        assert!(xml.contains("<key>get-task-allow</key>"));
        assert_eq!(
            xml.contains("<key>keychain-access-groups</key>"),
            keychain,
            "{app}: {xml}"
        );
        assert_eq!(
            xml.contains("$(AppIdentifierPrefix)com.exact.notebookauth"),
            keychain,
            "{app}: {xml}"
        );
        assert_eq!(xml.matches("<key>").count(), 1 + usize::from(keychain));
    }
}

fn development_plan(
    app: &Path,
    sdk: SdkTarget,
    manifest: serde_json::Value,
) -> exact_apple_stamp::classify::PlanClassification {
    write_hello_app(app, manifest);
    classify(&ClassifyRequest {
        app_dir: app,
        sdk,
        overrides: Default::default(),
        host_target: Target::MacArm64,
        host_env: HostEnvironment::default(),
        development_host: Some(DevelopmentHost {
            manifest: &HostPackManifest::default_for(sdk),
            part_pin: None,
        }),
    })
    .unwrap()
}

#[test]
fn seeded_protocol_handler_selects_a_link_without_a_provider_or_clipboard() {
    let app = TempDir::new().unwrap();
    for sdk in [SdkTarget::Device, SdkTarget::Simulator] {
        for (scheme, distribution_only, link) in [
            ("diary", false, true),
            ("diary", true, false),
            ("https", false, false),
        ] {
            let plan = development_plan(
                app.path(),
                sdk,
                serde_json::json!({
                    "app": {"id": "org.example.diary", "name": "Diary"},
                    "protocol_handlers": [{
                        "protocol": scheme,
                        "url": "/open?source=%s",
                        "distribution_only": distribution_only
                    }]
                }),
            );
            assert_eq!(
                (plan.stampable, plan.module_link),
                (false, link),
                "{plan:?}"
            );
        }
    }
}

#[test]
fn seeded_associated_domains_require_a_simulator_link_even_without_keychain() {
    let app = TempDir::new().unwrap();
    let domain = "applinks:example.org";
    for (value, link) in [
        (serde_json::json!([domain]), true),
        (serde_json::json!([]), false),
        (serde_json::json!(false), false),
        (serde_json::json!(true), false),
    ] {
        let plan = development_plan(
            app.path(),
            SdkTarget::Simulator,
            serde_json::json!({"app":{"id":"org.example.test","name":"Test"},
                "host":{"ios":{"associatedDomains":value}}}),
        );
        assert_eq!(plan.entitlements.contains(domain), link);
        assert_eq!(
            (plan.stampable, plan.module_link),
            (!link, link),
            "{plan:?}"
        );
        if link {
            assert!(plan
                .native_reasons
                .iter()
                .any(|r| r.detail.contains("associatedDomains")));
        }
    }
}

fn with_template(sdk: SdkTarget, check: impl FnOnce(&StampRequest<'_>, HostPackManifest)) {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello");
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    let manifest = build_host_pack(pack.path(), sdk, COMMIT_A, "core");
    let req = StampRequest {
        app_dir: &app,
        out_dir: out.path(),
        host_pack_dir: pack.path(),
        sdk,
        host_target: Target::LinuxX64,
        host_env: HostEnvironment::default(),
        expected_commit: Some(COMMIT_A),
        allow_unpinned_host_pack: false,
        bundle_id_override: None,
        version_override: None,
        build_number_override: None,
        part_pin: None,
    };
    check(&req, manifest);
}

fn replace_host(req: &StampRequest<'_>, m: &mut HostPackManifest, bytes: &[u8]) {
    let host = &mut m.hosts[0];
    let dir = req.host_pack_dir.join(&host.bundle_dir);
    fs::write(dir.join(&host.executable_name), bytes).unwrap();
    host.executable_sha256 = format!("{:x}", Sha256::digest(bytes));
    host.host_bytes = bytes.len() as u64;
    fs::write(
        req.host_pack_dir.join(HOST_MANIFEST_REL_PATH),
        serde_json::to_vec(m).unwrap(),
    )
    .unwrap();
}

#[test]
fn seeded_device_vector_reader_gets_a_record_count_even_for_hello() {
    with_template(SdkTarget::Device, |req, mut manifest| {
        manifest.hosts[0].svg_vectors = true;
        fs::write(
            req.host_pack_dir.join(HOST_MANIFEST_REL_PATH),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let hello = stamp(req, |_| {}).unwrap();
        assert_eq!(
            fs::read(hello.bundle_path.join("vectors.bin")).unwrap(),
            0u32.to_le_bytes()
        );
    });
}

#[test]
fn seeded_device_template_cannot_carry_a_signature_without_a_resource_seal() {
    with_template(SdkTarget::Device, |req, mut m| {
        replace_host(req, &mut m, &executable(req.sdk, &["__text"], true));
        let err = stamp(req, |_| {}).unwrap_err();
        assert!(err.message.contains("unsigned"), "{err}");
        assert!(!req.out_dir.join("Hello.app").exists());
    });
}

#[test]
fn seeded_simulator_template_must_leave_both_entitlement_sections_to_the_app() {
    with_template(SdkTarget::Simulator, |req, mut m| {
        let plain = stamp(req, |_| {}).unwrap();
        let original = fs::read(&plain.executable_path).unwrap();
        for sections in [
            &["__text", "__entitlements", "__ents_der"][..],
            &["__entitlements"],
            &["__ents_der"],
        ] {
            replace_host(req, &mut m, &executable(req.sdk, sections, false));
            let err = stamp(req, |_| {}).unwrap_err();
            assert!(
                err.message.contains("without embedded entitlements"),
                "{err}"
            );
            assert_eq!(fs::read(&plain.executable_path).unwrap(), original);
        }

        let mut clean = m.hosts[0].clone();
        clean.id = "plain".into();
        clean.bundle_dir = "apple/plain/Hello.app".into();
        clean.executable_sha256 = plain.cohort.executable_sha256;
        clean.host_bytes = original.len() as u64;
        let dir = req.host_pack_dir.join(&clean.bundle_dir);
        fs::create_dir_all(&dir).unwrap();
        fs::copy(plain.executable_path, dir.join("Hello")).unwrap();
        m.hosts.push(clean);
        replace_host(req, &mut m, &executable(req.sdk, &["__ents_der"], false));
        let result = stamp(req, |_| {}).unwrap();
        assert_eq!(result.cohort.host_id, "plain");
        assert_eq!(result.classification.host.unwrap().host_id, "plain");
        assert_eq!(fs::read(result.executable_path).unwrap(), original);

        let preferred = universal(original.clone(), &original, false, false);
        replace_host(req, &mut m, &preferred);
        let result = stamp(req, |_| {}).unwrap();
        assert_eq!(result.cohort.host_id, "dev-sim");
        assert_eq!(fs::read(result.executable_path).unwrap(), preferred);
    });
}

#[test]
fn seeded_stamping_uses_the_executable_checked_before_compilation() {
    with_template(SdkTarget::Simulator, |req, m| {
        let host = &m.hosts[0];
        let path = req
            .host_pack_dir
            .join(&host.bundle_dir)
            .join(&host.executable_name);
        let result = stamp(req, |event| {
            if event.step == "verify-host" && event.phase == StepPhase::Done {
                fs::write(&path, executable(req.sdk, &["__entitlements"], false)).unwrap();
            }
        })
        .unwrap();
        let bytes = fs::read(result.executable_path).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            host.executable_sha256
        );
    });
}

#[test]
fn seeded_malformed_load_commands_do_not_hide_a_device_signature() {
    with_template(SdkTarget::Device, |req, mut m| {
        let mut bytes = executable(req.sdk, &["__text"], true);
        bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
        replace_host(req, &mut m, &bytes);
        assert_eq!(
            stamp(req, |_| {}).unwrap_err().code,
            "stamp.invalid-template"
        );
        bytes[36..40].copy_from_slice(&u32::MAX.to_le_bytes());
        replace_host(req, &mut m, &bytes);
        assert_eq!(
            stamp(req, |_| {}).unwrap_err().code,
            "stamp.invalid-template"
        );
    });
}

#[test]
fn seeded_universal_host_requires_a_clean_executable_in_every_slice() {
    with_template(SdkTarget::Simulator, |req, mut m| {
        let arm = executable(req.sdk, &["__text"], false);
        for wide in [false, true] {
            for little in [false, true] {
                let bytes = universal(arm.clone(), &arm, wide, little);
                replace_host(req, &mut m, &bytes);
                let result = stamp(req, |_| {}).unwrap();
                assert_eq!(fs::read(result.executable_path).unwrap(), bytes);
            }
        }
        let mut intel = arm.clone();
        intel[4..8].copy_from_slice(&0x0100_0007u32.to_le_bytes());
        let mut no_arm = universal(intel.clone(), &arm, false, false);
        no_arm[4..8].copy_from_slice(&1u32.to_be_bytes());
        let mut truncated = universal(intel.clone(), &arm, true, false);
        truncated.pop();
        for invalid in [
            intel,
            no_arm,
            truncated,
            universal(executable(req.sdk, &[], true), &arm, false, false),
            universal(
                executable(req.sdk, &["__ents_der"], false),
                &arm,
                true,
                false,
            ),
            universal(
                arm.clone(),
                &executable(req.sdk, &["__entitlements"], false),
                false,
                true,
            ),
        ] {
            replace_host(req, &mut m, &invalid);
            assert_eq!(
                stamp(req, |_| {}).unwrap_err().code,
                "stamp.invalid-template"
            );
        }
    });
}

// These rows cover each rule. The CLI suite checks every row.
const ROWS: &[&str] = &[
    "clean",
    "granted",
    "plist_code",
    "disguised",
    "signed",
    "empty",
    "script",
    "execute",
    "symlink",
    "resources_file",
    "empty_resources",
    "resource_collision",
    "resource_case",
    "resource_plan",
    "resource_nested",
    "resources",
    "swift",
    "fw_png",
    "fw_empty",
    "info_dir",
    "main_entitlements",
    "main_der_intel",
    "main_signed_intel",
    "main_dylib",
    "wrong_platform",
    "bundle_case",
    "parent_case",
    "ledger_missing",
    "ledger_digest",
    "stale_digest",
    "shared_digest",
    "double_separator",
    "exe_resources",
    "single_separator",
    "exe_nfc",
    "exe_overlay",
    "todhri",
    "exe_nfd",
    "leaf_limit",
    "leaf_over",
    "leaf_nfd_limit",
    "leaf_nfd_over",
    "leaf_nfc_limit",
    "parent_limit",
    "parent_nfd_limit",
    "parent_nfd_over",
    "parent_nfc_limit",
    "resource_nfd_limit",
    "resource_nfc_limit",
    "mixed_exclusions",
    #[cfg(target_os = "macos")]
    "angstrom",
    #[cfg(target_os = "macos")]
    "long_nfd",
    #[cfg(target_os = "macos")]
    "ring",
    #[cfg(target_os = "macos")]
    "parent_ring",
    #[cfg(target_os = "macos")]
    "resource_ring",
    "ledger_shared",
    "ledger_case",
    "ledger_nfc",
    "spare_ledger_case",
    "spare_ledger_nfc",
    "ledger_escape",
    "ledger_directory",
    "slash",
    "slashdot",
    "sidecar_signed_intel",
    "sidecar_library",
    "dotbundle",
    "sidecar_mode",
    "sidecar_signed",
    "sibling",
    "overlap",
    "nohosts",
    "emptyhosts",
];

#[test]
fn seeded_template_refuses_unlisted_code_before_publication() {
    assert_eq!(admission::check(|name| ROWS.contains(&name)), ROWS.len());
}
