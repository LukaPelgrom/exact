use super::*;
use ring::signature::{Ed25519KeyPair, KeyPair};

#[test]
fn signed_local_updates_check_the_linked_provider_and_restore_the_last_good_plan() {
    use super::signed::{blob, boot, Fixture, NOW, SCHEMA};
    use exact_delivery::{ActiveRelease, Error};
    use exact_module_schema::{local, Target};
    use std::io::Read;

    let mut fixture = Fixture::new();
    let source = root().join("apps/frame");
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path();
    let module = Path::new("modules/camera");
    fs::create_dir_all(app.join(module).join("ios")).unwrap();
    for item in [
        "app.json",
        "modules/camera/module.contract",
        "modules/camera/ios/Camera.swift",
        "modules/camera/ios/Capture.swift",
        "modules/camera/ios/Sample.swift",
        "modules/camera/ios/Viewfinder.swift",
    ] {
        fs::copy(source.join(item), app.join(item)).unwrap();
    }
    let original = fs::read_to_string(source.join("app.contract")).unwrap();
    let compile = |color: &str| {
        fs::write(app.join("app.contract"), original.replace("#FF582D", color)).unwrap();
        let plan = contract::compile_path(&app.join("app.contract")).unwrap();
        let receipt = local::inspect(app, &plan, Target::Ios).unwrap();
        (plan, receipt)
    };
    let (plan, linked) = compile("#FF582D");
    let packages = native_views::local::ios(&plan, app).unwrap();
    let config = bootstrap(&signed_root());
    let mut forged = config.clone();
    forged["linked_capabilities"] = serde_json::json!(["exact.module.v1.injected"]);
    fs::write(app.join("delivery.json"), forged.to_string()).unwrap();
    let err = prepare(app, &mut String::new(), &mut vec![], &packages).unwrap_err();
    assert!(err
        .to_string()
        .contains("cannot grant native module capabilities"));
    fs::write(app.join("delivery.json"), config.to_string()).unwrap();
    let bytes = prepare(app, &mut String::new(), &mut vec![], &packages)
        .unwrap()
        .unwrap();
    let cfg: exact_delivery::DeliveryBootstrap = serde_json::from_slice(&bytes).unwrap();
    fixture.envelope.target = cfg.target;
    fixture.envelope.plan_format = exact_plan::FORMAT_VERSION;
    fixture.envelope.linked_capabilities = cfg.linked_capabilities;
    assert_eq!(
        fixture.envelope.linked_capabilities,
        linked.delivery_capabilities()
    );
    assert!(!fixture.envelope.linked_capabilities.is_empty());
    let mut store = fixture.open();
    let update = |sequence, color| {
        let (plan, receipt) = compile(color);
        let bytes = plan.encode();
        let mut manifest = fixture.manifest(&[("hello.plan", &bytes)]);
        manifest.linked_capabilities = receipt.delivery_capabilities();
        (fixture.signed(sequence, &manifest), bytes)
    };
    let install = |store: &mut exact_delivery::Delivery, seq, color| {
        let (signed, bytes) = update(seq, color);
        let id = store.stage_update(signed.input(), SCHEMA).unwrap();
        store
            .stage_blob(id, blob(&bytes).sha256, &bytes[..])
            .unwrap();
        store.activate_at(id, SCHEMA, || Some(NOW)).unwrap();
        (id, bytes)
    };
    let (healthy, bytes) = install(&mut store, 1, "#010203");
    let attempt = boot(&mut store, healthy);
    store.mark_first_pixel(attempt, 1).unwrap();
    store.mark_healthy(attempt, 30_001).unwrap();
    let (bad, _) = install(&mut store, 2, "#A0B0C0");
    let attempt = boot(&mut store, bad);
    store.mark_first_pixel(attempt, 1).unwrap();
    let restored = store
        .report_unhealthy(attempt, "regression", SCHEMA, 2)
        .unwrap();
    assert_eq!(restored, ActiveRelease::Staged(healthy));
    fs::write(app.join(module).join("ios/Sample.swift"), "// new provider").unwrap();
    let (changed, _) = update(3, "#112233");
    assert!(matches!(
        store.stage_update(changed.input(), SCHEMA),
        Err(Error::Envelope(_))
    ));
    let mut store = fixture.restart(store);
    assert_eq!(store.select_launch().unwrap(), restored);
    let mut saved = vec![];
    store
        .open_generation(restored)
        .unwrap()
        .open_asset("hello.plan")
        .unwrap()
        .read_to_end(&mut saved)
        .unwrap();
    assert_eq!(saved, bytes);
    assert_ne!(saved, plan.encode());
}

