//! macOS app-source selection through the same compiler used for a native build.
use exact_macos::{admit_plan, build::compile_app_plan};
use std::{fs, path::Path};

#[test]
fn seeded_ibex_admission_refuses_a_missing_or_ambiguous_carrier() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/data");
    let (plan, _) = compile_app_plan(&fixture).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let refusal = |origin| {
        let refusals = admit_plan(&plan, dir.path(), origin).unwrap_err();
        refusals[0].message.clone()
    };
    assert!(refusal(false).contains("Missing app.ts for countLetters"));
    fs::copy(fixture.join("app.ts"), dir.path().join("app.ts")).unwrap();
    assert!(refusal(true).contains("Origin collections cannot run an app.ts"));
    let settings = r#"{"host":{"macos":{"store":true}}}"#;
    fs::write(dir.path().join("app.json"), settings).unwrap();
    assert!(refusal(false).contains("requires store.rs"));
    fs::write(dir.path().join("store.rs"), "").unwrap();
    assert!(refusal(false).contains("host.macos.storeSources"));
}

#[test]
fn seeded_ibex_admission_requires_compilable_code() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/data");
    let (plan, _) = compile_app_plan(&fixture).unwrap();
    if !has_ts_tools() {
        let refusal = admit_plan(&plan, &fixture, false).unwrap_err();
        assert!(refusal[0].message.contains("EXACT_TS_TOOLS_DIR"));
        return;
    }
    admit_plan(&plan, &fixture, false).expect("accept app.ts data fixture");
    let dir = tempfile::tempdir().unwrap();
    let check = || admit_plan(&plan, dir.path(), false);
    let src = dir.path().join("app.ts");
    fs::write(&src, "export function countLetters(").unwrap();
    assert!(check().is_err());
    fs::write(&src, "export function wrongName() { return 1; }").unwrap();
    assert!(check().unwrap_err()[0].message.contains("countLetters"));
    fs::copy(fixture.join("app.ts"), &src).unwrap();
    check().unwrap();
}

#[test]
fn seeded_mac_uses_one_carrier_only_for_app_sources() {
    use exact_macos::{
        build::{emit_links, preview_recipe_args},
        MacosAppConfig,
    };
    let config = MacosAppConfig::defaults_for("sample");
    for (fixture, expected) in [("hello", false), ("web-fixture/data", true)] {
        let app = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps")
            .join(fixture);
        let plan = compile_app_plan(&app).unwrap().0;
        if !expected {
            assert!(
                exact_macos::calls::compile(&plan, &app, &config, false, false)
                    .unwrap()
                    .is_none()
            );
            assert!(exact_macos::calls::watch_inputs(&app).is_empty());
        }
        for release in [true, false] {
            let (selected, args) = preview_recipe_args(&plan, &config, release).unwrap();
            let (header, swift) = emit_links(&selected);
            assert_eq!(args.iter().any(|a| a.contains("ibex-carrier")), expected);
            assert_eq!(header.contains("exact_mac_calls_pump"), expected);
            assert_eq!(swift.contains("MacCalls.start("), expected);
            assert_eq!(swift.contains("app.ibc"), expected);
            assert!(!header.contains("exact_http_sender_install"));
            if expected {
                assert!(swift.contains("func installIbexHTTP"));
                let mut http = selected.clone();
                http.archive_plan.app_http = true;
                let (linked, code) = emit_links(&http);
                assert!(linked.contains("exact_http_sender_install"));
                assert!(!code.contains("func installIbexHTTP"));
                assert!(!selected.no_std);
            }
        }
    }
}

fn has_ts_tools() -> bool {
    match exact_js_ts_build::Tools::resolve() {
        Ok(_) => true,
        Err(e) => {
            eprintln!("native TypeScript integration needs the pinned tools: {e}");
            false
        }
    }
}

fn evaluate(plan: &exact_plan::Plan, bytes: Vec<u8>) -> f64 {
    use exact_plan::Value;
    let mut carrier =
        exact_js_ibex::IbexAppCarrier::from_bytes(&plan.encode(), bytes, Default::default())
            .unwrap();
    let args = Value::list(vec!["hello".into()]).to_bytes();
    let reply = carrier.invoke_bytes("countLetters", &args).unwrap().0;
    Value::from_bytes(&reply).unwrap().as_number().unwrap()
}

