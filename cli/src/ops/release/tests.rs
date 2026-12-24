use super::*;

#[test]
fn android_host_pack_requires_plain_contract_during_admission() {
    let views = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../android/hybrid/tests/fixtures/native-views-demo");
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.contract"),
        "component App:\n  resource greeting = greet() as shape string else empty()\n  view:\n    text greeting\n",
    )
    .unwrap();
    for (root, reason) in [
        (app.path(), "app sources"),
        (views.as_path(), "native views"),
    ] {
        let mut args = ["build", "android", "--plan"].map(String::from).to_vec();
        let check = |args: &[String]| {
            let (_, request) = crate::parse::parse(&crate::grammar(), args, root).unwrap();
            crate::ops::check::check_source(&request, "app.contract", false, None).findings
        };
        let ordinary = check(&args);
        assert!(ordinary.is_empty(), "{ordinary:?}");
        args.extend(["--host-pack".into(), "stage".into()]);
        let packed = check(&args);
        assert!(
            packed.iter().any(|d| d.message.contains(reason)),
            "{reason}: {packed:?}"
        );
    }
}

#[test]
fn migration_locates_only_child_tasks_that_need_a_root_timer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let app = r#"use Clock as Face from "./clock.contract"
component Dashboard
  task refresh mount
    every(1000, update)
  action update
    let done = true
  view
    column
      Face()
      for row in [1, 2] key=row
        Face()
        Face()
      if true
        Badge()
component Badge
  task expire mount
    after(500, dismiss)
  action dismiss
    let done = true
  view
    text "task refresh mount"
"#;
    // The shape gains a closing brace before the first component in this import.
    let clock = r#"shape Time
  hour: number
component Clock
  state running = true
  task pulse when running and true
    every(1000, tick)
  task stop mount
    after(5000, tick)
  action tick
    running = false
  view
    text "Clock"
"#;
    std::fs::write(root.join("app.contract"), app).unwrap();
    std::fs::write(root.join("clock.contract"), clock).unwrap();
    std::fs::write(root.join("unrelated.contract"), app).unwrap();
    let mut steps = Vec::new();
    migration::migration_checklist(root, &mut steps).unwrap();
    let warnings: Vec<_> = steps
        .iter()
        .filter(|s| s.contains("syntax-child-request-place"))
        .collect();
    assert_eq!(warnings.len(), 2, "{steps:?}");
    for (site, child, task) in [
        ("clock.contract:5:3", "Clock", "pulse"),
        ("clock.contract:7:3", "Clock", "stop"),
    ] {
        assert!(
            warnings.iter().any(|s| s.starts_with(site)
                && s.contains(child)
                && s.contains("Dashboard")
                && s.contains(&format!("task {task} when visible"))
                && s.contains("per instance")),
            "{steps:?}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(root.join("clock.contract")).unwrap(),
        clock
    );
}

#[test]
fn web_bundle_skips_size_measurement() {
    let temp = tempfile::tempdir().unwrap();
    for development in [false, true] {
        let options = exact_static_web::Build {
            app: Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello"),
            out: temp.path().join(development.to_string()),
            development,
            fragment: None,
        };
        let site = publish_web(&options, "test");
        let files = site.result["files"].as_array().unwrap();
        assert!(!files.is_empty());
        assert!(files.iter().all(|f| f.get("brotli").is_none()));
    }
}

