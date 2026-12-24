//! Named arguments that take values: a declared option is never read as a value, and an
//! integer outside its row's range is refused by name. `exact` also holds the resident
//! session mode started in a separate process.
use serde_json::Value;
use std::process::Command;

fn exact(args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(args)
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The first finding's id and message.
fn refused(args: &[&str]) -> (String, String) {
    let e = exact(args);
    let first = &e["findings"][0];
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    (text(&first["id"]), text(&first["message"]))
}

#[test]
fn a_value_bearing_argument_refuses_a_declared_option_as_its_value() {
    let missing = "cli.missing-argument".to_string();
    for option in ["--json", "--strict", "-h", "--text"] {
        let (id, message) = refused(&["type", "title", "--text", option, "--json"]);
        let named = format!("`--text` needs a value; `{option}` is an option");
        assert_eq!((&id, &message), (&missing, &named), "{option}");
    }
    let inline = refused(&["type", "title", "--text=--json", "--json"]);
    assert_eq!(
        inline.0,
        if cfg!(unix) {
            "session.no-app"
        } else {
            "cli.host-unsupported"
        },
        "an inline value is the value: {inline:?}"
    );
}

#[test]
fn an_option_from_another_verb_can_be_literal_text() {
    let args = ["type", "title", "--text", "--device=demo"].map(String::from);
    let (_, request) =
        exact_cli::parse::parse(&exact_cli::grammar(), &args, std::path::Path::new(".")).unwrap();
    assert_eq!(request.string("text"), Some("--device=demo"));
    assert_eq!(request.argv.last().unwrap(), "--device=[redacted]");

    let refusal = exact(&[
        "wait",
        "list",
        "--shows",
        "Ideas",
        "--within",
        "--device=demo",
        "--json",
    ]);
    assert_eq!(refusal["findings"][0]["id"], "cli.argument-malformed");
    assert!(!refusal.to_string().contains("demo"));
}

#[test]
fn signing_values_reach_the_handler_but_stay_out_of_public_output() {
    let args = [
        "build",
        "ios",
        "--device",
        "private-phone",
        "--sign-identity=private=identity",
        "--provisioning-profile",
        "private profile",
        "--json",
    ]
    .map(String::from);
    let (_, request) =
        exact_cli::parse::parse(&exact_cli::grammar(), &args, std::path::Path::new(".")).unwrap();
    assert_eq!(request.string("device"), Some("private-phone"));
    assert_eq!(request.string("sign-identity"), Some("private=identity"));
    assert_eq!(
        request.string("provisioning-profile"),
        Some("private profile")
    );
    assert!(request.flag("json"));
    assert!(!request.input().to_string().contains("private"));
    assert!(!request.argv.join(" ").contains("private"));

    for flags in [
        &["build", "ios", "--device", "--sign-identity=private"][..],
        &["build", "ios", "--device=other", "--device", "private"],
        &["version", "extra", "--device", "private"],
    ] {
        let mut args = flags.to_vec();
        args.push("--json");
        let refusal = exact(&args);
        assert_eq!(refusal["exit_code"], 2);
        assert!(!refusal.to_string().contains("private"));
    }
}

#[cfg(unix)]
#[test]
fn a_non_utf8_device_value_stays_private_in_the_encoding_refusal() {
    use std::os::unix::ffi::OsStringExt;
    let device = std::ffi::OsString::from_vec(b"private-\xff".to_vec());
    let args = ["build".into(), "ios".into(), "--device".into(), device];
    let refusal = exact_cli::run_os(&args, std::path::Path::new("."));
    assert_eq!(refusal.findings[0].id, "cli.argument-encoding");
    assert!(!serde_json::to_string(&refusal)
        .unwrap()
        .contains("private-"));
}

#[test]
fn an_integer_outside_its_range_is_refused_by_name() {
    let malformed = "cli.argument-malformed".to_string();
    let cases: &[(&[&str], &str)] = &[
        (
            &["wait", "list", "--shows", "Ideas", "--within", "-1"],
            "`--within` takes an integer from 0 to 86400000, not `-1`",
        ),
        (
            &["answer", "1", "--failed", "x", "--status", "70000"],
            "`--status` takes an integer from 100 to 599, not `70000`",
        ),
        (
            &["wait", "--settled", "-2", "--within", "10"],
            "`--settled` takes an integer from 0 to 9223372036854775807, not `-2`",
        ),
    ];
    for (args, message) in cases {
        let mut args = args.to_vec();
        args.push("--json");
        assert_eq!(refused(&args), (malformed.clone(), message.to_string()));
    }
}

#[test]
fn release_verbs_report_an_unknown_profile_as_usage() {
    for args in [
        &["build", "android", "--profile", "Preview", "--json"][..],
        &["push", "--profile", "Preview", "--json"],
    ] {
        let envelope = exact(args);
        assert_eq!(envelope["verdict"], "usage", "{envelope}");
        let finding = &envelope["findings"][0];
        assert_eq!(finding["id"], "cli.argument-malformed");
        assert_eq!(finding["actual"], "Preview");
        assert!(finding["message"].as_str().unwrap().contains("app-store"));
    }
}

#[test]
#[cfg(unix)]
fn exact_holds_the_session_mode() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_exact"))
        .arg("--session")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "usage: exact --session <app> <dir>"
    );
}