#[test]
fn signed_map_update_requires_the_linked_mapkit_view() {
    use super::signed::{Fixture, SCHEMA};
    use exact_delivery::{DeliveryBootstrap, Error};
    use exact_module_schema::{local, Target};

    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let source = root().join("modules/packages/maps/tests/places");
    for file in ["app.contract", "app.json"] {
        fs::copy(source.join(file), app.join(file)).unwrap();
    }
    fs::write(
        app.join("delivery.json"),
        bootstrap(&signed_root()).to_string(),
    )
    .unwrap();
    let map = contract::compile_path(&app.join("app.contract")).unwrap();
    let plain = contract::compile("component App:\n  view:\n    text \"Places\"\n").unwrap();
    let candidate = local::inspect(app, &map, Target::Ios).unwrap();
    let mut fixture = Fixture::new();
    fixture.envelope.plan_format = exact_plan::FORMAT_VERSION;
    let mut manifest = fixture.manifest(&[("hello.plan", &map.encode())]);
    manifest.linked_capabilities = candidate.delivery_capabilities();
    let update = fixture.signed(1, &manifest);
    for (plan, linked) in [(&plain, false), (&map, true)] {
        let packages = native_views::local::ios(plan, app).unwrap();
        let bytes = prepare(app, &mut String::new(), &mut vec![], &packages)
            .unwrap()
            .unwrap();
        let cfg: DeliveryBootstrap = serde_json::from_slice(&bytes).unwrap();
        fixture.envelope.linked_capabilities = cfg.linked_capabilities;
        let result = fixture.open().stage_update(update.input(), SCHEMA);
        if linked {
            result.unwrap();
            assert_eq!(
                fixture.envelope.linked_capabilities,
                manifest.linked_capabilities
            );
        } else {
            assert!(matches!(result, Err(Error::Envelope(_))), "{result:?}");
        }
    }
    let view = candidate.surface.entries.first().unwrap();
    assert_eq!(view.package_id, local::MAPS);
    assert_eq!(view.symbol_name, "Map");
    assert!(candidate.implementations.contains_key(local::MAPS));
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A self-signed root for `app.exact.apple`/`prod`, valid for the next 90 days.
fn signed_root() -> String {
    let key = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
    let public = key.public_key().as_ref();
    let entry = format!("{} {}", hex(&Sha256::digest(public)), hex(public));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let payload = format!(
        "exact-trust-v1:root\ndomain app.exact.apple\nchannel prod\nversion 1\n\
         issued_at {}\nexpires_at {}\nfreshness automated:86400\n\
         max_targets_validity 86400\nroot_threshold 1\nroot_keys 1\n{entry}\n\
         targets_threshold 1\ntargets_keys 1\n{entry}\ntimestamp_threshold 1\n\
         timestamp_keys 1\n{entry}",
        now - 60,
        now + 86_400 * 90
    );
    let sig = key.sign(payload.as_bytes());
    let key_id = hex(&Sha256::digest(public));
    format!("{payload}\n---\nsig {key_id} {}\n", hex(sig.as_ref()))
}

fn bootstrap(root_text: &str) -> serde_json::Value {
    serde_json::json!({
        "domain": "app.exact.apple",
        "channel": "prod",
        "origin": "https://updates.exact.example/app/metadata.json",
        "root_version": 1,
        "root_text": root_text,
        "target": "ios-arm64",
        "runtime_abi": 1,
        "plan_format": 1,
        "schema_version": 1
    })
}

#[test]
fn mac_builds_record_their_host_features_and_authors_cannot() {
    use exact_delivery::{DeliveryBootstrap, MAC_HOST, MAC_PLAN};
    let mut config = bootstrap(&signed_root());
    config["linked_capabilities"] = serde_json::json!(["host.macos.v1.tooltips"]);
    let err = record_mac_host(config.to_string().as_bytes(), [], b"plan").unwrap_err();
    assert!(
        err.to_string().contains("cannot declare host.macos"),
        "{err}"
    );

    config["linked_capabilities"] = serde_json::json!(["scanner"]);
    let bytes = record_mac_host(
        config.to_string().as_bytes(),
        ["field", "tooltips"],
        b"plan",
    )
    .unwrap();
    let (cfg, _) = DeliveryBootstrap::parse_and_validate(&bytes).unwrap();
    let plan = format!("{MAC_PLAN}{}", hex(&Sha256::digest(b"plan")));
    let expected = [
        "scanner",
        MAC_HOST,
        "host.macos.v1.field",
        "host.macos.v1.tooltips",
        &plan,
    ];
    assert_eq!(cfg.linked_capabilities, expected.map(String::from).into());

    // The bootstrap limit applies to the generated file.
    let many: Vec<_> = (0..2_000).map(|i| format!("feature_{i:04}")).collect();
    let names = many.iter().map(String::as_str);
    let err = record_mac_host(config.to_string().as_bytes(), names, b"plan").unwrap_err();
    assert!(err.to_string().contains("exceeds"), "{err}");
}

#[test]
fn prepare_selects_delivery_only_for_a_valid_signed_bootstrap() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut header, mut sources) = (String::new(), Vec::new());
    let packages = native_views::local::Packages::default();
    assert!(prepare(tmp.path(), &mut header, &mut sources, &packages)
        .unwrap()
        .is_none());
    assert!(header.is_empty() && sources.is_empty());

    // Only the signature differs from a valid bootstrap, so the refusal is the signature's.
    let root = signed_root();
    let sig = root.rfind(' ').unwrap() + 1;
    let flipped = if &root[sig..sig + 1] == "0" { "1" } else { "0" };
    let forged = format!("{}{flipped}{}", &root[..sig], &root[sig + 1..]);
    let path = tmp.path().join("delivery.json");
    fs::write(&path, bootstrap(&forged).to_string()).unwrap();
    let err = prepare(tmp.path(), &mut header, &mut sources, &packages).unwrap_err();
    assert!(
        err.to_string().contains("InsufficientSignatures"),
        "a forged root must be refused by its signature, got: {err}"
    );
    assert!(header.is_empty() && sources.is_empty());

    fs::write(&path, bootstrap(&root).to_string()).unwrap();
    let canonical = prepare(tmp.path(), &mut header, &mut sources, &packages)
        .unwrap()
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&canonical).unwrap();
    assert_eq!(parsed["origin"], bootstrap(&root)["origin"]);
    assert_eq!(header, C_HEADER);
    assert!(header.contains("exact_delivery_crash_marker_retain"));
    assert!(sources[0].ends_with("apple/delivery/swift/DeliveryHost.swift"));
}

