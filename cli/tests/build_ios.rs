//! End-to-end CLI tests for `exact build ios [--plan] [--unsigned]` including
//! stdout envelope purity, stderr NDJSON step events, and zero-download `--plan`
//! (`LLP 1242` D3, D4, D6).

use exact_apple_stamp::host_manifest::{sha256_hex, HostPackManifest, HOST_MANIFEST_REL_PATH};
use exact_apple_stamp::SdkTarget;
use exact_toolchain_api::{Target, TARGET};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

const COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";

fn exact_bin() -> &'static str {
    env!("CARGO_BIN_EXE_exact")
}

#[cfg(target_os = "macos")]
fn dev_ios_fixture() -> TempDir {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    let app = dir.path();
    make_app_with_domains(app, &[]);
    fs::write(
        app.join("app.contract"),
        r#"component App:
  state got = ""
  action took(e: DragEvent):
    got = "dropped"
  view:
    view drop=took dropAccept="x-exact/item" aria-label="Slot":
      text got
"#,
    )
    .unwrap();
    let xcrun = app.join("xcrun");
    fs::write(
        &xcrun,
        r#"#!/bin/sh
test "$*" = "simctl list devices available -j" || exit 1
echo '{"devices":{"SimRuntime.iOS-18-0":[{"udid":"probe","name":"iPhone"}]}}'
"#,
    )
    .unwrap();
    fs::set_permissions(xcrun, fs::Permissions::from_mode(0o755)).unwrap();

    dir
}

#[cfg(target_os = "macos")]
fn dev_ios(app: &Path, sim: &str) -> Command {
    let mut dev = Command::new(exact_bin());
    dev.current_dir(app)
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env("EXACT_APPLE_TOOLS", app)
        .env("CARGO_NET_OFFLINE", "true")
        .args(["dev", "ios", "--sim", sim, "--json"]);
    dev
}

#[cfg(target_os = "macos")]
#[test]
fn dev_ios_once_reaches_the_resident_build_for_a_native_drop_target() {
    let dir = dev_ios_fixture();
    let app = dir.path();
    fs::create_dir(app.join(".exact")).unwrap();
    let saved = app.join(".exact/simulator");
    fs::write(&saved, "previous\n").unwrap();

    // Stop at the resident host build without requiring Xcode or the network.
    let cache = TempDir::new().unwrap();
    let output = dev_ios(app, "probe")
        .env("CARGO_HOME", cache.path())
        .arg("--once")
        .output()
        .unwrap();
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(3), "{result}");
    let finding = &result["findings"][0];
    assert_eq!(finding["id"], "dev.refused");
    assert!(finding["expected"].is_null());
    let message = finding["message"].as_str().unwrap();
    assert!(message.contains("cargo fetch --locked"), "{message}");
    assert_eq!(fs::read_to_string(saved).unwrap(), "previous\n");
    assert!(!app.join(".exact/dev-web").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn dev_ios_once_preserves_the_simulator_selection_hint() {
    let dir = dev_ios_fixture();
    let output = dev_ios(dir.path(), "missing")
        .arg("--once")
        .output()
        .unwrap();
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(3), "{result}");
    let finding = &result["findings"][0];
    assert_eq!(finding["id"], "dev.refused");
    assert_eq!(finding["expected"], "--sim <udid|name>");
    assert!(!dir.path().join(".exact/simulator").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn dev_ios_identifies_both_web_build_results() {
    let dir = dev_ios_fixture();
    let app = dir.path();
    // A missing simulator ends the foreground command after the first web report.
    let check = |report: &str| {
        let output = dev_ios(app, "missing")
            .args(["--port", "0"])
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(3), "{stderr}");
        assert!(
            stderr.contains(&format!("exact dev (web): {report} (")),
            "{stderr}"
        );
    };
    check("build failed");
    make_app_with_domains(app, &[]);
    check("built");
}

fn make_app(dir: &Path) {
    make_app_with_domains(dir, &["applinks:example.org"]);
}

fn make_app_with_domains(dir: &Path, domains: &[&str]) {
    fs::write(
        dir.join("app.contract"),
        "component Hello\n  view\n    text \"Hello world\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("app.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "name": "Hello",
            "short_name": "Hello",
            "app": { "id": "com.exact.hello", "name": "Hello", "version": "1.2.0" },
            "host": { "ios": { "minimumOS": "17.0", "deviceFamily": ["iphone", "ipad"], "associatedDomains": domains } },
            "deploy": { "store": { "ios": "0" } }
        }))
        .unwrap(),
    )
    .unwrap();
}

/// The signer needs space for a load command before the first section and a
/// trailing `__LINKEDIT` segment for the signature.
fn macho_segment(
    name: &[u8],
    address: u64,
    offset: u64,
    filesize: u64,
    protection: u32,
    sections: u32,
) -> Vec<u8> {
    let mut segment = Vec::new();
    segment.extend(0x19u32.to_le_bytes());
    segment.extend((72 + 80 * sections).to_le_bytes());
    segment.extend(name);
    segment.resize(segment.len() + 16 - name.len(), 0);
    segment.extend(address.to_le_bytes());
    segment.extend(0x4000u64.to_le_bytes());
    segment.extend(offset.to_le_bytes());
    segment.extend(filesize.to_le_bytes());
    segment.extend(7u32.to_le_bytes());
    segment.extend(protection.to_le_bytes());
    segment.extend(sections.to_le_bytes());
    segment.extend(0u32.to_le_bytes());
    segment
}

