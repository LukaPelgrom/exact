use super::{build_window_fixture, run_window, workspace_root, WindowMode};
use std::{fs, process::Command};

const APPEARANCES: [&[&str]; 3] = [
    &["--exact-background"],
    &["--exact-background", "--exact-appearance", "dark"],
    &["--exact-background", "--exact-appearance", "light"],
];

#[test]
fn appkit_cold_boot_launch_order_and_initial_appearance() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let contents = root.join("ColdBoot.app/Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos).unwrap();
    fs::create_dir_all(&resources).unwrap();
    fs::write(
        contents.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>LSBackgroundOnly</key><true/>
  <key>CFBundleIdentifier</key><string>org.example.coldboot</string>
  <key>CFBundleName</key><string>ColdBoot</string>
  <key>CFBundleExecutable</key><string>ColdBoot</string>
</dict></plist>"#,
    )
    .unwrap();
    let plan = resources.join("plan.bin");
    fs::write(&plan, b"plan").unwrap();
    let host = workspace_root().join("host/macos/swift");
    let harness = root.join("ColdBootHarness.swift");
    fs::write(
        &harness,
        format!(
            "{}\n{}",
            include_str!("ColdBootStartup.swift"),
            include_str!("../../swift/Launch.swift")
        ),
    )
    .unwrap();
    let executable = macos.join("ColdBoot");
    let compiled = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
        ])
        .arg(host.join("App.swift"))
        .arg(host.join("ActualSize.swift"))
        .arg(host.join("Viewport.swift"))
        .arg(host.join("WindowInsets.swift"))
        .arg(host.join("SystemScheme.swift"))
        .arg(&harness)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "compile ColdBoot harness:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let run = |args: &[&str], success: bool, expected: &str| {
        let out = Command::new(&executable)
            .args(args)
            .env("HOME", root)
            .env("CFFIXED_USER_HOME", root)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            out.status.code(),
            Some(if success { 0 } else { 1 }),
            "{args:?} {stderr}"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            expected,
            "{args:?} {stderr}"
        );
        stderr.into_owned()
    };
    for args in APPEARANCES {
        run(
            args,
            true,
            "launch1.start\nlaunch2.start\nmenu\nplan.read\nplan.load\nopen\nclose\nlaunch2.stop\nlaunch1.stop\n",
        );
    }
    run(
        &["--exact-background", "--fail-launch2"],
        false,
        "launch1.start\nlaunch2.start\nlaunch1.stop\ndelivery.refused\n",
    );
    fs::remove_file(&plan).unwrap();
    let error = run(
        &["--exact-background"],
        false,
        "launch1.start\nlaunch2.start\nmenu\nlaunch2.stop\nlaunch1.stop\n",
    );
    assert!(error.contains("cannot read Resources/plan.bin"), "{error}");
}