#[test]
fn staging_refuses_an_optional_asset_it_cannot_remove() {
    for name in ["app.ibc", "launch.exls"] {
        let bundle = tempfile::tempdir().unwrap();
        let path = bundle.path().join(name);
        let stage = || stage_bundle_assets(bundle.path(), None, None, b"plan", None);
        fs::write(&path, b"stale").unwrap();
        stage().unwrap();
        assert!(!path.exists());
        fs::create_dir(&path).unwrap();
        assert!(stage().unwrap_err().to_string().contains(name));
    }
}

#[test]
fn bundle_records_the_plan_digest_only_for_delivery_apps() {
    let tmp = tempfile::tempdir().unwrap();
    write_bundle(tmp.path(), None, None, b"plan", None, None).unwrap();
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);

    write_bundle(tmp.path(), Some(b"{}"), None, b"plan", None, None).unwrap();
    let assets: BTreeMap<String, exact_delivery::Blob> =
        serde_json::from_slice(&fs::read(tmp.path().join("delivery-assets.json")).unwrap())
            .unwrap();
    assert_eq!(assets.keys().collect::<Vec<_>>(), ["hello.plan"]);
    let plan = assets["hello.plan"];
    assert_eq!(plan.bytes, 4);
    assert_eq!(plan.sha256, <[u8; 32]>::from(Sha256::digest(b"plan")));
    assert_eq!(fs::read(tmp.path().join("delivery.json")).unwrap(), b"{}");

    // When an app bundles `app.ibc` and `launch.exls`, delivery-assets.json records all digests atomically.
    let with_ibc = tempfile::tempdir().unwrap();
    write_bundle(
        with_ibc.path(),
        Some(b"{}"),
        None,
        b"plan",
        Some(b"IBC2-payload"),
        Some(b"EXLS-bytes"),
    )
    .unwrap();
    let assets: BTreeMap<String, exact_delivery::Blob> =
        serde_json::from_slice(&fs::read(with_ibc.path().join("delivery-assets.json")).unwrap())
            .unwrap();
    assert_eq!(
        assets.keys().collect::<Vec<_>>(),
        ["app.ibc", "hello.plan", "launch.exls"]
    );
    assert_eq!(assets["app.ibc"].bytes, 12);
    assert_eq!(assets["launch.exls"].bytes, 10);
    assert_eq!(
        assets["app.ibc"].sha256,
        <[u8; 32]>::from(Sha256::digest(b"IBC2-payload"))
    );

    // An origin product launches from its envelope, so that is the asset recorded.
    let origin = tempfile::tempdir().unwrap();
    record(
        origin.path(),
        Some(b"{}"),
        origin_product::RESOURCE,
        b"envelope",
        None,
        None,
    )
    .unwrap();
    let assets: BTreeMap<String, exact_delivery::Blob> =
        serde_json::from_slice(&fs::read(origin.path().join("delivery-assets.json")).unwrap())
            .unwrap();
    assert_eq!(assets.keys().collect::<Vec<_>>(), ["origin.plan"]);
    assert_eq!(assets["origin.plan"].bytes, 8);

    let mut args = vec!["libexact_apple_session.a".to_string()];
    link(&mut args, false, true).unwrap();
    assert_eq!(
        args,
        ["libexact_apple_session.a"],
        "no delivery, no link unit"
    );
}