fn installed(args: &[impl AsRef<std::ffi::OsStr>]) -> (i32, Value) {
    let tmp = tempfile::tempdir().unwrap();
    let core = tmp.path().join("core");
    std::fs::create_dir(&core).unwrap();
    let bin = format!("bin/exact{}", std::env::consts::EXE_SUFFIX);
    let manifest = serde_json::json!({"version":2,"commit":"a".repeat(40),"target":exact_toolchain::TARGET,"component":"core","files":{bin:{"sha256":"a".repeat(64),"bytes":1,"executable":true}},"parts":{}});
    std::fs::write(core.join("manifest.json"), manifest.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(args)
        .arg("--json")
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello"))
        .env("EXACT_TOOLCHAIN_ROOT", &core)
        .env("CHROME", tmp.path().join("missing-browser"))
        .env("EXACT_TOOLCHAIN_ORIGIN", "origin must never be contacted")
        .output()
        .unwrap();
    let envelope = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    (output.status.code().unwrap(), envelope)
}

#[test]
fn seeded_windows_hello_plan_requires_a_source_build() {
    let out = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_exact"));
    command
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/hello"))
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .args(["build", "windows", "--plan", "--json", "--out"])
        .arg(out.path());
    let plan = |cmd: &mut Command| {
        let output = cmd.output().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(output.status.success(), "{value}");
        value["result"].clone()
    };
    let missing = plan(command.env("PATH", out.path()));
    assert_eq!(missing["state"], "blocked", "{missing}");
    let needs_cargo = |result: &Value| {
        result["blockers"].as_array().unwrap().iter().any(|b| {
            let why = b.as_str().unwrap();
            why.contains("Cargo") && why.contains("PATH")
        })
    };
    assert!(needs_cargo(&missing), "{missing}");

    let result = plan(command.env("PATH", std::env::var_os("PATH").unwrap()));
    assert!(!needs_cargo(&result), "{result}");
    if cfg!(all(windows, target_arch = "x86_64", target_env = "msvc")) {
        assert_eq!(result["state"], "prepared", "{result}");
    }
    assert_eq!(result["distributable"], false);
    assert_eq!(result["signed"], false);
    assert_eq!(result["permits_native_code_ota"], false);
    assert!(result["plan_digest"]
        .as_str()
        .is_some_and(|s| s.len() == 64));
    command.arg("--release");
    assert_eq!(plan(&mut command)["state"], "blocked");
    assert_eq!(out.path().read_dir().unwrap().count(), 0);
}

#[test]
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
#[ignore = "requires an offline Windows source build with Cargo and MSVC"]
fn windows_hello_runs_alone_with_the_admitted_plan() {
    let out = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_exact"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/hello"))
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .args(["build", "windows", "--json", "--out"])
        .arg(out.path())
        .output()
        .unwrap();
    let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{receipt}");
    let exe = out.path().join("Hello.exe");
    assert_eq!(out.path().read_dir().unwrap().count(), 1);
    let image = std::fs::read(&exe).unwrap();
    assert_eq!(
        receipt["artifacts"][0]["revision"],
        exact_toolchain::digest(&image)
    );
    assert_eq!(receipt["artifacts"][0]["bytes"], image.len());
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("app.plan"), b"stale").unwrap();
    let verify = Command::new(exe)
        .current_dir(elsewhere.path())
        .arg("--verify")
        .output()
        .unwrap();
    assert!(verify.status.success());
    assert_eq!(
        verify.stdout,
        contract::compile_native(include_str!("../../apps/hello/app.contract"))
            .unwrap()
            .encode()
    );
}