#[test]
fn xcode_selection_reason_fits_its_source_and_the_installed_xcode() {
    use Source::*;
    let [macos, ios] =
        [ReleasePlatform::Macos, ReleasePlatform::Ios].map(|platform| xcode_sdk(platform).unwrap());
    let tools = Path::new("/Library/Developer/CommandLineTools");
    for source in [Environment, XcodeSelect] {
        for xcode_ready in [true, false] {
            let text = xcode_selection_reason(ios, tools, source, xcode_ready);
            assert!(text.contains(&format!("selects {tools:?}.")), "{text}");
            // DEVELOPER_DIR overrides any xcode-select choice for the process.
            assert_eq!(text.contains("sudo xcode-select -s"), source == XcodeSelect);
            assert_eq!(text.contains(XCODE), xcode_ready, "{text}");
            assert_eq!(text.contains("Install Xcode"), !xcode_ready, "{text}");
        }
    }
    for (sdk, name) in [(macos, "macOS"), (ios, "iOS")] {
        let text = xcode_selection_reason(sdk, Path::new(XCODE), Default, false);
        let found = format!("none is selected and \"{XCODE}\" has no {name} SDK");
        assert!(text.contains(&found), "{text}");
        assert!(
            text.contains("Install Xcode if this Mac has none"),
            "{text}"
        );
    }
    let text = xcode_selection_reason(macos, Path::new("/tmp/a\nb"), Environment, true);
    assert!(
        !text.contains('\n') && text.contains(r#""/tmp/a\nb""#),
        "{text}"
    );
}

pub(super) fn development_driver(cwd: &Path) -> impl Fn() -> std::process::Command + 'static {
    let chain = cwd.join("test.keychain-db");
    move || {
        let mut command = std::process::Command::new("/usr/bin/python3");
        command
            .args(["-IBS", "tests/build_ios/development.py", "sign"])
            .arg(&chain);
        command
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_development_publication() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    // Python owns the temporary keychain for the lifetime of the CLI requests.
    let mut fixture = Command::new("/usr/bin/python3")
        .args(["-IB", "tests/build_ios/development.py", "publish"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = fixture.stdin.as_mut().unwrap();
    let manifest = HostPackManifest::default_for(SdkTarget::Device);
    writeln!(input, "{}", json!(manifest)).unwrap();
    let mut published = false;
    for request in BufReader::new(fixture.stdout.take().unwrap()).lines() {
        let (cwd, args): (PathBuf, Vec<String>) = serde_json::from_str(&request.unwrap()).unwrap();
        let result = crate::run(&args, &cwd);
        published |= result.result["signed"] == true;
        writeln!(input, "{}", json!(result)).unwrap();
    }
    assert!(fixture.wait().unwrap().success() && published);
}

#[test]
fn windows_hello_build_output_is_ignored() {
    let status = std::process::Command::new("git")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/hello"))
        .args(["check-ignore", "--no-index", "--quiet"])
        .arg(Path::new(windows::DEFAULT_OUT).join("Hello.exe"))
        .status()
        .unwrap();
    assert!(
        status.success(),
        "the default Hello.exe would appear in git status"
    );
}

fn windows_hello() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("apps/hello");
    let host = root.path().join("host/windows");
    std::fs::create_dir_all(&host).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(host.join("hello.rs"), "").unwrap();
    std::fs::write(
        app.join("app.json"),
        include_str!("../../../../apps/hello/app.json"),
    )
    .unwrap();
    (root, app)
}

#[test]
fn seeded_windows_publication_keeps_the_last_verified_app() {
    let (root, app) = windows_hello();
    let source = app.join("app.contract");
    let hello = include_str!("../../../../apps/hello/app.contract");
    std::fs::write(&source, hello).unwrap();
    let current = windows::input(root.path(), &app).unwrap();
    let out = app.join("out");
    let exe = out.join("Hello.exe");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(&exe, b"previous").unwrap();
    let publish = |admitted: &[u8]| {
        windows::publish_exe(root.path(), &app, &out, b"candidate", &current, admitted)
    };
    assert!(publish(b"stale").is_err());
    assert_eq!(std::fs::read(&exe).unwrap(), b"previous");

    std::fs::write(&source, hello.replace("Hello world", "Changed")).unwrap();
    let error = publish(&current).err().expect("edited source");
    assert!(
        error.to_string().contains("app.contract changed"),
        "{error}"
    );
    assert_eq!(std::fs::read(&exe).unwrap(), b"previous");
    std::fs::write(&source, hello).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&exe)
            .unwrap();
        assert!(publish(&current).is_err());
        drop(held);
        assert_eq!(std::fs::read(&exe).unwrap(), b"previous");
    }
    let artifact = publish(&current).unwrap();
    assert_eq!(artifact.revision, exact_toolchain::digest(b"candidate"));
    assert_eq!(std::fs::read(&exe).unwrap(), b"candidate");
    assert_eq!(out.read_dir().unwrap().count(), 1);
}

#[test]
fn seeded_windows_inputs_reject_another_app_and_unsupported_resources() {
    let (root, app) = windows_hello();
    let input = |path: &Path| windows::input(root.path(), path);
    assert!(input(root.path()).is_err());
    let manifest = include_str!("../../../../apps/hello/app.json");
    let source = app.join("app.contract");
    std::fs::write(&source, "invalid").unwrap();
    assert!(input(&app).unwrap_err().contains("app.contract:"));
    let clicks = "component Hello:\n  state n = 0\n  action add(e: MouseEvent):\n    n = e.detail\n  view:\n    button aria-label=\"Add\" press=add:\n      text `${n}`\n";
    std::fs::write(&source, clicks).unwrap();
    contract::compile(clicks).unwrap();
    assert!(input(&app).unwrap_err().contains("mouse-detail-target"));
    let themed = r#"theme:
  brand="oklch(0 0 0)"
component Hello:
  view:
    text "Hello world" color="brand"
"#;
    std::fs::write(&source, themed).unwrap();
    let plan = exact_plan::Plan::decode(&input(&app).unwrap()).unwrap();
    assert_eq!(plan.str(plan.theme[0].value), "#000000ff");
    std::fs::write(source, include_str!("../../../../apps/hello/app.contract")).unwrap();
    assert!(!input(&app).unwrap().is_empty());
    let mut store: serde_json::Value = serde_json::from_str(manifest).unwrap();
    store["deploy"]["store"]["windows"] = json!("1");
    std::fs::write(app.join("app.json"), store.to_string()).unwrap();
    assert!(input(&app).unwrap_err().contains("app.json"));
    std::fs::write(app.join("app.json"), manifest).unwrap();
    std::fs::write(app.join("app.ts"), "").unwrap();
    assert!(input(&app).is_err());
}

#[test]
#[cfg(windows)]
fn seeded_windows_verifier_keeps_the_admission_remedy() {
    use std::os::windows::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};

    let refusal = |stderr: &str| {
        windows::verified_plan(Output {
            status: ExitStatus::from_raw(7),
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
        })
        .unwrap_err()
    };
    let remedy = "put one permanent head with only a title under the root view";
    assert!(refusal(&format!("Error: \"{remedy}\"\r\n")).contains(remedy));
    assert!(refusal(" \r\n").contains('7'));
}