#[test]
fn only_the_linked_release_leaves_an_expression_record_beside_the_app() {
    use core_product::{Own, Selected};
    let plan =
        contract::compile("component App:\n  state n = 1\n  view:\n    text \"Count\" padding-top=\"env(safe-area-inset-top)\"\n").unwrap();
    let mut linked = Selected::of(&BuildAction::LinkOwn(Own::Core));
    linked
        .register(
            &plan,
            None,
            false,
            false,
            false,
            false,
            &mut String::new(),
            &mut String::new(),
        )
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("App.app");
    fs::create_dir(&bundle).unwrap();
    let executable = bundle.join("App");
    fs::write(&executable, b"release").unwrap();
    let product = Product {
        bundle,
        executable,
        identifier: "app".into(),
        executable_bytes: 7,
        bundle_bytes: 7,
        ledger: BTreeMap::new(),
    };
    let path = dir.path().join(EXPRESSION_RECORD);
    fs::hard_link(&product.executable, &path).unwrap();
    record_links(&product, Some(b"bootstrap"), linked.delivery.as_ref()).unwrap();
    let record: BuildRecord = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(!record.links.bodies.is_empty());
    assert!(!record.links.styles.is_empty());
    record
        .each_missing_style(&plan, |name, _| panic!("missing {name}"))
        .unwrap();
    assert_eq!(
        record.executable_sha256,
        format!("{:x}", Sha256::digest(b"release"))
    );
    assert_eq!(
        record.bootstrap_sha256.unwrap(),
        format!("{:x}", Sha256::digest(b"bootstrap"))
    );
    assert_eq!(fs::read(&product.executable).unwrap(), b"release");
    assert!(!product.bundle.join(EXPRESSION_RECORD).exists());
    record_links(&product, None, None).unwrap();
    assert!(!path.exists());
}

#[test]
fn archive_forces_its_own_evaluator_even_with_inherited_core_links() {
    let plan = CoreArchivePlan {
        catalogue: "rust".into(),
        piece: "session".into(),
        target: "aarch64-apple-ios".into(),
        ..Default::default()
    };
    let args = core_archive_recipe("out", &plan, Some("Single.rs")).unwrap();
    for setting in [
        r#"env.EXACT_CORE_LINKS.value="Single.rs""#,
        "env.EXACT_CORE_LINKS.force=true",
    ] {
        assert!(
            args.windows(2).any(|pair| pair == ["--config", setting]),
            "{args:?}"
        );
    }
}

#[test]
fn world_archive_does_not_claim_the_generated_body_table() {
    use core_product::{Own, Selected};
    let plan = contract::compile("component App:\n  state n = 1\n  view:\n    text n\n").unwrap();
    let mut world = Selected::of(&BuildAction::LinkOwn(Own::Core));
    world.set_worlds(true);
    world
        .register(
            &plan,
            None,
            false,
            false,
            false,
            false,
            &mut String::new(),
            &mut String::new(),
        )
        .unwrap();
    assert!(world.delivery.is_none());
}