fn host_executable(sdk: SdkTarget, signed: bool) -> Vec<u8> {
    const TEXT_OFFSET: usize = 512;
    const CODE: [u8; 4] = [0x1f, 0x20, 0x03, 0xd5];
    let code = CODE.len() * 16;
    let size = TEXT_OFFSET + code;
    let mut bytes = Vec::new();
    let platform = match sdk {
        SdkTarget::Device => 2,
        SdkTarget::Simulator => 7,
    };
    let mut commands = vec![0x32u32, 24, platform, 0, 0, 0];
    if signed {
        commands.extend([0x1d, 16, 0, 0]);
    }
    let size_of_commands = 224 + 4 * commands.len() as u32;
    for value in [
        0xfeedfacfu32,
        0x0100_000c,
        0,
        2,
        3 + u32::from(signed),
        size_of_commands,
        0,
        0,
    ] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(macho_segment(
        b"__TEXT",
        0x1_0000_0000,
        0,
        size as u64,
        5,
        1,
    ));
    bytes.extend(b"__text");
    bytes.resize(bytes.len() + 10, 0);
    bytes.extend(b"__TEXT");
    bytes.resize(bytes.len() + 10, 0);
    bytes.extend((0x1_0000_0000u64 + TEXT_OFFSET as u64).to_le_bytes());
    bytes.extend((code as u64).to_le_bytes());
    for value in [TEXT_OFFSET as u32, 2, 0, 0, 0x8000_0400, 0, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(macho_segment(
        b"__LINKEDIT",
        0x1_0000_4000,
        size as u64,
        0,
        1,
        0,
    ));
    bytes.extend(commands.into_iter().flat_map(u32::to_le_bytes));
    bytes.resize(TEXT_OFFSET, 0);
    for _ in 0..16 {
        bytes.extend(CODE);
    }
    bytes
}

fn make_host_pack(dir: &Path, sdk: SdkTarget) {
    let exec_bytes = host_executable(sdk, false);
    let mut manifest = HostPackManifest::default_for(sdk);
    manifest.commit = COMMIT.into();
    let template = &mut manifest.hosts[0];
    let bundle_dir = dir.join(&template.bundle_dir);
    fs::create_dir_all(&bundle_dir).unwrap();
    let exec_path = bundle_dir.join(&template.executable_name);
    fs::write(&exec_path, &exec_bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exec_path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    template.executable_sha256 = sha256_hex(&exec_bytes);
    template.host_bytes = exec_bytes.len() as u64;
    let path = dir.join(HOST_MANIFEST_REL_PATH);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
}

#[test]
fn build_ios_plan_classifies_in_process_without_download_or_checkout() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env_remove("EXACT_TOOLCHAIN_ORIGIN")
        .env_remove("EXACT_REMOTE_IOS_HOST")
        .args(["build", "ios", "--plan", "--json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(env["verdict"], "pass");
    assert_eq!(env["result"]["flavor"], "development");
    assert_eq!(env["result"]["stampable"], true);
    assert_eq!(env["result"]["module_link"], false);
    let mode = match Target::parse(TARGET).unwrap() {
        Target::LinuxX64 | Target::MacArm64 => serde_json::json!("local-stamp"),
        Target::LinuxArm64 | Target::WindowsX64 => serde_json::Value::Null,
    };
    assert_eq!(env["result"].get("build_mode"), Some(&mode));
    assert_eq!(env["result"]["host"]["host_id"], "dev-device");
    assert_eq!(env["result"]["host"]["engine"], "core");
    assert!(env["result"]["entitlements"]
        .as_str()
        .unwrap()
        .contains("<key>get-task-allow</key>"));
}

#[test]
fn seeded_local_plan_requires_a_usable_host_template() {
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    make_app(app.path());
    make_host_pack(pack.path(), SdkTarget::Device);
    let plan = || {
        let output = Command::new(exact_bin())
            .current_dir(app.path())
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .args(["build", "ios", "--plan", "--json", "--host-pack"])
            .arg(pack.path())
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let path = pack.path().join(HOST_MANIFEST_REL_PATH);
    let mut manifest: HostPackManifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let host = &mut manifest.hosts[0];
    let mut plain = host.clone();
    let mut bytes = host_executable(SdkTarget::Device, false);
    let section = 32 + 72; // mach_header_64 and segment_command_64
    bytes[section..section + 16].copy_from_slice(b"__entitlements\0\0");
    fs::write(pack.path().join(&host.bundle_dir).join("Hello"), &bytes).unwrap();
    host.executable_sha256 = sha256_hex(&bytes);
    plain.id = "clean".into();
    plain.bundle_dir = "apple/clean/Hello.app".into();
    let bundle = pack.path().join(&plain.bundle_dir);
    fs::create_dir_all(&bundle).unwrap();
    fs::write(
        bundle.join("Hello"),
        host_executable(SdkTarget::Device, false),
    )
    .unwrap();
    manifest.hosts.push(plain);
    fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    assert_eq!(plan()["result"]["host"]["host_id"], "clean");
    fs::write(bundle.join("hidden"), &bytes).unwrap();
    assert!(plan()["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("hidden"));
    assert!(!app.path().join(".exact/build").exists());
}

#[test]
fn build_ios_plan_identifies_an_invalid_toolchain_root() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .env("EXACT_TOOLCHAIN_ROOT", app.path())
        .args(["build", "ios", "--plan", "--json"])
        .output()
        .unwrap();
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(3), "{env}");
    let finding = &env["findings"][0];
    assert_eq!(finding["id"], "build.host-unavailable");
    let message = finding["message"].as_str().unwrap();
    assert!(message.contains("manifest.json") && message.contains("unset EXACT_TOOLCHAIN_ROOT"));
}

#[test]
fn build_ios_unsigned_emits_pure_stdout_envelope_and_stderr_ndjson_events() {
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    make_app(app.path());
    make_host_pack(pack.path(), SdkTarget::Device);

    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .env("PATH", "")
        .env("EXACT_IOS_SIGNER", "missing-signer")
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env_remove("EXACT_TOOLCHAIN_ORIGIN")
        .args([
            "build",
            "ios",
            "--unsigned",
            "--host-pack",
            pack.path().to_str().unwrap(),
            "--out",
            out.path().to_str().unwrap(),
            "--bundle-id",
            "com.example.stamped",
            "--version",
            "3.0.1",
            "--build-number",
            "99",
            "--json",
        ])
        .output()
        .unwrap();
    if cfg!(windows) {
        let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(env["findings"][0]["id"], "build.host-unavailable");
        assert!(env["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains("macOS with Xcode"));
        assert!(output.stderr.is_empty());
        assert!(std::fs::read_dir(out.path()).unwrap().next().is_none());
        return;
    }
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // stdout MUST be strictly one valid JSON envelope.
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(env["verdict"], "pass");
    assert_eq!(env["result"]["signed"], false);
    assert_eq!(env["result"]["distributable"], false);
    assert_eq!(env["result"]["flavor"], "development");
    let bundle = Path::new(env["result"]["bundle"].as_str().unwrap());
    let executable = &HostPackManifest::default_for(SdkTarget::Device).hosts[0].executable_name;
    assert_eq!(
        fs::read(bundle.join(executable)).unwrap(),
        host_executable(SdkTarget::Device, false)
    );
    for name in [
        "entitlements.plist",
        "product.json",
        "embedded.mobileprovision",
    ] {
        assert!(!bundle.join(name).exists(), "{name}");
    }
    let product = fs::read(env["result"]["product_path"].as_str().unwrap()).unwrap();
    let product: serde_json::Value = serde_json::from_slice(&product).unwrap();
    assert_eq!(product["signed"], false);
    let inputs = &product["signing_inputs"];
    assert_eq!(inputs["nested_code"], serde_json::json!([]));
    assert!(inputs["entitlements"]
        .get("keychain-access-groups")
        .is_none());
    assert!(Path::new(env["result"]["entitlements_path"].as_str().unwrap()).is_file());
    assert!(Path::new(env["result"]["cohort_path"].as_str().unwrap()).is_file());
    assert!(Path::new(env["result"]["build_record_path"].as_str().unwrap()).is_file());

    let events = build_events(&output.stderr);
    assert!(
        events.len() >= 8,
        "expected >= 8 start/done build.step events, got {events:?}"
    );
    assert!(events.iter().any(|e| e["step"] == "bundle-assembly"
        && e["phase"] == "done"
        && e["elapsed_ms"].is_u64()));
}

fn build_events(stderr: &[u8]) -> Vec<serde_json::Value> {
    let stderr = std::str::from_utf8(stderr).unwrap();
    let events: Vec<serde_json::Value> = stderr
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid NDJSON event on stderr"))
        .collect();
    assert!(events.iter().all(|e| e["event"] == "build.step"));
    events
}

#[test]
fn build_ios_release_unsigned_is_always_refused() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let output = Command::new(exact_bin())
        .current_dir(app.path())
        .args(["build", "ios", "--release", "--unsigned", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(env["verdict"], "findings");
    assert_eq!(
        env["findings"][0]["id"],
        "build.release-requires-catalogue-link"
    );
}

fn clipboard_app() -> TempDir {
    let app = TempDir::new().unwrap();
    let settings = serde_json::json!({
        "app": {"name":"Diary", "id":"org.example.diary", "version":"2.3.4", "buildNumber":"17"},
        "grants": ["clipboard.write"],
        "protocol_handlers": [{"protocol":"diary","url":"/open?source=%s"}],
        "host": {"ios": {"associatedDomains":["applinks:example.org"]}}
    });
    fs::write(app.path().join("app.json"), settings.to_string()).unwrap();
    fs::write(
        app.path().join("app.contract"),
        r#"component App:
  action copy:
    copyText("Diary")
  view:
    button "Copy" press=copy
"#,
    )
    .unwrap();
    app
}

#[test]
fn seeded_clipboard_link_requires_the_grant_and_a_supported_plan() {
    let app = clipboard_app();
    let plan = |sdk| {
        let args = format!("build ios --sdk {sdk} --plan");
        mobile(app.path(), &args, false)["result"].take()
    };
    for sdk in ["simulator", "device"] {
        let result = plan(sdk);
        assert_eq!(result["stampable"], false);
        assert_eq!(result["module_link"], true, "{result}");
        assert_eq!(result["grants"], serde_json::json!(["clipboard.write"]));
    }
    let modules = app.path().join("modules");
    fs::create_dir(&modules).unwrap();
    assert_eq!(plan("simulator")["module_link"], false);
    fs::remove_dir(modules).unwrap();
    let manifest = app.path().join("app.json");
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    settings["grants"] = serde_json::json!([]);
    fs::write(manifest, settings.to_string()).unwrap();
    let refused = plan("simulator");
    assert_eq!(refused["module_link"], false);
    assert!(refused["native_reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|reason| reason["kind"] == "clipboard_writer_invalid"));
}

#[test]
fn release_plan_derives_metadata_without_opening_a_development_pack() {
    let app = clipboard_app();
    let plan = |extra: &[&str]| {
        let output = Command::new(exact_bin())
            .current_dir(app.path())
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .args([
                "build",
                "ios",
                "--release",
                "--plan",
                "--json",
                "--host-pack",
                "missing",
            ])
            .args(extra)
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let env = plan(&[]);
    assert_eq!(env["verdict"], "pass", "{env}");
    let result = &env["result"];
    assert_eq!(result["stampable"], false);
    assert_eq!(result["distributable"], false);
    assert_eq!(
        result["native_reasons"][0]["kind"],
        "release_requires_catalogue_link"
    );
    assert_eq!(result["native_reasons"].as_array().unwrap().len(), 1);
    assert_eq!(result["grants"], serde_json::json!(["clipboard.write"]));
    assert_eq!(result.get("host"), Some(&serde_json::Value::Null));
    assert_eq!(result.get("symbol_archive"), Some(&serde_json::Value::Null));
    let entitlements = result["entitlements"].as_str().unwrap();
    assert!(entitlements.contains("<string>applinks:example.org</string>"));
    assert!(!entitlements.contains("get-task-allow"));
    let invalid = plan(&["--version", "broken"]);
    assert_eq!(invalid["verdict"], "findings");
    assert!(invalid["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("CFBundleShortVersionString"));
}

fn mobile(app: &Path, args: &str, sdk: bool) -> serde_json::Value {
    let mut command = Command::new(exact_bin());
    command
        .current_dir(app)
        .env("HOME", app)
        .env("PATH", "")
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env("EXACT_TOOLCHAIN_ORIGIN", "http://127.0.0.1:1")
        .env_remove("EXACT_REMOTE_IOS_HOST")
        .env_remove("ANDROID_SDK_ROOT")
        .env_remove("ANDROID_HOME")
        .args(args.split_whitespace());
    if sdk {
        command.env("ANDROID_HOME", app);
    }
    let plain = command.output().unwrap();
    let out = command.arg("--json").output().unwrap();
    assert_eq!(plain.status.code(), out.status.code());
    let env: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        out.status.code().unwrap(),
        env["exit_code"],
        "{args}: {env}"
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&plain.stdout),
        String::from_utf8_lossy(&plain.stderr)
    );
    assert!(!text.contains("exact-symbols-"), "{text}");
    if env["result"]["state"] == "blocked" {
        assert!(text.contains("blocked"), "{text}");
    }
    assert_eq!(env["artifacts"], serde_json::json!([]), "{args}: {env}");
    assert!(!app.join(".exact").exists());
    assert!(!app.join("output").exists());
    env
}

#[cfg(windows)]
#[test]
fn windows_remote_ios_requires_a_worker() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    let run = |host: &str, args: &str| {
        let output = Command::new(exact_bin())
            .current_dir(app.path())
            .env("EXACT_REMOTE_IOS_HOST", host)
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .env("PATH", "")
            .args(args.split_whitespace())
            .arg("--json")
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["exit_code"], output.status.code().unwrap());
        assert_eq!(report["artifacts"], serde_json::json!([]));
        assert!(!app.path().join(".exact").exists());
        report
    };
    let host = "unprobed.invalid";
    let setup = run(host, "setup --check");
    assert_eq!(setup["result"]["targets"]["ios"]["ready"], false, "{setup}");
    assert!(run("  ", "build ios --plan")["result"]["build_mode"].is_null());
    let plan = run(host, "build ios --plan");
    assert_eq!(
        plan["result"]["blockers"][0],
        setup["result"]["targets"]["ios"]["remedy"]
    );
    assert_eq!(plan["result"]["build_mode"], "remote-prebuilt-ios-host");
    assert_eq!(plan["result"]["state"], "blocked");
    let signed = run(host, "build ios");
    assert_eq!(
        signed["findings"][0]["message"],
        plan["result"]["blockers"][0]
    );
    let release = run("", "build ios --release --plan");
    assert!(
        release["result"]["blockers"]
            .as_array()
            .unwrap()
            .contains(&plan["result"]["blockers"][0]),
        "{release}"
    );
    let refused = run(host, "build ios --unsigned");
    assert_eq!(refused["findings"][0]["id"], "build.host-unavailable");
    assert_eq!(
        refused["findings"][0]["message"],
        plan["result"]["blockers"][0]
    );
    let direct = run(host, "build ios --release --profile direct --plan");
    assert_eq!(direct["result"]["state"], "blocked");
    assert!(
        direct["result"]["blockers"][0]
            .as_str()
            .unwrap()
            .contains("macOS with Xcode"),
        "{direct}"
    );
}

#[test]
fn seeded_an_approved_ios_archive_is_checked_offline() {
    let dir = TempDir::new().unwrap();
    let app = dir.path().join("shop");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.contract"),
        "component Shop\n  view\n    text \"Hi\"\n",
    )
    .unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"dev.exact.shop","name":"Shop"}}"#,
    )
    .unwrap();
    let worker = Command::new("python3")
        .args([
            "-I",
            "-B",
            "-c",
            r#"
import sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from mobile_products import Products, release
fixture = Products()
fixture.root = Path(sys.argv[2])
fixture.source = release.source_id(fixture.root / "shop")
root, meta, _, _ = fixture.unsigned_archive()
print(release.seal(root, meta))
"#,
        ])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../toolchain/tests"))
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(worker.status.success(), "{worker:?}");
    let digest = String::from_utf8(worker.stdout).unwrap();
    // The source inventory covers this directory, so the publisher must leave no file in it.
    let scratch = app.join("tmp");
    fs::create_dir(&scratch).unwrap();
    let run = |mode: &[&str], approval: &str| {
        let output = Command::new(exact_bin())
            .current_dir(&app)
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .env_remove("EXACT_WORKER_PUBLIC_KEY")
            .env_remove("EXACT_WORKER_SIGNATURE")
            .env("EXACT_REMOTE_IOS_HOST", "unprobed.invalid")
            .envs(["TMPDIR", "TEMP", "TMP"].map(|name| (name, &scratch)))
            .args(["build", "ios", "--release", "--profile", "app-store"])
            .args(mode)
            .args(["--json", "--store-input", "../ios", "--expect", approval])
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["artifacts"], serde_json::json!([]));
        report
    };
    let plan = |approval: &str| run(&["--plan"], approval);
    let approved = plan(digest.trim());
    assert_eq!(approved["result"]["state"], "prepared", "{approved}");
    assert_eq!(approved["result"]["signed"], false);
    assert_eq!(approved["result"]["store"]["store_qualified"], false);
    let refusal = |approval: &str, reason: &str| {
        let report = plan(approval);
        assert_eq!(report["findings"][0]["id"], "build.producer-unavailable");
        assert!(
            report["findings"][0]["message"]
                .as_str()
                .unwrap()
                .contains(reason),
            "{report}"
        );
    };
    refusal(&"0".repeat(64), "worker approval mismatch");
    if cfg!(windows) {
        // An app that no longer compiles shows that the refusal comes first.
        let source = fs::read(app.join("app.contract")).unwrap();
        fs::write(app.join("app.contract"), "component").unwrap();
        let export = run(&["--out", "../export"], digest.trim());
        fs::write(app.join("app.contract"), source).unwrap();
        let reason = export["findings"][0]["message"].as_str().unwrap();
        assert!(reason.contains("macOS with Xcode"), "{export}");
        // The suggested command is the offline check of this archive.
        let next = export["findings"][0]["fixes"][0]["action"]["argv"]
            .as_array()
            .unwrap();
        let next: Vec<_> = next.iter().map(|arg| arg.as_str().unwrap()).collect();
        assert!(next.contains(&"--plan"), "{export}");
        assert!(next.ends_with(&["--store-input", "../ios", "--expect", digest.trim()]));
        assert!(!dir.path().join("export").exists());
    }
    fs::write(
        app.join("app.contract"),
        "component Shop\n  view\n    text \"Changed\"\n",
    )
    .unwrap();
    refusal(digest.trim(), "source mismatch");
    fs::write(dir.path().join("ios/App.xcarchive/Info.plist"), b"changed").unwrap();
    refusal(digest.trim(), "worker contents changed");
}

#[test]
fn app_drop_release_points_native_previews_to_the_payload_guide() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    fs::write(app.path().join("delivery.json"), "{}").unwrap();
    let preview = mobile(app.path(), "build ios --profile app-drop --plan", false);
    assert_eq!(preview["result"]["stampable"], false);
    let release = mobile(app.path(), "build ios --profile app-drop --release", false);
    let finding = &release["findings"][0];
    assert_eq!(finding["id"], "build.release-requires-catalogue-link");
    let message = finding["message"].as_str().unwrap();
    assert!(message.contains("toolchain/guides/store.md"), "{message}");
    assert!(message.contains("ios-payload"), "{message}");
}

#[test]
fn mobile_plans_admit_the_source_without_running_a_builder() {
    let dir = TempDir::new().unwrap();
    let app = dir.path();
    make_app(app);
    for (host, profile, format) in [
        ("ios", "app-store", "ipa"),
        ("android", "play", "aab"),
        ("android", "direct", "apk"),
    ] {
        let cmd = format!("build {host} --release --profile {profile} --plan --out output");
        let env = mobile(app, &cmd, false);
        assert_eq!(env["verdict"], "pass", "{cmd}: {env}");
        let r = &env["result"];
        assert_eq!(r["state"], "blocked");
        assert_eq!(r["format"], format);
        assert_eq!(r["distributable"], false);
        assert!(r["blockers"].as_array().unwrap().len() >= 1);
        assert!(r["symbol_archive"].is_null());
        if profile == "app-store" || profile == "play" {
            let refusal = mobile(
                app,
                &format!("build {host} --release --profile {profile} --out output"),
                false,
            );
            let finding = &refusal["findings"][0];
            assert_eq!(finding["id"], "build.producer-unavailable", "{refusal}");
            assert_eq!(finding["message"], r["blockers"][0]);
            let repair = format!("exact build {host} --plan --json --release --profile {profile}");
            let argv: Vec<_> = repair.split_whitespace().collect();
            assert_eq!(
                finding["fixes"][0]["action"]["argv"],
                serde_json::json!(argv)
            );
            if host == "ios" {
                assert!(finding["message"]
                    .as_str()
                    .unwrap()
                    .contains("prepared device archive"));
            }
        }
    }
    let device = mobile(app, "build ios --profile app-drop --plan", false);
    assert_eq!(device["verdict"], "pass", "{device}");
    assert_eq!(device["result"]["profile"], "app-drop");
    assert_eq!(device["result"]["distributable"], false);
    let apk = mobile(app, "build android --profile app-drop --plan", true);
    assert_eq!(apk["verdict"], "pass", "{apk}");
    assert_eq!(apk["result"]["profile"], "app-drop");
    assert_eq!(apk["result"]["format"], "apk");
    assert_eq!(apk["result"]["distributable"], false);
    for args in [
        "ios --profile app-drop --sdk simulator",
        "ios --release --profile play",
        "android --release --profile app-store",
        "ios --profile app-store",
        "android --profile play",
        "ios --release --sdk simulator",
        "android --release --sdk device",
        "android --release --profile typo",
    ] {
        let env = mobile(app, &format!("build {args} --plan"), true);
        assert_ne!(env["verdict"], "pass", "{args}");
        assert_ne!(env["exit_code"], 4);
    }
    fs::write(
        app.join("app.contract"),
        "component Bad:\n  view:\n    text missingName\n",
    )
    .unwrap();
    for host in ["ios", "android"] {
        let check = mobile(app, &format!("check {host} app.contract"), false);
        assert_ne!(check["verdict"], "pass");
        for mode in ["--release --plan", "--release"] {
            let env = mobile(app, &format!("build {host} {mode}"), false);
            assert_eq!(env["findings"], check["findings"]);
        }
    }
}

#[test]
fn mobile_refuses_missing_producers_and_empty_pushes() {
    let dir = TempDir::new().unwrap();
    make_app(dir.path());
    for args in [
        "build android",
        "build android --release",
        "push",
        "push --profile app-store",
        "push --stage",
        "push --candidate app.json",
        "push --check --candidate app.json",
        "push --check --recovery app.json",
    ] {
        let env = mobile(dir.path(), args, true);
        assert_ne!(env["verdict"], "pass", "{args}: {env}");
        assert_ne!(env["exit_code"], 4);
        assert!(env["result"].is_null());
    }
}

#[test]
fn store_input_needs_an_independent_approval_and_matching_profile() {
    let dir = TempDir::new().unwrap();
    make_app(dir.path());
    for args in [
        "android --release --profile play --store-input prepared",
        "android --release --profile play --expect abc",
        "ios --release --profile app-store --store-input prepared --expect abc --unsigned",
        "web --store-input prepared --expect abc",
        "android --release --profile direct --store-input prepared --expect abc",
    ] {
        let env = mobile(dir.path(), &format!("build {args} --plan"), false);
        assert_ne!(env["verdict"], "pass", "{args}: {env}");
        assert_ne!(env["exit_code"], 4);
        assert!(
            env["findings"][0]["message"]
                .as_str()
                .unwrap()
                .contains("--store-input"),
            "{env}"
        );
    }
}

#[test]
fn release_is_read_only_until_approval_and_a_fresh_destination() {
    let dir = TempDir::new().unwrap();
    make_app(dir.path());
    for platform in ["android", "ios"] {
        let command = format!("release {platform}");
        let report = mobile(dir.path(), &command, false);
        assert_eq!(report["verdict"], "pass", "{report}");
        assert_eq!(report["result"]["target"], platform);
        assert_eq!(report["result"]["state"], "inspection");
        assert_eq!(report["result"]["signed"], false);
        assert!(report["result"]["store"]["blockers"].is_array());
        for flags in ["--out result", "--store-input source", "--expect abc"] {
            let refused = mobile(dir.path(), &format!("{command} {flags}"), false);
            assert_ne!(refused["verdict"], "pass", "{refused}");
            assert_ne!(refused["exit_code"], 4, "{refused}");
        }
        assert!(!dir.path().join("result").exists());
    }
}

#[test]
fn release_stages_an_approved_export_without_signing_or_uploading() {
    let dir = TempDir::new().unwrap();
    let app = dir.path().join("app");
    let export = dir.path().join("export");
    fs::create_dir(&app).unwrap();
    fs::create_dir(&export).unwrap();
    make_app(&app);
    let blob = b"approved package";
    let mut files = serde_json::Map::new();
    for name in ["app.ipa", "symbols.zip"] {
        fs::write(export.join(name), blob).unwrap();
        files.insert(
            name.into(),
            serde_json::json!({"bytes":blob.len(),"sha256":sha256_hex(blob)}),
        );
    }
    let receipt = serde_json::to_vec(&serde_json::json!({
        "platform":"ios", "product":"ios-archive", "schema":1, "rehearsal":false,
        "id":"com.exact.hello", "version":"1.0", "build":"2", "team":"ABCDEFGHIJ",
        "certificate":"a".repeat(64), "files":files,
    }))
    .unwrap();
    fs::write(export.join("receipt.json"), &receipt).unwrap();
    let destination = serde_json::json!({
        "appId":"com.exact.hello","ascAppId":"123456","appleTeamId":"ABCDEFGHIJ",
        "projectId":"11111111-1111-4111-8111-111111111111","slug":"hello",
        "profileUUID":"22222222-2222-4222-8222-222222222222","certificateSHA256":"a".repeat(64),
    });
    fs::write(dir.path().join("destination.json"), destination.to_string()).unwrap();
    let run = |flags: &str| -> serde_json::Value {
        let output = Command::new(exact_bin())
            .current_dir(&app)
            .args([
                "release",
                "ios",
                "--json",
                "--expect",
                &sha256_hex(&receipt),
            ])
            .args(flags.split_whitespace())
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let flags = "--eas ../destination.json --from-export ../export";
    for bad in [
        "--from-export ../export",
        "--eas ../destination.json",
        &format!("{flags} --store-input ../export"),
        &format!("{flags} --build-number 3"),
    ] {
        let refused = run(&format!("{bad} --out ../submit"));
        assert_ne!(refused["verdict"], "pass", "{refused}");
    }
    let check = run(flags);
    assert_eq!(check["result"]["state"], "inspection", "{check}");
    assert_eq!(check["result"]["store"]["ready"], true);
    assert!(!dir.path().join("submit").exists());
    let stage = format!("{flags} --out ../submit");
    let result = run(&stage);
    assert_eq!(result["result"]["state"], "handoff", "{result}");
    assert_eq!(result["result"]["signed"], false);
    assert_eq!(result["artifacts"].as_array().unwrap().len(), 4);
    assert_eq!(
        result["result"]["store"]["argv"][6],
        "--no-auto-testflight-setup"
    );
    assert_eq!(fs::read(dir.path().join("submit/app.ipa")).unwrap(), blob);
    assert_ne!(run(&stage)["verdict"], "pass");
}

#[test]
fn seeded_device_requires_external_signing_before_publication() {
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    make_app(app.path());
    make_host_pack(pack.path(), SdkTarget::Device);
    for args in [&["--sdk", "device"][..], &[], &["--profile", "app-drop"]] {
        let output = signed_stamp(app.path(), pack.path(), out.path())
            .args(args)
            .output()
            .unwrap();
        let envelope: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let finding = &envelope["findings"][0];
        assert_eq!(output.status.code(), Some(3), "{envelope}");
        assert_eq!(finding["id"], "build.signing-unavailable");
        let why = finding["message"].as_str().unwrap();
        if cfg!(windows) {
            assert!(
                why.contains("macOS with Xcode") && !why.contains("--unsigned"),
                "{why}"
            );
        } else {
            assert!(
                why.contains("--unsigned") && why.contains("externally"),
                "{why}"
            );
        }
        assert!(fs::read_dir(out.path()).unwrap().next().is_none());
    }
}

fn signed_stamp(app: &Path, pack: &Path, out: &Path) -> Command {
    let mut command = Command::new(exact_bin());
    command
        .current_dir(app)
        .env("PATH", "")
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .env_remove("EXACT_TOOLCHAIN_ORIGIN")
        .env_remove("EXACT_APPLE_TOOLS")
        .env_remove("EXACT_IOS_SIGNER")
        .args(["build", "ios", "--json", "--host-pack"])
        .arg(pack)
        .arg("--out")
        .arg(out);
    command
}

#[cfg(target_os = "linux")]
#[test]
fn a_linux_host_refuses_a_missing_signer_or_an_unsigned_result() {
    use std::os::unix::fs::PermissionsExt;

    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    make_app_with_domains(app.path(), &[]);
    make_host_pack(pack.path(), SdkTarget::Simulator);

    let mut command = signed_stamp(app.path(), pack.path(), out.path());
    command.args(["--sdk", "simulator"]);
    let refused = |command: &mut Command, reason: &str| {
        let output = command.output().unwrap();
        let envelope: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(3), "{envelope}");
        assert_eq!(envelope["findings"][0]["id"], "build.signing-unavailable");
        let message = envelope["findings"][0]["message"].as_str().unwrap();
        assert!(message.contains(reason), "{message}");
        assert!(fs::read_dir(out.path()).unwrap().next().is_none());
    };
    refused(&mut command, "EXACT_IOS_SIGNER");

    let signer = app.path().join("rcodesign");
    fs::write(&signer, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&signer, fs::Permissions::from_mode(0o755)).unwrap();
    refused(command.env("EXACT_IOS_SIGNER", &signer), "CodeResources");
    fs::write(
        &signer,
        "#!/bin/sh\necho progress\necho 'fixture refused' >&2\nexit 7\n",
    )
    .unwrap();
    refused(&mut command, "fixture refused");
}

#[cfg(target_os = "linux")]
fn rcodesign_on_path() -> Option<std::path::PathBuf> {
    std::env::var_os("EXACT_RCODESIGN_TEST")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|dir| dir.join("rcodesign"))
                .find(|candidate| candidate.is_file())
        })
}