#[test]
fn seeded_mac_checks_imports_and_runs_a_shared_package_in_ibex() {
    if !has_ts_tools() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("apps/letters");
    let package = root.path().join("node_modules/@shared/math");
    fs::create_dir_all(app.join("src")).unwrap();
    let local = app.join("node_modules/@shared/offset");
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("index.ts"), "export const offset = 1;").unwrap();
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name":"@shared/math","exports":"./index.ts"}"#,
    )
    .unwrap();
    let dependency = package.join("index.ts");
    fs::write(
        &dependency,
        "export const plus = (a: number, b: number) => a + b;",
    )
    .unwrap();
    fs::write(
        app.join("app.ts"),
        "export { countLetters } from './src/count';",
    )
    .unwrap();
    fs::write(app.join("unused.ts"), "deliberate syntax error").unwrap();
    let helper = app.join("src/count.ts");
    fs::write(
        &helper,
        r#"
import type { TypeScriptSources } from "../app.contract";
import { plus } from "@shared/math";
import { offset } from "@shared/offset";
declare const process: { env: { NODE_ENV: string } };
export const countLetters: TypeScriptSources["countLetters"] =
  text => plus(text.length, process.env.NODE_ENV === "production" ? 2 : offset);
"#,
    )
    .unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/data");
    let (plan, _) = compile_app_plan(&dir).unwrap();
    let config = exact_macos::MacosAppConfig::defaults_for("letters");
    let build = |release| exact_macos::calls::compile(&plan, &app, &config, false, release);
    assert_eq!(evaluate(&plan, build(false).unwrap().unwrap()), 6.);
    assert_eq!(evaluate(&plan, build(true).unwrap().unwrap()), 7.);
    fs::write(
        &dependency,
        "export const plus = (a: number, b: number) => a + b + 10;",
    )
    .unwrap();
    assert_eq!(evaluate(&plan, build(true).unwrap().unwrap()), 17.);
    let override_dir = app.join("node_modules/@shared/math");
    fs::create_dir_all(&override_dir).unwrap();
    fs::write(
        override_dir.join("index.ts"),
        "export const plus = (a: number, b: number) => a + b + 20;",
    )
    .unwrap();
    assert_eq!(evaluate(&plan, build(false).unwrap().unwrap()), 26.);
    fs::remove_dir_all(&override_dir).unwrap();
    fs::write(
        &dependency,
        "export const plus = (a: number, b: number): number => 'bad';",
    )
    .unwrap();
    let refusal = build(true).unwrap_err();
    let actual_file = dependency.canonicalize().unwrap();
    assert!(
        refusal.contains(&format!("{}(1,", actual_file.display())),
        "{refusal}"
    );
    fs::write(
        &helper,
        "export const countLetters = (text: string) => text;",
    )
    .unwrap();
    for release in [false, true] {
        let err = build(release).unwrap_err();
        assert!(
            err.contains("contract-ts-typecheck") && err.contains("app.ts"),
            "{err}"
        );
    }
    fs::write(
        &helper,
        "export function countLetters(x: string) { const n: number = x; return n; }",
    )
    .unwrap();
    let err = admit_plan(&plan, &app, false).unwrap_err();
    assert!(err[0].message.contains("src/count.ts(1,"), "{err:?}");
}

#[test]
fn seeded_store_package_must_be_the_apps_own_library() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path();
    let plan = contract::compile(
        "component App:\n  resource read = loadNote() as shape string\n  view:\n    text read\n",
    )
    .unwrap();
    fs::write(app.join("store.rs"), "").unwrap();
    let check = || admit_plan(&plan, app, false);
    for rust in [
        r#"{"module":["journal-data"]}"#,
        r#"[{"package":"journal-data"}]"#,
        r#"{"module":{"package":"journal-data"}},"rust":null"#,
    ] {
        fs::write(
            app.join("app.json"),
            format!(r#"{{"host":{{"macos":{{"store":true}}}},"rust":{rust}}}"#),
        )
        .unwrap();
        check().expect("only a string at /rust/module/package selects a library");
    }
    fs::write(
        app.join("app.json"),
        r#"{"host":{"macos":{"store":true}},"rust":{"module":{"package":"journal-data"}}}"#,
    )
    .unwrap();
    assert!(check().unwrap_err()[0].message.contains("Cargo.toml"));
    let manifest = app.join("Cargo.toml");
    fs::write(
        &manifest,
        "[package]\nname='other'\nversion='1.0.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    fs::create_dir(app.join("src")).unwrap();
    fs::write(app.join("src/lib.rs"), "").unwrap();
    assert!(check().unwrap_err()[0].message.contains("journal-data"));
    fs::write(
        &manifest,
        "[package]\nname='journal-data'\nversion='1.0.0'\nedition='2021'\n[workspace]\n",
    )
    .unwrap();
    check().unwrap();
    fs::rename(app.join("src/lib.rs"), app.join("src/main.rs")).unwrap();
    assert!(check().unwrap_err()[0].message.contains("library"));
}

const MIXED: &str = r#"component App:
  resource read = loadNote() as shape string
  resource count = countLetters("word") as shape number
  view:
    column:
      text read
      text `${count}`
"#;

#[test]
fn seeded_store_sources_must_partition_the_plan() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path();
    let plan = contract::compile(MIXED).unwrap();
    let mut config = exact_macos::MacosAppConfig::defaults_for("letters");
    config.store = true;
    let build = |config: &exact_macos::MacosAppConfig| {
        exact_macos::calls::compile(&plan, app, config, false, true)
    };
    fs::write(app.join("store.rs"), "").unwrap();
    assert_eq!(build(&config).unwrap(), None);
    config.store_sources = vec!["loadNote".to_owned()];
    assert!(build(&config).unwrap_err().contains("countLetters"));
    fs::write(app.join("app.ts"), "").unwrap();
    for invalid in [vec![], vec!["wrong"], vec!["loadNote", "countLetters"]] {
        let mut bad = config.clone();
        bad.store_sources = invalid.into_iter().map(String::from).collect();
        assert!(build(&bad).unwrap_err().contains("storeSources"));
    }
}