#[test]
fn expression_records_match_the_apple_builder_fixtures() {
    let mut dirs = vec![root().join("apple/tool/tests")];
    let mut checked = 0;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "contract") {
                continue;
            }
            // Fragments, templates and refusal cases have no standalone release links.
            let Ok(plan) = contract::compile_path(&path) else {
                continue;
            };
            let Ok(links) = exact_core_link::emit_uikit(&plan, true, true, true, true) else {
                continue;
            };
            let keys = LinkedValues::collect(&plan, true).unwrap();
            launch_link_tests::check_expression_record(&links, &keys.bodies);
            check_style_record(&links, &keys);
            checked += 1;
        }
    }
    assert!(
        checked >= 110,
        "only {checked} fixtures emitted UIKit links"
    );
}

#[test]
fn expression_record_matches_generated_links_with_an_empty_row() {
    let mut plan = contract::compile(
        "component App:\n  state a = 1\n  state b = 1\n  view:\n    text a + b\n",
    )
    .unwrap();
    let links = exact_core_link::emit_uikit(&plan, false, false, false, false).unwrap();
    let usage = exact_core_link::admit_ios(&plan, false).unwrap().used;
    // Admission rejects empty ranges. Replace one duplicate after admission
    // so the set of nonempty keys still matches the generated source.
    plan.slots[0].init = Default::default();
    let mut keys = std::collections::BTreeSet::new();
    each_expression(&plan, &usage, exact_core_link::DYNAMIC.opcodes, |_, key| {
        keys.insert(key.to_vec());
    });
    launch_link_tests::check_expression_record(&links, &keys.into_iter().collect::<Vec<_>>());
}

fn check_style_record(links: &str, keys: &LinkedValues) {
    for arm in links.lines().map(str::trim).filter(|s| {
        (s.contains(" if b.written") || s.contains(" if !b.written"))
            && !s.contains("grid_template_id")
            && !s.contains("Some(Set(Math(")
    }) {
        let hash = format!("{:x}", Sha256::digest(arm.as_bytes()));
        assert!(
            keys.styles.binary_search(&hash).is_ok(),
            "unrecorded arm {arm}"
        );
    }
}

#[test]
fn style_record_follows_generated_cases_across_math_table_order() {
    let source = r#"style Cards:
  listStyle="inset-grouped"
component App:
  state active = true
  state n = 1
  state ink = "red"
  action change:
    ink = "blue"
    n = n + 1
    active = !active
  view:
    column:
      text "Value" padding-top="calc(10vw + 1px)"
      text "Other" padding-bottom="calc(20vw + 1px)"
      view display="grid" grid-template-columns=(active ? "1fr" : "2fr")
      text "Open" line-height=`${n}px` color=(active ? ink : "AccentColor")
      text "Closed" padding-left=(active ? "env(safe-area-inset-left)" : "env(safe-area-inset-right)")
      list class=Cards cardInset=8:
        section:
          header:
            text "Card"
          row:
            text "Amount"
"#;
    let build = |source: &str| {
        let plan = contract::compile(source).unwrap();
        let links = exact_core_link::emit_uikit(&plan, false, true, true, false).unwrap();
        let keys = LinkedValues::collect(&plan, false).unwrap();
        check_style_record(&links, &keys);
        (links, keys.styles)
    };
    let (links, keys) = build(source);
    for marker in [
        "LineHeights::PLAIN",
        "AccentColor",
        "grid_template_id::<true>",
        "Ios) if !b.written",
        "-exact-grouped-row-inset+8",
        "inset-right",
    ] {
        assert!(links.contains(marker), "missing {marker}");
    }
    let mut swapped = source.lines().collect::<Vec<_>>();
    let first = swapped.iter().position(|s| s.contains("10vw")).unwrap();
    swapped.swap(first, first + 1);
    let (other, reordered) = build(&swapped.join("\n"));
    assert!(links.contains(r#""calc(10vw + 1px)") => Some(Set(Math(1)))"#));
    assert!(other.contains(r#""calc(10vw + 1px)") => Some(Set(Math(2)))"#));
    assert_eq!(keys, reordered);
    for (from, to) in [
        ("cardInset=8", "cardInset=4"),
        ("2fr", "3fr"),
        ("20vw", "30vw"),
        ("AccentColor", "CanvasText"),
        ("inset-right", "inset-bottom"),
        ("line-height=`${n}px`", "line-height=1"),
    ] {
        assert_ne!(keys, build(&source.replace(from, to)).1, "{from}");
    }
}