#[test]
fn appkit_draws_before_showing_and_starts_early_without_links_or_documents() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let contents = root.join("LaunchChecks.app/Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos).unwrap();
    fs::create_dir_all(&resources).unwrap();
    fs::write(resources.join("plan.bin"), b"plan").unwrap();
    let host = workspace_root().join("host/macos/swift");
    let app_source = fs::read_to_string(host.join("App.swift")).unwrap();
    assert!(app_source.contains("app.run()"));
    let app_copy = root.join("App.swift");
    fs::write(
        &app_copy,
        app_source.replace(
            "app.run()",
            "MainActor.assumeIsolated { delegate.runLaunchChecks() }",
        ),
    )
    .unwrap();
    let harness = root.join("LaunchOrder.swift");
    fs::write(
        &harness,
        format!(
            "{}\n{}",
            include_str!("LaunchOrder.swift"),
            include_str!("../../swift/Launch.swift")
        ),
    )
    .unwrap();
    let executable = macos.join("LaunchChecks");
    let compiled = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-parse-as-library",
            "-swift-version",
            "5",
        ])
        .arg(&app_copy)
        .arg(host.join("ActualSize.swift"))
        .arg(host.join("Viewport.swift"))
        .arg(host.join("WindowInsets.swift"))
        .arg(host.join("SystemScheme.swift"))
        .arg(host.join("Text.swift"))
        .arg(&harness)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "compile LaunchChecks harness:\n{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    for (declares, args) in [
        ("", &[][..]),
        ("CFBundleURLTypes", &["--waits"]),
        ("CFBundleDocumentTypes", &["--waits"]),
    ] {
        let types = if declares.is_empty() {
            String::new()
        } else {
            format!("<key>{declares}</key><array/>")
        };
        fs::write(
            contents.join("Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>LSBackgroundOnly</key><true/>
  <key>CFBundleIdentifier</key><string>org.example.launchchecks</string>
  <key>CFBundleName</key><string>LaunchChecks</string>
  <key>CFBundleExecutable</key><string>LaunchChecks</string>
  {types}
</dict></plist>"#
            ),
        )
        .unwrap();
        let out = Command::new(&executable)
            .args(args)
            .env("HOME", root)
            .env("CFFIXED_USER_HOME", root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "LaunchChecks {declares} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
#[ignore = "builds direct and worker AppKit bundles and verifies commit-0 dark/light parity"]
fn appkit_commit0_appearance_parity_direct_and_worker() {
    for worker in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        let mut source = String::from("type Viewport = { prefersColorScheme: string }\n");
        if worker {
            source.push_str("routes nav:\n  home \"/\"\n  rows \"/rows\" window=reuse\n");
        }
        source.push_str(
            r#"component App:
  resource vp = exactViewport() as shape Viewport
  view:
    column width="100%" height="100%" background-color="light-dark(#f8fafc, #0f172a)" testId="root":
      text vp.prefersColorScheme color="light-dark(#111827, #f9fafb)" testId="scheme"
"#,
        );
        if worker {
            // Select the worker without a list measurement publishing a second opening scene.
            source.push_str(
                r#"      if top(nav).name == "rows":
        list virtualized=true width=240 height=120 estimated-item-height=30:
          for i in range(60) key=i:
            row height=30:
              text i
"#,
            );
        }
        fs::write(app.join("app.contract"), &source).unwrap();
        let manifest = serde_json::json!({
            "app": { "id": "org.example.commit0", "name": "Commit0" },
            "host": { "macos": { "workerEngine": worker } }
        });
        fs::write(app.join("app.json"), manifest.to_string()).unwrap();
        let plan = contract::compile(&source).unwrap();
        let config = exact_macos::MacosAppConfig::load(app).unwrap();
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        assert_eq!(selected.worker_engine, worker);
        assert_eq!(selected.multi_window, worker);
        let out = workspace_root().join(format!("target/macos-cold-boot-{worker}"));
        let home = build_window_fixture(
            app,
            &out,
            "Commit0",
            include_str!("Commit0Appearance.swift"),
            WindowMode::Offscreen,
        );
        for args in APPEARANCES {
            run_window(&home, "Commit0", args.iter().copied());
        }
    }
}

#[test]
#[ignore = "opens primary and secondary AppKit windows with a child that remembers its first inset"]
fn shared_windows_open_with_their_own_safe_area() {
    let source = r#"type Viewport = { safeAreaTop: number }
routes nav:
  home "/"
  note "/note" window=reuse
component App:
  resource vp = exactViewport() as shape Viewport
  state shown = true
  action openNote:
    openWindow(path("note"))
  view:
    column viewport-fit="cover" width="100%" height="100%":
      if shown:
        Reading(edge=vp.safeAreaTop, route=top(nav).name)
      button "Open" testId="open-note" press=openNote
      list virtualized=true width=240 height=120 estimated-item-height=30:
        for i in range(60) key=i:
          row height=30:
            text i
component Reading:
  props:
    edge: number
    route: string
  state initial = edge
  view:
    text `${route}:${round(initial)}/${round(edge)}` testId="reading"
"#;
    for worker in [false, true] {
        super::mail::exercise_list_fixture(
            worker,
            "OpeningInsets",
            source,
            include_str!("OpeningInsets.swift"),
        );
    }
}