#[cfg(target_os = "linux")]
fn signature_info(rcodesign: &Path, executable: &Path) -> String {
    let info = Command::new(rcodesign)
        .arg("print-signature-info")
        .arg(executable)
        .output()
        .unwrap();
    assert!(info.status.success(), "{info:?}");
    String::from_utf8(info.stdout).unwrap()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stamped_simulator_bundle_is_signed_without_device_entitlements() {
    #[cfg(target_os = "linux")]
    let Some(rcodesign) = rcodesign_on_path() else {
        eprintln!("skipping signature inspection, set EXACT_RCODESIGN_TEST or install rcodesign");
        return;
    };
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    make_app_with_domains(app.path(), &[]);
    make_host_pack(pack.path(), SdkTarget::Simulator);
    let mut command = signed_stamp(app.path(), pack.path(), out.path());
    command.args(["--sdk", "simulator"]);
    #[cfg(target_os = "linux")]
    command.env("EXACT_IOS_SIGNER", &rcodesign);
    let signed = command.output().unwrap();
    assert!(signed.status.success(), "{signed:?}");
    let envelope: serde_json::Value = serde_json::from_slice(&signed.stdout).unwrap();
    assert_eq!(envelope["verdict"], "pass");
    assert_eq!(envelope["result"]["signed"], true);
    let bundle = Path::new(envelope["result"]["bundle"].as_str().unwrap());
    assert!(bundle.join("_CodeSignature/CodeResources").is_file());
    let events = build_events(&signed.stderr);
    assert!(events
        .iter()
        .any(|e| e["step"] == "signing" && e["phase"] == "done"));

    #[cfg(target_os = "macos")]
    {
        let verify = Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(bundle)
            .output()
            .unwrap();
        assert!(verify.status.success(), "{verify:?}");
        let info = Command::new("/usr/bin/codesign")
            .args(["-d", "--entitlements", "-", "--xml"])
            .arg(bundle)
            .output()
            .unwrap();
        assert!(info.status.success(), "{info:?}");
        let xml = String::from_utf8(info.stdout).unwrap();
        assert!(!xml.contains("get-task-allow"), "{xml}");
    }

    #[cfg(target_os = "linux")]
    {
        let template = &HostPackManifest::default_for(SdkTarget::Simulator).hosts[0];
        let carrier = pack
            .path()
            .join(&template.bundle_dir)
            .join(&template.executable_name);
        let unsigned = signature_info(&rcodesign, &carrier);
        assert!(!unsigned.contains("slot: CodeDirectory"), "{unsigned}");
        // Ad hoc signatures have no CMS payload. Inspect the signed executable directly.
        let printed = signature_info(&rcodesign, &bundle.join(&template.executable_name));
        assert!(printed.contains("slot: CodeDirectory"), "{printed}");
        assert!(!printed.contains("get-task-allow"), "{printed}");
    }
}

#[test]
fn associated_domains_cannot_be_signed_with_only_a_simulator_template() {
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    let out = TempDir::new().unwrap();
    make_app(app.path());
    make_host_pack(pack.path(), SdkTarget::Simulator);
    let result = signed_stamp(app.path(), pack.path(), out.path())
        .args(["--sdk", "simulator"])
        .output()
        .unwrap();
    let env: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let reason = if cfg!(target_os = "macos") {
        "install a toolchain"
    } else {
        "macOS with Xcode"
    };
    assert!(
        env["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains(reason),
        "{env}"
    );
    assert!(!build_events(&result.stderr)
        .iter()
        .any(|e| e["step"] == "signing"));
    assert!(fs::read_dir(out.path()).unwrap().next().is_none());
}

#[test]
fn seeded_device_signing_is_explicit_and_private() {
    let app = TempDir::new().unwrap();
    make_app(app.path());
    for key in ["sign-identity", "provisioning-profile", "device"] {
        let quoted = format!("--{key} private-value");
        let args = ["build".into(), "ios".into(), quoted, "--json".into()];
        let env = exact_cli::run(&args, app.path());
        assert_eq!(env.exit_code, 2);
        assert!(!serde_json::to_string(&env)
            .unwrap()
            .contains("private-value"));
    }
    let pair = "--sign-identity=private-name --provisioning-profile private-path";
    for flags in [
        "--unsigned",
        "--release",
        "--plan",
        "--sdk simulator",
        "--profile app-drop",
        "--store-input archive",
        "--expect digest",
        "--sign-identity private-duplicate",
        "--unknown",
    ] {
        let output = Command::new(exact_bin())
            .current_dir(app.path())
            .env_remove("EXACT_TOOLCHAIN_ROOT")
            .args(["build", "ios", "--json", "--device", "private-phone"])
            .args(pair.split_whitespace())
            .args(flags.split_whitespace())
            .output()
            .unwrap();
        for stream in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(stream).contains("private-"),
                "{flags}"
            );
        }
        assert_eq!(output.status.code(), Some(2), "{flags}");
    }
    for args in [
        "ios --sign-identity private-name",
        "ios --provisioning-profile private-path",
        "ios --device private-phone",
        "ios --sign-identity - --provisioning-profile private-path",
        "ios --sign-identity= --provisioning-profile private-path",
        "linux --provisioning-profile private-path",
        "android --device private-phone",
        "macos --release --provisioning-profile private-path",
    ] {
        let args = format!("build {args} --json");
        let args: Vec<_> = args.split_whitespace().map(String::from).collect();
        let env = exact_cli::run(&args, app.path());
        assert_eq!(env.exit_code, 2);
        assert!(!serde_json::to_string(&env).unwrap().contains("private-"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_development_profile_and_keychain() {
    let app = TempDir::new().unwrap();
    let pack = TempDir::new().unwrap();
    make_app(app.path());
    make_host_pack(pack.path(), SdkTarget::Device);
    assert!(Command::new("/usr/bin/python3")
        .args(["-IB", "tests/build_ios/development.py"])
        .arg(exact_bin())
        .arg(app.path())
        .arg(pack.path())
        .env_remove("EXACT_TOOLCHAIN_ROOT")
        .status()
        .unwrap()
        .success());
}

#[test]
fn seeded_signing_inventory_refuses_signed_and_simulator_code() {
    use exact_toolchain::payload::unsigned_ios_file;
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("binary");
    for (sdk, signature, allowed) in [
        (SdkTarget::Device, false, true),
        (SdkTarget::Simulator, false, false),
        (SdkTarget::Device, true, false),
    ] {
        fs::write(&file, host_executable(sdk, signature)).unwrap();
        assert_eq!(unsigned_ios_file(&file, true), allowed);
        assert!(!unsigned_ios_file(&file, false));
    }
}

#[path = "../../apple/stamp/tests/stamp_tests/admission.rs"]
mod admission;

#[test]
fn seeded_catalogue_and_stamper_agree_on_every_template_row() {
    admission::check(|_| true);
}

#[path = "build_ios/data_actor.rs"]
mod data_actor;

#[test]
fn frame_health_selects_a_standalone_link_only_for_core() {
    let app = TempDir::new().unwrap();
    let dir = app.path();
    fs::write(
        dir.join("app.contract"),
        "component App:\n  view:\n    text \"Hello\"\n",
    )
    .unwrap();
    for mode in ["core", "off"] {
        let manifest = serde_json::json!({
            "app": {"id": "org.example.health", "name": "Health"},
            "host": {"ios": {"minimumOS": "18.0"}},
            "frame_health": {"mode": mode}
        });
        fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
        let build = exact_cli::run(
            &["build", "ios", "--plan", "--sdk", "simulator"].map(String::from),
            dir,
        );
        assert!(build.findings.is_empty(), "{:?}", build.findings);
        assert_eq!(build.result["stampable"], mode == "off");
        if mode == "core" {
            assert_eq!(build.result["build_mode"], "local-xcode");
            for command in [
                "check --strict",
                "check ios --host-pack pack",
                "check ios --release --profile app-store",
                "build ios --release --profile app-store --plan",
                "build ios --release --profile app-drop --plan",
                #[cfg(not(windows))]
                "build ios --sdk device --sign-identity test --provisioning-profile test.mobileprovision",
            ] {
                let args = command.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
                let out = exact_cli::run(&args, dir);
                assert!(
                    out.findings
                        .iter()
                        .any(|f| f.message.contains("frame_health")
                            && f.message.contains("standalone iOS")
                            && f.message.contains("off")),
                    "{args:?}: {:?}",
                    out.findings
                );
            }
            let err =
                exact_apple_tool::build::resident::Resident::preflight("health", dir).unwrap_err();
            assert!(err.outcome().findings[0].message.contains("frame_health"));
        }
    }
}

#[test]
fn a_text_share_needs_a_standalone_ios_link_and_a_readable_parameter() {
    let app = TempDir::new().unwrap();
    let dir = app.path();
    let source = dir.join("app.contract");
    let original = r#"routes nav:
  home "/"
  share "/share"
  box "/box/:id" render=build pages=["saved"]
  notfound
component App:
  view:
    main:
      text searchParam(top(nav), "score")
"#;
    fs::write(&source, original).unwrap();
    let mut manifest = serde_json::json!({
        "app": {"id": "org.example.league", "name": "League"},
        "share_target": {"action": "/share", "method": "GET", "params": {"text": "score"}}
    });
    let run = |cmd: &str| {
        let args = cmd
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>();
        exact_cli::run(&args, dir)
    };
    let refuses = |cmd: &str, remedy: &str| {
        let out = run(cmd);
        assert!(
            out.findings
                .iter()
                .any(|f| f.message.contains("share_target") && f.message.contains(remedy)),
            "{cmd}: {:?}",
            out.findings
        );
    };
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    let cmd = "build ios --plan --sdk simulator";
    let out = run(cmd);
    assert_eq!(
        out.result["build_mode"], "local-xcode",
        "{:?}",
        out.findings
    );
    let release = run("build ios --release --unsigned --plan");
    assert!(release.result["entitlements"]
        .as_str()
        .unwrap()
        .contains("<string>group.org.example.league.share</string>"));
    refuses("check ios --host-pack pack", "standalone");
    for host in ["android", "macos", "windows", "linux"] {
        refuses(&format!("check {host}"), "Remove");
        refuses(&format!("build {host} --plan"), "Remove");
    }
    for profile in ["app-store", "app-drop"] {
        let release = run(&format!("build ios --release --profile {profile} --plan"));
        assert_eq!(release.result["state"], "blocked", "{:?}", release.findings);
        assert_eq!(release.result["profile"], profile);
    }
    assert!(run("check --strict").findings.is_empty());
    assert!(
        exact_apple_tool::build::resident::Resident::preflight("share", dir)
            .unwrap_err()
            .to_string()
            .contains("share_target")
    );
    manifest["worlds"] = serde_json::json!({"world": "exact-game-plant-life"});
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    for command in ["check ios", cmd] {
        refuses(command, "worlds");
    }
    manifest.as_object_mut().unwrap().remove("worlds");
    fs::create_dir(dir.join("data")).unwrap();
    fs::write(dir.join("data/Cargo.toml"), "").unwrap();
    fs::write(
        &source,
        format!("{original}      canvas surface=rectangle(2) width=12 height=12\n"),
    )
    .unwrap();
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    for command in ["check ios", cmd] {
        refuses(command, "Canvas");
    }
    fs::write(source, original).unwrap();
    manifest["share_target"]["params"]["text"] = "unread".into();
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    for command in ["check ios", cmd] {
        refuses(command, "searchParam");
    }
    manifest["share_target"] =
        serde_json::json!({"action": "/box/missing", "params": {"text": "score"}});
    fs::write(dir.join("app.json"), manifest.to_string()).unwrap();
    refuses("check ios", "action");
}