#[test]
fn seeded_mixed_store_and_typescript_must_partition_the_plan() {
    if !has_ts_tools() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let app = root.path();
    let plan = contract::compile(MIXED).unwrap();
    let mut config = exact_macos::MacosAppConfig::defaults_for("letters");
    config.store = true;
    config.store_sources = vec!["loadNote".to_owned()];
    let build = |config: &exact_macos::MacosAppConfig| {
        exact_macos::calls::compile(&plan, app, config, false, true)
    };
    fs::write(app.join("store.rs"), "").unwrap();
    let ts = app.join("app.ts");
    fs::write(
        &ts,
        "export function countLetters(text: string) { return text.length; }",
    )
    .unwrap();
    assert_eq!(evaluate(&plan, build(&config).unwrap().unwrap()), 5.);
    fs::write(
        &ts,
        r#"import type { TypeScriptSources } from "./app.contract";
export function countLetters(text: string) { return text.length; }
type MustBeNative = TypeScriptSources["loadNote"];"#,
    )
    .unwrap();
    let err = build(&config).unwrap_err();
    assert!(
        err.contains("contract-ts-typecheck") && err.contains("loadNote"),
        "{err}"
    );
    fs::write(ts, "export function countLetters(text: string) { return text.length; } export function loadNote(){return 'mine';}").unwrap();
    let err = build(&config).unwrap_err();
    assert!(
        err.contains("contract-ts-exports") && err.contains("loadNote"),
        "{err}"
    );
}

