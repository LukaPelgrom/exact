use super::*;
use serde_json::json;

const APP: &str = r#"routes nav:
  home "/"
component App:
  resource a = count() as shape number else empty()
  view:
    text `${a}`
"#;

fn findings(dir: &Path, args: &[&str]) -> Vec<String> {
    let args = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    exact_cli::run(&args, dir)
        .findings
        .into_iter()
        .map(|d| d.message)
        .collect()
}

fn refused(dir: &Path, host: &str, reason: &str) {
    let check = findings(dir, &["check", host]);
    let build = findings(dir, &["build", host, "--plan"]);
    assert!(
        check
            .iter()
            .any(|s| s.contains(reason) && build.contains(s)),
        "{host} expected {reason:?}, check {check:?}, build {build:?}"
    );
}

#[test]
fn seeded_data_actor_admission() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let write = |path: &str, text: &str| fs::write(dir.join(path), text).unwrap();
    let manifest = |actor: serde_json::Value| {
        write(
            "app.json",
            &json!({
                "name": "Counter", "app":{"id":"com.example.counter","name":"Counter"},
                "dataActor": actor
            })
            .to_string(),
        )
    };
    write("app.contract", APP);
    write("app.ts", "export function count() { return 1 }");
    let actor = json!({"scope":"session-reset","sources":["count"]});
    for bad in [
        json!({"scope":"session","sources":["count"]}),
        json!({"scope":"session-login","sources":["count"]}),
        json!({"scope":"session-reset","sources":"count"}),
        json!({"scope":"session-reset","sources":["count"],"extra":true}),
        json!({"sources":["count"]}),
        json!({"scope":"session-reset","sources":[]}),
        json!({"scope":"session-reset","sources":["count","other"]}),
        json!({"scope":"session-reset","sources":["count","count"]}),
        json!({"scope":"session-reset","sources":["missing"]}),
    ] {
        manifest(bad);
        refused(dir, "ios", "dataActor");
    }
    manifest(actor.clone());
    for host in ["android", "web", "linux"] {
        refused(dir, host, "standalone");
    }
    write(
        "app.contract",
        &APP.replace("home \"/\"", "home \"/\" render=build"),
    );
    refused(dir, "ios", "render=build");
    write(
        "app.contract",
        &APP.replace(
            "component App:",
            "source count() -> number:\n  url \"https://example.org/\"\ncomponent App:",
        ),
    );
    refused(dir, "ios", "app source");
    fs::create_dir_all(dir.join("modules/localdata")).unwrap();
    write(
        "modules/localdata/module.contract",
        "module:\n  stream count: number latest-value\n",
    );
    write(
        "app.json",
        &json!({
            "name":"Counter", "app":{"id":"com.example.counter","name":"Counter"},
            "packages":["local/localdata"],"dataActor":actor
        })
        .to_string(),
    );
    write(
        "app.contract",
        &format!("use count from \"local/localdata\"\n{APP}"),
    );
    refused(dir, "ios", "app source");
    manifest(actor.clone());
    write("app.contract", APP);
    fs::remove_file(dir.join("app.ts")).unwrap();
    write("app.ibc", "stale");
    refused(dir, "ios", "app.ts");
    write("app.ts", "export function count() { return 1 }");
    let resident =
        exact_apple_tool::build::resident::Resident::preflight("actor", dir).unwrap_err();
    assert!(resident.outcome().findings[0]
        .message
        .contains("standalone"));
    write("app.json", &json!({
        "name":"Counter", "app":{"id":"com.example.counter","name":"Counter"},
        "dataActor":actor, "background_tasks":[{"id":"counter","kind":"refresh","handler":"count"}]
    }).to_string());
    write("app.contract", &APP.replace("shape number", "shape string"));
    write("app.ts", "export function count() { return 'ready' }");
    for host in ["ios", "macos"] {
        refused(dir, host, "separate background handler");
    }
    write("app.ts", "export function count() { return 1 }");
    let account = include_str!("../../../contract/tests/fixtures/account/app.contract");
    let mut config: serde_json::Value = serde_json::from_str(include_str!(
        "../../../contract/tests/fixtures/account/app.json"
    ))
    .unwrap();
    config["dataActor"] = actor.clone();
    write("app.json", &config.to_string());
    write(
        "app.contract",
        &account.replace(
            "  resource account",
            "  resource a = count() as shape number else empty()\n  resource account",
        ),
    );
    refused(dir, "ios", "standalone");
    exact_js_ts_build::Tools::resolve().expect("install the TypeScript build tools");
    manifest(actor.clone());
    write("app.contract", APP);
    for host in ["ios", "macos"] {
        assert_eq!(findings(dir, &["check", host]), Vec::<String>::new());
        assert!(findings(dir, &["build", host, "--plan"]).is_empty());
        for mode in [
            &["--release"][..],
            &["--host-pack", "pack"],
            &["--profile", "app-store"],
            &["--profile", "app-drop"],
        ] {
            let check = findings(dir, &[&["check", host][..], mode].concat());
            let build = findings(dir, &[&["build", host, "--plan"][..], mode].concat());
            assert!(
                check.iter().any(|s| s.contains("physical iPhone")
                    && s.contains("exact build ios --sdk simulator")
                    && build.contains(s)),
                "{check:?} {build:?}"
            );
        }
    }
    let default = exact_cli::run(&["build", "ios", "--plan"].map(String::from), dir);
    assert_eq!(default.result["sdk"], "simulator");
    for mode in [
        &["--sdk", "device"][..],
        &["--sdk", "simulator", "--unsigned"],
    ] {
        let check = findings(dir, &[&["check", "ios"][..], mode].concat());
        let build = findings(dir, &[&["build", "ios", "--plan"][..], mode].concat());
        assert!(
            check
                .iter()
                .any(|s| s.contains("--unsigned") && build.contains(s)),
            "{check:?} {build:?}"
        );
    }
    for mode in [
        &["--sdk", "simulator"][..],
        &["--sdk", "device", "--unsigned"],
    ] {
        assert!(findings(dir, &[&["check", "ios"][..], mode].concat()).is_empty());
        let args = [&["build", "ios", "--plan"][..], mode]
            .concat()
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>();
        let out = exact_cli::run(&args, dir);
        assert_eq!(
            out.result["build_mode"], "local-xcode",
            "{:?}",
            out.findings
        );
        assert_eq!(out.result["sdk"], mode[1]);
        assert_eq!(out.result["stampable"], false);
    }
    let mut configured: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("app.json")).unwrap()).unwrap();
    configured["env"] = json!(["EXACT_TEST_ACTOR_START"]);
    write("app.json", &configured.to_string());
    write(".env", "EXACT_TEST_ACTOR_START=0");
    write("app.ts", "let n = Number(import.meta.env.EXACT_TEST_ACTOR_START); export function count() { return ++n }");
    for host in ["ios", "macos"] {
        assert!(findings(dir, &["check", host]).is_empty());
        assert!(findings(dir, &["build", host, "--plan"]).is_empty());
    }
    #[cfg(windows)]
    {
        let run = |args: &[&str]| {
            let args = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            exact_cli::run(&args, dir)
        };
        let plan = run(&["build", "ios", "--plan"]);
        assert_eq!(plan.result["state"], "blocked");
        // A module that cannot compile shows that no TypeScript tool ran first.
        write("app.ts", "export function invalid(");
        let built = run(&["build", "ios"]);
        let release = run(&["build", "ios", "--release"]);
        assert!(release.findings[0].message.contains("physical iPhone"));
        assert_eq!(built.findings[0].id, "build.host-unavailable");
        assert_eq!(built.findings[0].message, plan.result["blockers"][0]);
        assert!(!dir.join(".exact").exists());
    }
    manifest(actor);
    write("app.ts", "export function other() { return 1 }");
    refused(dir, "ios", "count");
    assert!(findings(dir, &["check"])
        .iter()
        .any(|s| s.contains("count")));
    for expr in [
        "fetch('/')",
        "new WebSocket('/')",
        "new EventSource('/')",
        "setTimeout(()=>1,0)",
        "setInterval(()=>1,0)",
        "clearTimeout(0)",
        "clearInterval(0)",
    ] {
        write(
            "app.ts",
            &format!("export function count() {{ {expr}; return 1 }}"),
        );
        refused(
            dir,
            "ios",
            expr.trim_start_matches("new ").split('(').next().unwrap(),
        );
    }
}

