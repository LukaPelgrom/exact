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
            "host":{"ios":{"associatedDomains":["applinks:example.org"]}},
            "protocol_handlers":[{"protocol":"scan","url":"/open?source=%s"}]}),
    );
    let module = app.path().join("modules/barcode");
    fs::create_dir_all(module.join("ios")).unwrap();
    fs::write(module.join("ios/Barcode.swift"), "// provider").unwrap();
    fs::write(
        module.join("module.contract"),
        "module:\n  async read() -> string\n",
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
    run().unwrap();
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
