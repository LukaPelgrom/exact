use super::swift_hooks::{create_app_session, launch_hooks, SwiftHooks};
use super::*;

fn swift_enum_value(swift: &str, name: &str) -> u32 {
    let prefix = format!("case `{name}` = ");
    swift
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("missing {prefix}"))
        .parse()
        .unwrap()
}

fn swift_schema_version(swift: &str) -> u32 {
    swift
        .lines()
        .find_map(|line| line.strip_prefix("let sceneSchema: UInt32 = "))
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn hatch_only_products_select_exact_hatches_and_revert_when_unprovided() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"HatchOnly","app":{"id":"dev.exact.hatchonly","name":"HatchOnly"},"hatches":{"marker":["ios"]}}"#,
    )
    .unwrap();
    let entry = app.join("app.contract");
    std::fs::write(
        &entry,
        "component App:\n  view:\n    column hatch=\"marker\":\n      text \"Hi\"\n",
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();

    // 1. Without modules/apple/*.swift, the app stays on the base catalogue (P9).
    let mut base = Selected::of(&BuildAction::Link);
    base.select_plan_providers(&plan, &serde_json::Value::Null, app, (false, false, false))
        .unwrap();
    let mut base_sources = Vec::new();
    let _ =
        swift_link::select_opt_in_hosts(&plan, app, false, false, false, &mut base_sources, &base)
            .unwrap();
    assert!(!base.packages.has_hatches());
    assert!(!base_sources
        .iter()
        .any(|s| s.ends_with("native-views/HatchHost.swift")));
    let base_archive = base.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
    assert!(!base_archive.hatches);
    let base_args = core_archive_recipe("out", &base_archive, Some("links.rs")).unwrap();
    assert!(!base_args.iter().any(|a| a.contains("exact_hatches")));
    let (base_header, base_swift) = base.scene_headers(false, false, false, false, false);
    assert!(!base_header.contains("ExactSceneHatch"));
    assert!(!base_swift.contains("case `hatch`"));
    for mode in [Own::Seed, Own::DynamicCore] {
        let mut shared = Selected::of(&BuildAction::LinkOwn(mode));
        assert!(shared
            .select_plan_providers(&plan, &serde_json::Value::Null, app, (false, false, false))
            .is_ok());
        let mut s = Vec::new();
        assert!(
            swift_link::select_opt_in_hosts(&plan, app, false, false, false, &mut s, &shared)
                .is_ok()
        );
    }

    // 2. With modules/apple/Hatch.swift, a minimal hatch-only app selects per-app
    // exact_hatches, HatchHost.swift, ExactSceneHatch, transform-aware frameView, and
    // refuses shared archives.
    std::fs::create_dir_all(app.join("modules/apple")).unwrap();
    std::fs::write(app.join("modules/apple/Hatch.swift"), "").unwrap();

    let mut own = Selected::of(&BuildAction::Link);
    own.select_plan_providers(&plan, &serde_json::Value::Null, app, (false, false, false))
        .unwrap();
    let mut sources = Vec::new();
    let _ = swift_link::select_opt_in_hosts(&plan, app, false, false, false, &mut sources, &own)
        .unwrap();
    assert!(own.packages.has_hatches() && own.packages.selected());
    assert!(matches!(own.own, Some(Own::Core)));
    assert!(sources
        .iter()
        .any(|s| s.ends_with("native-views/HatchHost.swift")));
    let archive = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
    assert!(archive.hatches);
    assert!(core_archive_recipe("out", &archive, None).is_err());
    let args = core_archive_recipe("out", &archive, Some("links.rs")).unwrap();
    assert!(args.iter().any(|a| a.contains("exact_hatches")));
    let (header, swift) = own.scene_headers(false, false, false, false, false);
    assert!(header.contains("ExactSceneHatch"));
    assert!(swift.contains("case `hatch`"));
    let mut hooks = String::new();
    swift_hooks::SwiftHooks {
        hatches: own.packages.has_hatches(),
        ..Default::default()
    }
    .emit(&mut hooks);
    for needle in [
        "withHatchApply",
        "beginHatchBorrow",
        "beginHatchDispose",
        "releaseHatchSession",
        "finishHatchDispose",
        "hatchFace",
        "hatchesSelected",
        "disposeNativeViews",
        "CATransform3DIsIdentity",
    ] {
        assert!(hooks.contains(needle), "missing {needle} in:\n{hooks}");
    }
    for (hatches, colour_scopes, expected_base) in [
        (false, false, "typealias SceneContentBase = UIView"),
        (
            true,
            false,
            "typealias SceneContentBase = HatchSceneContentBase",
        ),
        (true, true, "typealias SceneContentBase = UIView"),
    ] {
        let mut sc = String::new();
        swift_hooks::SwiftHooks {
            scene_content: true,
            hatches,
            colour_scopes,
            ..Default::default()
        }
        .emit(&mut sc);
        assert!(
            sc.contains(expected_base),
            "hatches={hatches} colour_scopes={colour_scopes} expected {expected_base} in:\n{sc}"
        );
    }

    for mode in [Own::Seed, Own::DynamicCore] {
        let mut shared = Selected::of(&BuildAction::LinkOwn(mode));
        assert!(shared
            .select_plan_providers(&plan, &serde_json::Value::Null, app, (false, false, false))
            .is_err());
    }
}