#[test]
fn seeded_windows_installed_build_never_publishes() {
    let (code, plan) = installed(&["build", "windows", "--plan"]);
    assert_eq!(code, 0, "{plan}");
    assert_eq!(plan["result"]["state"], "blocked");
    assert!(plan["result"]["blockers"][0]
        .as_str()
        .unwrap()
        .contains("Installed"));
    let (code, refusal) = installed(&["build", "windows"]);
    assert_eq!(code, 1, "{refusal}");
    assert_eq!(refusal["artifacts"], serde_json::json!([]));
    for option in [["--profile", "enterprise"], ["--sign-identity", "test"]] {
        assert_eq!(installed(&["build", "windows", option[0], option[1]]).0, 2);
    }
}

#[test]
fn an_installed_web_build_plan_needs_no_browser() {
    let (code, plan) = installed(&["build", "web", "--plan"]);
    assert_eq!(code, 0, "{plan}");
    assert_eq!(plan["artifacts"], serde_json::json!([]));
}

#[test]
fn an_installed_browser_open_refuses_absence_in_its_envelope_before_fetch() {
    let (code, envelope) = installed(&["open", "web", "/"]);
    assert_eq!(code, 2);
    let finding = &envelope["findings"][0];
    assert_eq!(finding["id"], "cli.host-unsupported");
    let missing = if cfg!(unix) {
        "CHROME"
    } else {
        "Unix app session"
    };
    assert!(finding["message"].as_str().unwrap().contains(missing));
}

#[test]
#[cfg(unix)]
fn installed_web_tests_check_steps_before_requiring_browser_parts() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("screen.test.contract");
    std::fs::write(
        &file,
        r#"test "refused"
  tap "go"
  type "search" key "Escape"
test "needs browser"
  tap "go"
"#,
    )
    .unwrap();
    let (code, out) = installed(&["test", "web", file.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    let tests = &out["result"]["tests"];
    assert!(tests[0]["unknown"].as_str().unwrap().contains("Escape"));
    assert!(tests[1]["unknown"].as_str().unwrap().contains("CHROME"));
    for row in tests.as_array().unwrap() {
        assert_eq!(row["inputs"], serde_json::json!([]));
        assert!(row["checkpoint"].is_null());
    }
}

#[test]
#[cfg(unix)]
fn installed_preflight_refuses_non_utf8_before_selecting_parts() {
    use std::os::unix::ffi::OsStringExt;
    let path = std::ffi::OsString::from_vec(vec![b'/', 255]);
    let (_, envelope) = installed(&["open".into(), "web".into(), path]);
    assert_eq!(envelope["findings"][0]["id"], "cli.argument-encoding");
}

#[test]
#[cfg(unix)]
fn renamed_executable_starts_and_verifies_sessions_without_an_alias() {
    use std::io::BufRead;
    use std::process::{Child, Stdio};
    struct Resident(Child, std::path::PathBuf);
    impl Drop for Resident {
        fn drop(&mut self) {
            let _ = exact_session::close(&self.1);
            let _ = self.0.wait();
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("app");
    exact_session::copy_app(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello"),
        &app,
    )
    .unwrap();
    let binary = tmp.path().join("combined-tool");
    std::fs::copy(env!("CARGO_BIN_EXE_exact"), &binary).unwrap();
    let verified = Command::new(&binary)
        .args(["verify", "--json"])
        .current_dir(&app)
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .output()
        .unwrap();
    let closed = Command::new(&binary)
        .arg("close")
        .current_dir(&app)
        .output()
        .unwrap();
    assert!(
        verified.status.success(),
        "{}",
        String::from_utf8_lossy(&verified.stdout)
    );
    assert!(closed.status.success());
    assert!(!tmp.path().join("exact-session").exists());
    let dir = exact_session::default_dir(&app).unwrap();
    let child = Command::new(&binary)
        .arg("--session")
        .args([&app, &dir])
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut resident = Resident(child, dir);
    let mut line = String::new();
    std::io::BufReader::new(resident.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), "ready");
    assert!(!tmp.path().join("exact-session").exists());
}

#[cfg(windows)]
#[test]
fn source_web_builds_explain_relative_paths_without_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    for file in ["app.contract", "app.json"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../apps/hello")
            .join(file);
        std::fs::copy(path, tmp.path().join(file)).unwrap();
    }
    for args in [
        &["build", "web", "--out", r".\site"][..],
        &["why", r".\site"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(args)
            .arg("--json")
            .current_dir(tmp.path())
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .output()
            .unwrap();
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(output.status.success(), "{args:?} {result}");
    }
    for args in [&["why", "some-id"][..], &["verify"]] {
        let (code, result) = installed(args);
        assert_eq!(code, 2);
        assert_eq!(result["findings"][0]["id"], "cli.host-unsupported");
    }
}
