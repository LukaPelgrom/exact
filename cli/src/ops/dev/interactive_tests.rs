use super::*;

#[test]
fn ios_once_reports_the_stamped_target_and_discards_the_bundle() {
    let app = tempfile::tempdir().unwrap();
    let sim = HumanSimulator {
        udid: "probe".into(),
        name: "iPhone".into(),
        runtime: "SimRuntime.iOS-18-0".into(),
        state: "Shutdown".into(),
        device_type: "iPhone".into(),
    };
    let mut output = None;
    let outcome = stamp_ios_once(app.path(), &sim, true, |dir| {
        output = Some(dir.to_owned());
        fs::create_dir(dir.join("Hello.app"))?;
        assert_eq!(interactive::read_remembered(app.path()), None);
        Ok(())
    });
    assert!(!output.unwrap().exists());
    assert_eq!(
        interactive::read_remembered(app.path()).as_deref(),
        Some("probe")
    );
    assert_eq!(Verdict::of(&outcome.findings, false).exit_code(), 0);
    assert_eq!(
        outcome.result,
        json!({
            "host": "ios", "url": null, "interactive": false, "rebuilds": 1,
            "simulator": {"name": "iPhone", "runtime": "SimRuntime.iOS-18-0", "udid": "probe"}
        })
    );
    assert!(outcome
        .text
        .contains("iOS build passed for iPhone (iOS 18.0, probe)"));
}

#[test]
fn only_interactive_ios_refuses_an_http_source() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let app = dir.join("app.contract");
    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"org.example.weather","name":"Weather"}}"#,
    )
    .unwrap();
    fs::write(
        &app,
        r#"type Current = {
  temperature: number,
}
source weather() -> Current:
  url "https://example.org/current"
component App:
  resource now = weather() as shape Current
  view:
    text (pending(now) ? "pending" : "ready")
"#,
    )
    .unwrap();

    // A socket client can still answer the same request in a deterministic session.
    assert!(Resident::preflight(DEV_SESSION, dir).unwrap().is_none());
    let error = ios_error(dir);
    assert!(error.contains("HTTP source `weather`"), "{error}");
    assert!(
        error.contains("exact-apple-tool build simulator"),
        "{error}"
    );
    assert!(!error.contains("example.org"), "{error}");

    let once = crate::run(&["dev", "ios", "--once"].map(String::from), dir);
    assert_eq!(once.exit_code, 3);
    assert_eq!(once.findings[0].message, error);

    fs::write(app, "component App:\n  view:\n    text \"Ready\"").unwrap();
    Resident::preflight_interactive(DEV_SESSION, dir).unwrap();
}

fn ios_error(dir: &Path) -> String {
    Resident::preflight_interactive(DEV_SESSION, dir)
        .unwrap_err()
        .to_string()
}

fn meter() -> tempfile::TempDir {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"id":"org.example.meter","name":"Meter Trial"},"host":{"ios":{"bundleId":"org.example.iosmeter"}}}"#,
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"use read from "local/meter"
component App:
  mutation answer as shape string
  action start:
    send answer = read()
  view:
    button "Read" press=start
"#,
    )
    .unwrap();
    add_module(app.path(), "meter");
    app
}

fn add_module(dir: &Path, name: &str) {
    let created = crate::run(&["module".into(), "new".into(), name.into()], dir);
    assert_eq!(created.exit_code, 0, "{:?}", created.findings);
}

#[test]
fn seeded_ios_swift_provider_ignores_other_targets() {
    let app = meter();
    let dir = app.path();
    let entry = dir.join("app.contract");
    let error = ios_error(dir);
    assert!(
        error.contains("modules/meter/ios/Meter.swift") && !error.contains("macos"),
        "{error}"
    );
    let module = dir.join("modules/meter");
    fs::rename(module.join("ios"), module.join("apple")).unwrap();
    let shared = ios_error(dir);
    assert!(
        shared.contains("modules/meter/apple/Meter.swift"),
        "{shared}"
    );
    fs::remove_dir_all(module.join("apple")).unwrap();
    let missing = ios_error(dir);
    assert!(missing.contains("modules/meter/ios/"), "{missing}");
    fs::write(entry, "component App:\n  view:\n    text \"Ready\"").unwrap();
    Resident::preflight_interactive(DEV_SESSION, dir).unwrap();
    fs::remove_dir_all(module.join("macos")).unwrap();
    Resident::preflight_interactive(DEV_SESSION, dir).unwrap();
}