#[test]
fn hatch_with_select_uses_production_selector_and_non_standalone_products_agree_at_admission() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"SelectHatch","app":{"id":"dev.exact.selecthatch","name":"SelectHatch"},"hatches":{"marker":["ios"]}}"#,
    )
    .unwrap();
    let entry = app.join("app.contract");
    std::fs::write(
        &entry,
        r#"component App:
  view:
    column hatch="marker":
      select aria-label="Mood":
        option "Calm" value="c"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();

    // 1. Without provider: production selector picks SessionArchive and base native schema.
    let mut unprovided = Selected::of(&BuildAction::Link);
    unprovided
        .select_plan_providers(&plan, &serde_json::Value::Null, app, (false, false, false))
        .unwrap();
    let (plain_dedicated, plain_session) =
        unprovided.select_session_archive(Some(&plan), false, false, None);
    assert!(!plain_dedicated && plain_session.is_some());
    let (_, plain_swift) = unprovided.scene_headers(false, false, true, true, false);
    let plain_version = swift_schema_version(plain_swift);
    let plain_children = swift_enum_value(plain_swift, "children");
    assert!(crate::admit_ios_plan(&plan, app, true).is_ok());

    // 2. With legacy modules/apple/Hatch.swift: production selector promotes to Own::Core
    // before SessionArchive, sets exact_hatches, shifts Children by +1, and sets schema bit 17.
    std::fs::create_dir_all(app.join("modules/apple")).unwrap();
    std::fs::write(
        app.join("modules/apple/Hatch.swift"),
        "import UIKit\nfinal class MarkerModule: ExactModule, ExactHatchProvider {\n  func updateHatch(_ name: String, view: UIView, data: [String: String]) {}\n}\nlet exactModule: ExactModule.Type = MarkerModule.self\n",
    )
    .unwrap();

    let mut own = Selected::of(&BuildAction::Link);
    own.select_plan_providers(&plan, &serde_json::Value::Null, app, (false, false, false))
        .unwrap();
    let (dedicated, session_archive) = own.select_session_archive(Some(&plan), false, false, None);
    assert!(
        dedicated && session_archive.is_none(),
        "hatch+select must bypass SessionArchive"
    );
    let archive = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
    assert!(archive.hatches);
    let args = core_archive_recipe("out", &archive, Some("links.rs")).unwrap();
    assert!(args.iter().any(|a| a.contains("exact_hatches")));
    let (header, swift) = own.scene_headers(false, false, true, true, false);
    assert!(header.contains("ExactSceneHatch"));
    assert_eq!(swift_schema_version(swift), plain_version | (1 << 17));
    assert_eq!(swift_enum_value(swift, "children"), plain_children + 1);

    // 3. Origin, resident, Canvas, and world products refuse provided hatches consistently.
    assert!(crate::admit_ios_plan(&plan, app, true).is_err());
    for (flags, worlds) in [
        ((true, false, false), false), // canvas
        ((false, true, false), false), // resident
        ((false, false, true), false), // origin
        ((false, false, false), true), // world
    ] {
        let mut blocked = Selected::of(&BuildAction::Link);
        if worlds {
            blocked.set_worlds(true);
        }
        assert!(
            blocked
                .select_plan_providers(&plan, &serde_json::Value::Null, app, flags)
                .is_err(),
            "non-standalone flags {flags:?} worlds={worlds} must refuse provided hatches"
        );
    }

    // World manifest refuses provided hatches at admission too (and allows when provider absent).
    let world_dir = tempfile::tempdir().unwrap();
    let world_app = world_dir.path();
    std::fs::write(
        world_app.join("app.json"),
        r#"{"name":"WorldHatch","app":{"id":"dev.exact.wh","name":"WorldHatch"},"hatches":{"marker":["ios"]},"worlds":{"arena":"arena.ts"}}"#,
    )
    .unwrap();
    std::fs::write(
        world_app.join("app.contract"),
        "component App:\n  view:\n    column hatch=\"marker\":\n      text \"Hi\"\n",
    )
    .unwrap();
    let world_plan = contract::compile_path(&world_app.join("app.contract")).unwrap();
    assert!(crate::admit_ios_plan(&world_plan, world_app, false).is_ok());
    std::fs::create_dir_all(world_app.join("modules/apple")).unwrap();
    std::fs::write(world_app.join("modules/apple/Hatch.swift"), "").unwrap();
    let world_err = crate::admit_ios_plan(&world_plan, world_app, false).unwrap_err();
    assert!(
        world_err
            .iter()
            .any(|e| e.key.as_deref() == Some("host.ios.hatches.standalone")),
        "world admission must refuse provided hatches: {world_err:?}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn production_applier_and_dual_purpose_legacy_module_compile_with_and_without_hatches() {
    use std::process::Command;

    let temp = tempfile::tempdir().unwrap();
    let r = root();
    let dual_module = temp.path().join("DualModule.swift");
    std::fs::write(
        &dual_module,
        r#"import UIKit
final class DualLegacyModule: ExactModule, ExactHatchProvider {
  override class var views: [String: ExactNativeFactory] {
    ["dual-box": ExactNativeFactory(for: DualLegacyModule.self) { _, _, events in DualInstance(events: events) }]
  }
  func updateHatch(_ name: String, view: UIView, data: [String: String]) {
    view.accessibilityHint = data["level"]
  }
}
final class DualInstance: ExactNativeInstance {
  private let box = UIView()
  override var view: ExactNativeView { box }
  override func destroy() {}
}
let exactModule: ExactModule.Type = DualLegacyModule.self
"#,
    )
    .unwrap();

    // 1. Plain Applier (without dual module), disabled dual-purpose Applier with identifiers and
    // scoped SceneContent, scoped hatch Applier, and unscoped alerts+field hatch Applier
    // (compiling real App.swift SceneContent: HatchSceneContentBase and TestIdentifiers.swift)
    // with demangled nm symbol checks.
    for (tag, hatches, include_dual, colour_scopes, alerts_field) in [
        ("plain", false, false, true, false),
        ("dual_without", false, true, true, true),
        ("dual_with", true, true, true, true),
        ("unscoped_alerts", true, true, false, true),
    ] {
        let dir = temp.path().join(tag);
        std::fs::create_dir(&dir).unwrap();
        let (scene_h, scene_swift) = if hatches {
            exact_scene::optional_headers((false, true, true, false, false, false))
        } else {
            exact_scene::scene_headers(true, false, true, true, false)
        };
        let scene_swift_path = dir.join("Scene.swift");
        let links_swift = dir.join("Links.swift");
        let bridge_h = dir.join("Bridge.h");
        let obj = dir.join("applier.o");
        std::fs::write(dir.join("Scene.h"), scene_h).unwrap();
        std::fs::write(&scene_swift_path, scene_swift).unwrap();
        let mut bridge = String::from(
            "#pragma once\n#define NATIVE_HINTS 1\n#include \"Session.h\"\n#include \"Clock.h\"\n",
        );

        let mut links = launch_hooks(false, false, false, false, false);
        links += "func appLinks(_ openAtCreation: Bool) -> UnsafeMutableRawPointer? { nil }\n";
        links += "func installAppInputs(_ session: UnsafeMutableRawPointer) -> Bool { true }\n";
        links += &create_app_session("exact_session_create", "measureText", false);
        SwiftHooks::default().select_menus(&mut links, &mut Vec::new(), false, false, false, false);
        if hatches {
            links += "@MainActor func exactAppHatch(_ name: String) -> ExactModule.Type? { name == \"marker\" ? exactModule : nil }\n";
        }
        SwiftHooks {
            appearance: true,
            visual_effects: true,
            colour_scopes,
            alerts: alerts_field,
            field: alerts_field,
            accessibility: alerts_field,
            scene_content: alerts_field,
            test_identifiers: alerts_field,
            row_recycle: true,
            native_tab_bar: true,
            native_views: include_dual,
            hatches,
            ..Default::default()
        }
        .emit(&mut links);
        if include_dual {
            links += "@MainActor func exactAppModule(_ tag: String) -> (ExactModule.Type, String)? { exactModule.views[tag] != nil ? (exactModule, tag) : nil }\n";
        }
        links +=
            "extension SessionView { func hostViewController() -> UIViewController? { nil } }\n";

        let mut sources = vec![
            scene_swift_path,
            links_swift.clone(),
            r.join("apple/swift/App.swift"),
            r.join("apple/swift/Applier.swift"),
            r.join("apple/swift/ApplierTake.swift"),
            r.join("apple/swift/ApplierApply.swift"),
            r.join("apple/swift/Snapshot.swift"),
            r.join("apple/scene/SceneReads.swift"),
            r.join("apple/swift/Reports.swift"),
            r.join("apple/swift/RowRecycle.swift"),
            r.join("apple/swift/Style.swift"),
            r.join("apple/swift/Control.swift"),
            r.join("apple/swift/NativeAppearance.swift"),
            r.join("apple/swift/NativeInput.swift"),
            r.join("apple/swift/KeyboardHost.swift"),
            r.join("apple/tabs/TabBarHost.swift"),
        ];
        if colour_scopes {
            sources.push(r.join("apple/swift/ColourScopes.swift"));
        }
        if alerts_field {
            let access_swift = dir.join("SceneAccessibility.swift");
            std::fs::write(&access_swift, exact_scene::ACCESSIBILITY_SWIFT).unwrap();
            sources.push(access_swift);
            sources.push(r.join("apple/swift/Accessibility.swift"));
            sources.push(r.join("apple/swift/Dialogs.swift"));
            sources.push(r.join("apple/swift/TestIdentifiers.swift"));
            super::super::captured_inputs::emit_field_entries(
                &mut sources,
                &mut bridge,
                &mut links,
                super::super::captured_inputs::FieldEntries {
                    origin: Some("exact_origin_"),
                    ..Default::default()
                },
            );
        }
        std::fs::write(&bridge_h, &bridge).unwrap();
        std::fs::write(&links_swift, &links).unwrap();
        if include_dual {
            sources.push(r.join("modules/apple-runtime/ExactAppModules.swift"));
            sources.push(r.join("apple/native-views/NativeProviders.swift"));
            sources.push(r.join("apple/native-views/NativeMount.swift"));
            sources.push(r.join("apple/native-views/NativeViewHost.swift"));
            sources.push(r.join("apple/native-views/ExactHatchProvider.swift"));
            sources.push(dual_module.clone());
        }
        if hatches {
            sources.push(r.join("apple/native-views/HatchHost.swift"));
        }

        let mut args: Vec<String> = vec![
            "--sdk",
            "iphonesimulator",
            "swiftc",
            "-Osize",
            "-whole-module-optimization",
            "-parse-as-library",
            "-swift-version",
            "5",
            "-target",
            "arm64-apple-ios16.0-simulator",
            "-D",
            "REPORTS",
            "-D",
            "APPEARANCE",
            "-D",
            "VISUAL_STYLE",
            "-D",
            "NATIVE_HINTS",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        if colour_scopes {
            args.extend(["-D".into(), "COLOUR_SCOPES".into()]);
        }
        if alerts_field {
            args.extend([
                "-D".into(),
                "ALERTS".into(),
                "-D".into(),
                "FIELD".into(),
                "-D".into(),
                "ACCESSIBILITY".into(),
                "-D".into(),
                "TEST_IDENTIFIERS".into(),
            ]);
        }

        let out = Command::new("xcrun")
            .args(&args)
            .arg("-I")
            .arg(r.join("apple/include"))
            .arg("-I")
            .arg(&dir)
            .arg("-import-objc-header")
            .arg(&bridge_h)
            .arg("-module-cache-path")
            .arg(r.join("target/swift-cache"))
            .args(["-c", "-o"])
            .arg(&obj)
            .args(&sources)
            .output()
            .expect("compile production Applier");
        assert!(
            out.status.success(),
            "production Applier ({tag}) failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let nm = Command::new("/usr/bin/nm")
            .arg(&obj)
            .output()
            .expect("nm applier.o");
        assert!(nm.status.success());
        let nm_path = dir.join("applier.nm");
        std::fs::write(&nm_path, &nm.stdout).unwrap();
        let demangled_out = Command::new("xcrun")
            .arg("swift-demangle")
            .stdin(std::fs::File::open(&nm_path).unwrap())
            .output()
            .expect("swift-demangle nm output");
        assert!(demangled_out.status.success());
        let symbols = String::from_utf8_lossy(&demangled_out.stdout);
        assert_eq!(
            symbols
                .lines()
                .any(|l| l.contains("type metadata for ") && l.contains("HatchHost")),
            hatches,
            "demangled HatchHost metadata presence mismatch for {tag}"
        );
        for sym in ["HatchHost.place(", "HatchHost.finishDispose("] {
            assert_eq!(
                symbols.contains(sym),
                hatches,
                "demangled symbol `{sym}` presence mismatch for {tag}"
            );
        }
        assert_eq!(
            symbols.contains("HatchSceneContentBase"),
            hatches && alerts_field && !colour_scopes,
            "HatchSceneContentBase presence mismatch for {tag}"
        );
        if !include_dual {
            assert!(
                !symbols.contains("ExactHatchProvider"),
                "plain non-hatch build ({tag}) must contain zero ExactHatchProvider metadata or witnesses"
            );
        }
        if !hatches {
            assert!(
                !symbols.contains("TabBarHost.placeAccessory("),
                "disabled TabBarHost ({tag}) must erase hatch accessory placement helper (P9)"
            );
        }
        assert!(
            !symbols.contains("HatchTable")
                && !symbols.contains("HatchApplyGuard")
                && !symbols.contains("accessoryPlacedRect"),
            "removed legacy symbols must not exist ({tag})"
        );
    }
}

#[test]
fn scroll_edge_bar_uses_a_hatch_without_an_app_module() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    std::fs::write(app.join("app.json"),
        r#"{"name":"Bars","app":{"id":"dev.exact.bars","name":"Bars"},"data":["edge"],"hatches":{"scroll-edge-bar":["ios"]}}"#).unwrap();
    let entry = app.join("app.contract");
    std::fs::write(
        &entry,
        r#"routes nav:
  home "/"
component App:
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="goBack":
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}` navigationScroll="items":
          header:
            text "Bars" role="heading" aria-level=2
          scroll id="items" height=200:
            text "Body"
          row hatch="scroll-edge-bar" data-edge="top":
            text "Filters"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let mut own = Selected::of(&BuildAction::Link);
    own.select_plan_providers(&plan, &serde_json::Value::Null, app, (false, false, false))
        .unwrap();
    assert!(!own.packages.has_hatches());
    assert!(own.is_core());
    assert!(
        own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true)
            .hatches
    );
    let (header, swift) = own.scene_headers(false, false, true, false, false);
    assert!(header.contains("ExactSceneHatch") && swift.contains("case `hatch`"));
}