#[cfg(target_os = "macos")]
#[path = "../../../apple/tool/tests/native_views/fixture.rs"]
mod local_fixture;

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds and opens an isolated AppKit app with two local modules"]
fn local_packages_deliver_a_typed_event_and_answer_a_call() {
    let app = tempfile::tempdir().unwrap();
    local_fixture::create(app.path(), "macos");
    let cache = app.path().join(".exact/dev-macos");
    let build = |generation| {
        exact_macos::build::build_or_stamp_dev_host_generation(app.path(), &cache, Some(generation))
    };
    let first = build(1).unwrap();
    let decision = || fs::read(cache.join("host-decision.json")).unwrap();
    let original = decision();
    let receipt = |product: &exact_macos::MacosProduct| {
        fs::read(product.bundle.join("Contents/Resources/ExactModules.json")).unwrap()
    };
    let object = cache.join("work/ExactHost.o");
    let host = fs::read(&object).expect("development must compile the AppKit host separately");
    assert!(!host.is_empty());
    verify_view(app.path(), &first, None, "visible");
    let provider = app.path().join("modules/other/macos/Provider.swift");
    let source = fs::read_to_string(&provider).unwrap();
    fs::write(&provider, "not valid Swift").unwrap();
    let refusal = build(2).unwrap_err();
    assert!(refusal.contains("LocalOther"), "{refusal}");
    assert_eq!(decision(), original);
    fs::write(&provider, source.replace("visible", "updated")).unwrap();
    let edited = build(3).unwrap();
    assert!(fs::read(&object).unwrap() == host);
    assert!(receipt(&edited) != receipt(&first));
    verify_view(app.path(), &edited, None, "updated");
    verify_view(app.path(), &first, None, "visible");
    let report = |bytes: &[u8]| serde_json::from_slice::<serde_json::Value>(bytes).unwrap();
    let before = report(&original);
    let after = report(&decision());
    assert_eq!(before["native_cache"]["scope"], "shared");
    assert_eq!(
        before["native_cache"]["core_slot"].as_str().unwrap().len(),
        64
    );
    assert_eq!(after["native_cache"], before["native_cache"]);
    assert_eq!(after["plan"], edited.plan_digest);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds and opens an isolated AppKit app with a release list worker"]
fn local_packages_deliver_on_the_release_list_worker() {
    let app = tempfile::tempdir().unwrap();
    local_fixture::create(app.path(), "macos");
    exercise(app, None, true);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds a permission-bearing AppKit provider and drives a local press"]
fn local_presenter_receives_only_a_pressed_mutation() {
    presenter(false);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds an AppKit worker and drives a permission-bearing presentation"]
fn local_presenter_receives_a_press_from_the_release_list_worker() {
    presenter(true);
}

#[cfg(target_os = "macos")]
fn presenter(release: bool) {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/camera");
    fs::create_dir_all(dir.join("macos")).unwrap();
    fs::write(
        root.join("app.json"),
        r#"{
      "app":{"id":"test.camera","name":"SDK"},"packages":["local/camera"],
      "grants":["media.camera","auth.redirect"],
      "apple":{"permissions":{"NSCameraUsageDescription":"Scan an item."}},
      "protocol_handlers":[{"protocol":"appauth","url":"/authorize?url=%s"}]
    }"#,
    )
    .unwrap();
    fs::write(
        root.join("app.contract"),
        r#"use scan from "local/camera"
component App:
  mutation answer as shape string
  action capture:
    send answer = scan()
  view:
    column:
      button "Scan" testId="scan" press=capture
"#,
    )
    .unwrap();
    fs::write(
        dir.join("module.contract"),
        "module:\n  requires media.camera\n  requires auth.redirect\n  present scan() -> string\n",
    )
    .unwrap();
    fs::write(dir.join("macos/Provider.swift"),r#"import Foundation
import ExactAppModules
import struct ExactModules.CallContext
final class CameraModule: ExactModule {
  func scan(context: CallContext, args: LocalCamera_ScanArgs) async throws -> String {
    precondition(context.userActivation && context.origin == .userGesture)
    precondition(Bundle.main.object(forInfoDictionaryKey:"NSCameraUsageDescription") as? String == "Scan an item.")
    precondition(Bundle.main.object(forInfoDictionaryKey:"NSMicrophoneUsageDescription") == nil)
    precondition(Bundle.main.object(forInfoDictionaryKey:"ExactAuthenticationSchemes") as? [String] == ["appauth"])
    let result: String = try await self.context.withSDKResult(context,facility:"scan") { reply in
      precondition(reply.send("visible") && !reply.send("duplicate"))
      return {}
    }
    let report=URL(fileURLWithPath: ProcessInfo.processInfo.environment["EXACT_TEST_RESULT"]!)
    try result.write(to: report,atomically:true,encoding:.utf8)
    return result
  }
}
"#).unwrap();
    exercise(app, Some("press:scan"), release);
}

#[cfg(target_os = "macos")]
fn exercise(app: tempfile::TempDir, script: Option<&str>, release: bool) {
    if release {
        let path = app.path().join("app.contract");
        let mut source = fs::read_to_string(&path)
            .unwrap()
            .replace("component App:", "component App:\n  state rows = range(80)");
        source.push_str(r#"      list virtualized=true listStyle="none" width=240 height=160 estimated-item-height=40:
        for i in rows key=`row-${i}`:
          row height=40:
            text `Item ${i}`
"#);
        fs::write(path, source).unwrap();
        let (plan, _) = compile_app_plan(app.path()).unwrap();
        let config = exact_macos::MacosAppConfig::load(app.path()).unwrap();
        assert!(exact_macos::build::select_for_plan(&plan, &config, true).worker_engine);
    }
    let product = exact_macos::build_app(
        app.path(),
        &exact_macos::MacosBuildOptions {
            unsigned: true,
            release,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(product
        .bundle
        .join("Contents/Resources/ExactModules.json")
        .is_file());
    verify_view(app.path(), &product, script, "visible");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds a signed versioned PDFKit framework and loads it in a release app"]
fn embedded_framework_drives_and_retires_a_pdf_view() {
    let app = tempfile::tempdir().unwrap();
    local_fixture::document(app.path(), "macos");
    let product = exact_macos::build_app(
        app.path(),
        &exact_macos::MacosBuildOptions {
            release: true,
            ..Default::default()
        },
    )
    .unwrap();
    local_fixture::verify_document(&product.bundle.join("Contents"));
    verify_view(app.path(), &product, None, "visible");
}

#[cfg(target_os = "macos")]
fn verify_view(
    app: &Path,
    product: &exact_macos::MacosProduct,
    script: Option<&str>,
    expected: &str,
) {
    use std::time::{Duration, Instant};
    let report = app.join("result");
    if report.exists() {
        fs::remove_file(&report).unwrap();
    }
    let mut command = std::process::Command::new(&product.executable);
    if let Some(script) = script {
        command
            .arg("--exact-probe")
            .arg(app.join("probe.json"))
            .args(["--exact-script", script]);
    }
    let mut child = command
        .arg("--exact-background")
        .env("EXACT_TEST_RESULT", &report)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(12);
    while !report.exists() && child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if child.try_wait().unwrap().is_none() {
        child.kill().unwrap();
    }
    child.wait().unwrap();
    assert_eq!(
        std::fs::read_to_string(report).as_deref().ok(),
        Some(expected)
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds a routed app and checks its first typed request"]
fn cold_protocol_link_reaches_the_routed_provider() {
    let app = tempfile::tempdir().unwrap();
    local_fixture::cold_route(app.path(), "macos");
    exercise(app, None, false);
}

#[cfg(target_os = "macos")]
use serde_json::{json, Value};
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../../../apple/tool/tests/carrier/server.rs"]
mod server;

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds a release app and opens an AppKit window"]
fn the_list_worker_reports_a_lost_write_without_retrying() {
    use std::time::Duration;
    let mut server = server::Server::new();
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"component App:
  state rows = range(80)
  mutation saved as shape string
  action go:
    send saved = save()
  task start mount:
    after(100, go)
  view:
    column:
      text match saved { case some(t) => t, case none => "pending" }
      list virtualized=true listStyle="none" width=240 height=160 estimated-item-height=40:
        for i in rows key=`row-${i}`:
          row height=40:
            text `Item ${i}`
"#,
    )
    .unwrap();
    let origin = &server.origin;
    let cases = [
        ("POST", "item"),
        ("PUT", "item"),
        ("DELETE", "item"),
        ("PATCH", "item"),
        ("PUT", ""),
        ("DELETE", ""),
        ("GET", ""),
        ("HEAD", ""),
        ("OPTIONS", ""),
    ];
    let mut expected = Vec::new();
    let mut source = format!(
        r#"import {{ fetch }} from "exact:http";
export const grants = "net.fetch {origin}";
export function save(): string {{
"#
    );
    for (method, body) in cases {
        expected.push(("/save".to_owned(), json!(method), json!(body.as_bytes())));
        expected.push((format!("/error/{method}"), json!("GET"), json!([])));
        source.push_str(&format!(
            r#"  try {{ return fetch("{origin}/save", "{method}", "{body}"); }}
  catch {{ fetch("{origin}/error/{method}"); }}
"#
        ));
    }
    source.push_str("  return 'saved';\n}");
    fs::write(app.path().join("app.ts"), source).unwrap();
    let (plan, _) = compile_app_plan(app.path()).unwrap();
    let config = exact_macos::MacosAppConfig::load(app.path()).unwrap();
    assert!(exact_macos::build::select_for_plan(&plan, &config, true).worker_engine);
    let product = exact_macos::build_app(
        app.path(),
        &exact_macos::MacosBuildOptions {
            unsigned: true,
            release: true,
            ..Default::default()
        },
    )
    .unwrap();
    for _ in 0..3 {
        let mut child = std::process::Command::new(&product.executable)
            .arg("--exact-background")
            .spawn()
            .unwrap();
        let mut calls = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while let Some((path, mut socket)) =
            server.next_within(deadline.saturating_duration_since(std::time::Instant::now()))
        {
            let request = server.received.last().unwrap();
            calls.push((
                path.clone(),
                request["method"].clone(),
                request["body"].clone(),
            ));
            if path.starts_with("/error/") {
                server::Server::answer(&mut socket, 200, b"saved");
                if path == expected.last().unwrap().0 {
                    break;
                }
            }
        }
        if child.try_wait().unwrap().is_none() {
            child.kill().unwrap();
        }
        child.wait().unwrap();
        assert_eq!(calls, expected);
    }
}