#[test]
fn seeded_ios_swift_provider_order() {
    let app = meter();
    let dir = app.path();
    add_module(dir, "alpha");
    let entry = dir.join("app.contract");
    assert!(ios_error(dir).contains("modules/meter/ios/Meter.swift"));
    fs::write(
        entry,
        r#"use read from "local/meter"
use read as second from "local/alpha"
component App:
  mutation answer as shape string
  mutation other as shape string
  action start:
    send answer = read()
    send other = second()
  view:
    button "Read" press=start
"#,
    )
    .unwrap();
    let error = ios_error(dir);
    assert!(error.contains("modules/alpha/ios/Alpha.swift"), "{error}");
}

fn swift_refusal(dir: &Path) -> exact_op::Envelope {
    let args = [
        "dev",
        "ios",
        "--port",
        "0",
        "--json",
        "--sim",
        "no-such-device",
    ];
    let refusal = crate::run(&args.map(String::from), dir);
    assert_eq!(refusal.exit_code, 3);
    let finding = &refusal.findings[0];
    assert_eq!(finding.id, "dev.refused");
    assert_eq!(
        finding.actual.as_deref(),
        Some("modules/meter/ios/Meter.swift")
    );
    refusal
}

#[test]
fn seeded_ios_swift_commands_reach_the_simulator_link_plan() {
    let app = meter();
    let dir = app.path();
    let refusal = swift_refusal(dir);
    let [build, install, launch] = refusal.next.as_slice() else {
        panic!("{:?}", refusal.next);
    };
    let text = crate::render::envelope(&refusal);
    for command in &refusal.next {
        assert!(
            text.contains(&exact_diag::render_argv(&command.argv)),
            "{text}"
        );
    }
    assert_eq!(build.argv[0], "exact");
    let mut args = build.argv[1..].to_vec();
    let (_, request) = crate::parse::parse(&crate::grammar(), &args, dir).unwrap();
    assert!(!request.flag("plan"));
    args.push("--plan".into());
    let plan = crate::run(&args, dir);
    assert_eq!(plan.exit_code, 0, "{:?}", plan.findings);
    assert_eq!(plan.result["sdk"], "simulator");
    assert_eq!(plan.result["profile"], "direct");
    assert_eq!(plan.result["module_link"], true);
    assert_eq!(
        exact_diag::render_argv(&install.argv),
        "xcrun simctl install booted .exact/build/ios/simulator/MeterTrial.app"
    );
    assert_eq!(
        exact_diag::render_argv(&launch.argv),
        "xcrun simctl launch booted org.example.iosmeter"
    );
}

#[test]
fn seeded_ios_swift_blocked_link_offers_only_the_plan() {
    let app = meter();
    let dir = app.path();
    let entry = dir.join("app.contract");
    let source = fs::read_to_string(&entry).unwrap();
    let with_image =
        "    column:\n      image \"https://example.com/icon.png\" alt=\"icon\"\n      button";
    fs::write(entry, source.replace("    button", with_image)).unwrap();
    let refusal = swift_refusal(dir);
    let [inspect] = refusal.next.as_slice() else {
        panic!("{:?}", refusal.next);
    };
    assert!(inspect.argv.iter().any(|arg| arg == "--plan"));
    let plan = crate::run(&inspect.argv[1..], dir);
    assert_eq!(plan.exit_code, 0, "{:?}", plan.findings);
    assert_eq!(plan.result["module_link"], false);
}