#[test]
fn seeded_data_actor_hostless_rejects_stateless_execution() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join("app.contract"),
        r#"routes nav:
  home "/"
component App:
  state step = 0
  resource a = count(step) as shape number else empty()
  action next:
    step = step + 1
  view:
    column:
      text `Count ${a}` testId="answer"
      button "Next" press=next testId="next"
"#,
    )
    .unwrap();
    fs::write(
        dir.join("app.ts"),
        "let n = 0; export function count(step: number) { return ++n }",
    )
    .unwrap();
    fs::write(
        dir.join("app.test.contract"),
        r#"test "second call":
  clock settle
  expect text "answer" == "Count 1"
  tap "next"
  clock settle
  expect text "answer" == "Count 1"
"#,
    )
    .unwrap();
    assert!(findings(dir, &["test"]).is_empty());
    let manifest = json!({
        "name":"Counter", "app":{"id":"com.example.counter","name":"Counter"},
        "dataActor":{"scope":"session-reset","sources":["count"]}
    });
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    let reasons = findings(dir, &["test"]);
    assert!(
        reasons.iter().any(|s| s.contains("dataActor")),
        "{reasons:?}"
    );
}

#[test]
fn seeded_data_actor_product_admission() {
    use exact_apple_stamp::{
        classify::{classify, ClassifyRequest},
        plist::BundleOverrides,
    };
    use exact_apple_tool::build::{build_path, Options};
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let path = dir.join("app.contract");
    let mut manifest = json!({
        "app":{"id":"com.example.counter", "name":"Counter"},
        "dataActor":{"scope":"session-reset","sources":["count"]}
    });
    let write = |m: &serde_json::Value| fs::write(dir.join("app.json"), m.to_string()).unwrap();
    write(&manifest);
    fs::write(&path, APP).unwrap();
    fs::write(dir.join("app.ts"), "export function count() { return 1 }").unwrap();
    let stamp = classify(&ClassifyRequest {
        app_dir: dir,
        overrides: BundleOverrides::default(),
        sdk: SdkTarget::Simulator,
        host_target: Target::parse(TARGET).unwrap(),
        host_env: Default::default(),
        development_host: None,
    })
    .unwrap_err();
    assert!(stamp.message.contains("dataActor"), "{stamp:?}");
    let tool_refuses = |development| {
        let options = Options {
            simulator: true,
            development,
            reference: false,
        };
        let error = build_path(options, "counter", &path, true)
            .unwrap_err()
            .outcome();
        assert!(
            error
                .findings
                .iter()
                .any(|d| d.message.contains("dataActor")),
            "{:?}",
            error.findings
        );
    };
    // Stop before linking if a release path skips admission.
    fs::write(dir.join("app.ts"), "export function invalid(").unwrap();
    tool_refuses(false);
    #[cfg(target_os = "macos")]
    {
        let options = exact_macos::MacosBuildOptions {
            release: true,
            ..Default::default()
        };
        let why = exact_macos::build_app(dir, &options).unwrap_err();
        assert!(why.contains("dataActor"), "{why}");
    }
    fs::write(dir.join("app.ts"), "export function count() { return 1 }").unwrap();
    manifest["worlds"] = json!({"world":"exact-game-vector-swarm"});
    write(&manifest);
    refused(dir, "ios", "standalone");
    fs::write(dir.join("app.ts"), "export function invalid(").unwrap();
    tool_refuses(true);
    fs::write(dir.join("app.ts"), "export function count() { return 1 }").unwrap();
    manifest.as_object_mut().unwrap().remove("worlds");
    write(&manifest);
    fs::create_dir(dir.join("data")).unwrap();
    fs::write(dir.join("data/Cargo.toml"), "").unwrap();
    fs::write(
        &path,
        APP.replace(
            "    text `${a}`",
            "    column:\n      text `${a}`\n      canvas surface=world() width=100 height=100",
        ),
    )
    .unwrap();
    refused(dir, "ios", "standalone");
    fs::remove_file(dir.join("data/Cargo.toml")).unwrap();
    manifest["host"] = json!({"macos":{"store":true,"storeSources":["count"]}});
    write(&manifest);
    fs::write(dir.join("store.rs"), "").unwrap();
    fs::write(
        &path,
        APP.replace(
            "  view:",
            "  resource b = other() as shape number else empty()\n  view:",
        )
        .replace("`${a}`", "`${a} ${b}`"),
    )
    .unwrap();
    fs::write(dir.join("app.ts"), "export function other() { return 1 }").unwrap();
    refused(dir, "macos", "native provider");
}
