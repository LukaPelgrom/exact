use super::*;

pub(super) enum WindowMode {
    Offscreen,
    Visible,
    Live,
}

pub(super) fn window_plist(
    shipped: &Path,
    contents: &Path,
    root: &Path,
    name: &str,
    mode: WindowMode,
) -> String {
    let plist = contents.join("Info.plist");
    fs::copy(shipped.join("Info.plist"), &plist).unwrap();
    let stamp = |args: [&str; 4]| {
        assert!(Command::new("/usr/bin/plutil")
            .args(args)
            .arg(&plist)
            .status()
            .unwrap()
            .success());
    };
    let suite = format!(
        "test.{name}.{}",
        root.file_name().unwrap().to_string_lossy().replace('.', "")
    );
    stamp(["-replace", "CFBundleIdentifier", "-string", &suite]);
    // Text input can wait for the login session even with a deferred window.
    // Live bundles can be staged and launched again in the foreground.
    if matches!(mode, WindowMode::Offscreen) {
        stamp(["-insert", "LSBackgroundOnly", "-bool", "YES"]);
    }
    suite
}

#[test]
fn only_offscreen_fixtures_are_background_only() {
    let root = tempfile::tempdir().unwrap();
    let shipped = root.path();
    let config = exact_macos::MacosAppConfig::defaults_for("Sample");
    let info = exact_macos::plist::render_info_plist(&config).unwrap();
    fs::write(shipped.join("Info.plist"), &info).unwrap();
    let contents = shipped.join("fixture");
    fs::create_dir(&contents).unwrap();
    for mode in [WindowMode::Offscreen, WindowMode::Visible, WindowMode::Live] {
        let background = matches!(mode, WindowMode::Offscreen);
        window_plist(shipped, &contents, root.path(), "Sample", mode);
        let fixture = fs::read_to_string(contents.join("Info.plist")).unwrap();
        assert_eq!(fixture.contains("LSBackgroundOnly"), background);
        assert_eq!(
            fs::read_to_string(shipped.join("Info.plist")).unwrap(),
            info
        );
    }
}

#[test]
fn seeded_bundle_damage_preserves_the_previous_release() {
    check_damaged_bundle(false);
}

#[test]
#[ignore = "builds and verifies a real UDZO disk image with hdiutil"]
fn seeded_bundle_damage_preserves_a_verified_image() {
    check_damaged_bundle(true);
}

fn check_damaged_bundle(build_image: bool) {
    use exact_macos::{package::package_dmg, MacosProduct};
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Sample.app");
    let executable = bundle.join("Contents/MacOS/Sample");
    fs::create_dir_all(executable.parent().unwrap()).unwrap();
    fs::copy("/usr/bin/true", &executable).unwrap();
    let plist = bundle.join("Contents/Info.plist");
    fs::write(
        &plist,
        r#"<plist version="1.0"><dict>
        <key>CFBundleIdentifier</key><string>test.sample</string>
        <key>CFBundleExecutable</key><string>Sample</string>
        <key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#,
    )
    .unwrap();
    assert!(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&bundle)
        .status()
        .unwrap()
        .success());
    let product = MacosProduct {
        bundle,
        executable,
        identifier: "test.sample".into(),
        signed: true,
        hardened_runtime: false,
        entitlements_path: None,
        catalogue: String::new(),
        piece: String::new(),
        no_std: false,
        dsym_archive: None,
        executable_bytes: 0,
        bundle_bytes: 0,
        plan_digest: String::new(),
    };
    let dmg = dir.path().join("Sample.dmg");
    let external = MacosProduct {
        signed: false,
        entitlements_path: Some(dir.path().join("Sample.entitlements.plist")),
        ..product.clone()
    };
    let why = package_dmg(&external, &plist, Some("Example")).unwrap_err();
    assert!(
        why.contains("Developer ID") && why.contains("--unsigned"),
        "{why}"
    );
    if build_image {
        let package = package_dmg(&product, dir.path(), None).unwrap();
        assert_eq!(package.dmg, dmg);
        assert_eq!(fs::metadata(&dmg).unwrap().len(), package.dmg_bytes);
    } else {
        fs::write(&dmg, b"previous release").unwrap();
    }
    let image = fs::read(&dmg).unwrap();
    assert!(!image.is_empty());
    fs::write(plist, b"invalid").unwrap();
    let failure = package_dmg(&product, dir.path(), None).unwrap_err();
    assert!(failure.contains("verify signature"), "{failure}");
    assert_eq!(fs::read(&dmg).unwrap(), image);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
#[ignore = "builds and signs a native macOS Origin app"]
fn dev_host_keeps_build_products_outside_disposable_generations() {
    let app = workspace_root().join("apps/notes/fixtures/local");
    let cache = tempfile::tempdir().unwrap();
    let dir = cache.path();
    let build =
        |n| exact_macos::build::build_or_stamp_dev_host_generation(&app, dir, Some(n)).unwrap();
    let first = build(1);
    assert!(dir.join("work").is_dir());
    let next = build(2);
    assert_ne!(first.bundle, next.bundle);
    assert!(first.executable.is_file() && next.executable.is_file());
    assert!(!dir.join("app-gen-2/work").exists());
    check_app_modules(dir);
    assert!(first.executable.is_file() && next.executable.is_file());
}

#[test]
#[ignore = "runs a signed development host with invalid capture destinations"]
fn seeded_probe_failures_do_not_claim_a_capture() {
    let cache = workspace_root().join("target/macos-probe-dev");
    let host =
        exact_macos::build::build_or_stamp_dev_host(&workspace_root().join("apps/hello"), &cache)
            .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let socket = root.join("control");
    let error = root.join("error");
    let run = |args: &[&str]| {
        let mut cmd = Command::new(&host.executable);
        cmd.current_dir(root)
            .args([
                "--exact-background",
                "--exact-exit-after-probe",
                "--exact-control-socket",
            ])
            .arg(&socket)
            .args(args)
            .stderr(fs::File::create(&error).unwrap());
        let status = run_probe_command(&host.executable, &mut cmd);
        assert!(!socket.exists(), "leaked control socket for {args:?}");
        (status, fs::read_to_string(&error).unwrap())
    };
    let report = root.join("report");
    fs::write(&report, b"previous").unwrap();
    let probe = "--exact-probe";
    let png = "--exact-snapshot-png";
    let refuse = |args: &[&str], expected: &str| {
        let (status, diagnostic) = run(args);
        assert_eq!(status.code(), Some(1), "{args:?}: {diagnostic}");
        assert!(diagnostic.contains(expected), "{args:?}: {diagnostic}");
        assert_eq!(fs::read(&report).unwrap(), b"previous");
    };
    refuse(&[probe, "report", png, "."], png);
    refuse(&[probe, "."], probe);
    refuse(&[probe, "report", png, "./report"], "distinct");
    std::os::unix::fs::symlink(root, root.join("alias")).unwrap();
    refuse(&[probe, "new", png, "alias/new"], "distinct");
    assert!(!root.join("new").exists());
    if root.join("Report").exists() {
        refuse(&[probe, "report", png, "Report"], "distinct");
    }
    refuse(&[probe, "report", png], png);
    refuse(&[probe, png, "shot.png"], probe);
    refuse(&[png, "shot.png"], probe);
    let (status, diagnostic) = run(&[probe, "report", png, "shot.png"]);
    assert!(status.success(), "{diagnostic}");
    let json: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert!(probe_texts(&json).iter().any(|s| s.contains("Hello world")));
    assert!(json.get("world_snapshot_captured").is_none());
    assert!(fs::read(root.join("shot.png"))
        .unwrap()
        .starts_with(b"\x89PNG\r\n\x1a\n"));
}

fn check_refusals(
    run: impl FnOnce(&str) -> serde_json::Value,
    steps: &[&str],
) -> serde_json::Value {
    let probe = run(&steps.join(";"));
    let script = &probe["script"];
    assert_eq!(script["missed"], serde_json::json!(steps), "{probe}");
    assert_eq!(script["steps"], 0, "{probe}");
    for metric in ["median_ms", "p95_ms", "max_ms"] {
        assert_eq!(script[metric].as_f64(), Some(0.0), "{probe}");
    }
    probe
}

pub(super) fn check_focus(probe: &serde_json::Value, focused: &str, steps: u64, missed: &[&str]) {
    assert_eq!(
        probe["script"]["missed"],
        serde_json::json!(missed),
        "{probe}"
    );
    assert_eq!(probe["script"]["steps"], steps, "{probe}");
    assert_eq!(probe["focused_test_id"], focused, "{probe}");
}

pub(super) fn control_replies<const N: usize>(
    executable: &Path,
    requests: [&str; N],
) -> [serde_json::Value; N] {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("control");
    let mut child = Command::new(executable)
        .args(["--exact-background", "--exact-control-socket"])
        .arg(&socket)
        .spawn()
        .unwrap();
    let call = |request: &str| -> std::io::Result<serde_json::Value> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(e)
                    if matches!(e.kind(), NotFound | ConnectionRefused)
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e),
            }
        };
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        writeln!(stream, "{request}")?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    };
    let mut send = |request: &str| {
        call(request).unwrap_or_else(|e| {
            let _ = child.kill();
            let _ = child.wait();
            panic!("control request {request} failed with {e}")
        })
    };
    let ping = send(r#"{"op":"ping"}"#);
    let replies = requests.map(&mut send);
    let closed = send(r#"{"op":"close"}"#);
    assert!(wait_for_probe(executable, child).success());
    assert_eq!(ping["ok"], true);
    assert_eq!(ping["host"], "macos");
    assert_eq!(closed["ok"], true);
    replies
}

#[test]
#[ignore = "drives a packaged AppKit view that delivers its event on the next main queue turn"]
fn seeded_probe_waits_only_for_the_named_mount() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.example.probewait","name":"ProbeWait"},"modules":["sample-panel","sample-typist"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"component App:
  state playing = false
  state ready = false
  state label = "Ready"
  state query = ""
  state day = "2026-01-01"
  state clock = "10:00"
  state sent = 0
  state draft = ""
  state commits = 0
  state blurs = 0
  state cue = ""
  state typed = false
  action play:
    playing = true
  action receive(value: string):
    ready = value == "mounted"
  action step:
    label = "Resume"
  action send:
    sent = sent + 1
  action keep:
    sent = sent
  action commit(value: string):
    draft = value
    commits = commits + 1
  action leave:
    blurs = blurs + 1
  action prompt(value: string):
    cue = value
  action inserted(value: string):
    typed = true
  view:
    column testId="form" background-color="white":
      button "Once" testId="once" disabled=playing press=play
      button "Play" testId="playtest" press=play
      button "Locked" testId="locked" disabled=true press=step
      input bind=query submit=send aria-label="Query" testId="query" width=120 height=24
      input bind=query submit=send aria-label="Frozen" testId="frozen" disabled=true width=120 height=24
      input bind=query aria-label="Fixed" testId="fixed" readonly=true width=120 height=24
      input bind=query submit=keep aria-label="Quiet" testId="quiet" width=120 height=24
      input bind=query submit=send pointer-events="none" aria-label="Ghost" testId="ghost" width=120 height=24
      input type="date" bind=day aria-label="Day" testId="day"
      input type="time" bind=clock aria-label="Time" testId="clock"
      if draft == "":
        input value=draft change=commit submit=send aria-label="Draft" testId="draft" width=120 height=24
      // The scroll view also selects the engine inputs that deliver a submit.
      scroll height=24 testId="scroll":
        input value=draft change=commit blur=leave aria-label="Plain" testId="plain" width=120 height=24
      input value=cue input=prompt aria-label="Cue" testId="cue" width=120 height=24
      sample-panel phase=playing message=receive width=50 height=50
      sample-typist phase=cue message=inserted testId="typist" width=10 height=10
      row role="tablist" testId="period" width=200 height=32:
        button role="tab" aria-selected=true width=100 height=32 press=keep testId="today":
          text "Today"
        button role="tab" aria-selected=false width=100 height=32 press=keep testId="week":
          text "Week"
      if typed:
        text "Typed" testId="typed"
      if ready:
        button "Step" testId="Step" press=step
      text label testId="label"
      text query testId="echo"
      text `Sent ${sent}` testId="sent"
      text `Draft ${draft}` testId="drafted"
      text `Commits ${commits}, blurs ${blurs}` testId="left"
"#,
    )
    .unwrap();
    fs::write(
        app.join("modules/apple/Panel.swift"),
        r#"import AppKit
let exactModule: ExactModule.Type = PanelModule.self
final class PanelModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "sample-panel": ExactNativeFactory(for: PanelModule.self, firstFrame: true) { _, _, events in
        Panel(events: events)
      },
      "sample-typist": ExactNativeFactory(for: PanelModule.self) { _, _, events in
        Typist(events: events)
      },
    ]
  }
}
final class Panel: ExactNativeInstance {
  let box = NSView()
  override var view: ExactNativeView { box }
  override func setProps(_ props: [String: String]) throws {
    DispatchQueue.main.async { [events] in events.message("mounted") }
  }
}
final class ValidatingField: NSTextField {
  override func textShouldEndEditing(_ textObject: NSText) -> Bool {
    textObject.string != "stay"
  }
}
// Type into the focused editor or start an edit inside the module.
final class Typist: ExactNativeInstance {
  let box = ValidatingField()
  override var view: ExactNativeView { box }
  override func setProps(_ props: [String: String]) throws {
    guard let text = props["phase"], !text.isEmpty else { return }
    DispatchQueue.main.async { [events, box] in
      if text == "own" || text == "stay" { box.window?.makeFirstResponder(box) }
      guard let editor = NSApp.windows.lazy.compactMap({ $0.firstResponder as? NSTextView }).first
      else { return }
      editor.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
      events.message(editor.string)
    }
  }
}
"#,
    )
    .unwrap();
    let cache = workspace_root().join("target/macos-probe-wait");
    let host = exact_macos::build::build_or_stamp_dev_host(app, &cache).unwrap();
    let run = |script: &str| {
        run_with_probe_and_script(&host.executable, &app.join("report"), Some(script))
    };

    check_refusals(run, &["press:locked"]);

    // A field that already owns its editor still counts. Refusals keep it focused.
    let focus = run("focus:query;focus:query;focus:frozen;focus:label");
    check_focus(&focus, "query", 2, &["focus:frozen", "focus:label"]);

    // Only the focused target can blur. The draft stays uncommitted until then.
    let others = [
        "blur:label",
        "blur:frozen",
        "blur:query",
        "blur:playtest",
        "blur:scroll",
    ];
    let draft = format!(
        "focus:plain;type:cue:x;wait-for:typed:2000;{}",
        others.join(";")
    );
    let kept = run(&draft);
    check_focus(&kept, "plain", 3, &others);
    assert!(probe_texts(&kept).contains(&"Commits 0, blurs 0"), "{kept}");

    let left = run(&format!("{draft};blur:plain;blur:plain"));
    let mut missed = others.to_vec();
    missed.push("blur:plain");
    check_focus(&left, "", 4, &missed);
    assert!(probe_texts(&left).contains(&"Draft x"), "{left}");
    assert!(probe_texts(&left).contains(&"Commits 1, blurs 1"), "{left}");

    // A module can focus its own editor and veto the end of an edit.
    let module =
        run("type:cue:own;wait-for:typed:2000;blur:label;blur:form;blur:typist;blur:typist");
    check_focus(&module, "", 3, &["blur:label", "blur:form", "blur:typist"]);
    let refused = run("type:cue:stay;wait-for:typed:2000;blur:typist");
    check_focus(&refused, "typist", 2, &["blur:typist"]);

    // The native strip keeps focus on the selected tab.
    let tabs = run("focus:week;blur:week;blur:period;blur:today");
    check_focus(&tabs, "", 2, &["blur:week", "blur:period"]);

    let [fixed, edited, cleared, refused @ .., quiet, query] = control_replies(
        &host.executable,
        [
            r#"{"op":"type","testId":"fixed","text":"blocked"}"#,
            r#"{"op":"type","testId":"query","text":"ok"}"#,
            r#"{"op":"type","testId":"query","text":""}"#,
            r#"{"op":"submit","testId":"frozen"}"#,
            r#"{"op":"submit","testId":"ghost"}"#,
            r#"{"op":"submit","testId":"plain"}"#,
            r#"{"op":"submit","testId":"day"}"#,
            r#"{"op":"submit","testId":"echo"}"#,
            r#"{"op":"submit","testId":"absent"}"#,
            r#"{"op":"submit","testId":"quiet"}"#,
            r#"{"op":"submit","testId":"query"}"#,
        ],
    );
    assert_eq!(fixed["ok"], false, "{fixed}");
    assert!(!probe_texts(&fixed).contains(&"blocked"));
    assert_eq!(edited["ok"], true, "{edited}");
    assert!(probe_texts(&edited).contains(&"ok"));
    assert_eq!(cleared["ok"], true, "{cleared}");
    assert!(!probe_texts(&cleared).contains(&"ok"));
    for reply in refused {
        assert_eq!(reply["ok"], false, "{reply}");
    }
    assert_eq!(quiet["ok"], true, "{quiet}");
    assert!(probe_texts(&quiet).contains(&"Sent 0"), "{quiet}");
    assert_eq!(query["ok"], true, "{query}");
    assert!(probe_texts(&query).contains(&"Sent 1"), "{query}");

    let typed = check_refusals(
        run,
        &[
            "type:frozen:blocked",
            "type:fixed:blocked",
            "type:label:blocked",
            "type:absent:blocked",
            "type:day:garbage",
            "type:clock:24:00",
        ],
    );
    assert!(!probe_texts(&typed).contains(&"blocked"), "{typed}");

    // Keep the colon in the time and the empty value when clearing a field.
    let typed = run(
        "type:query:ok;type:query:ok;type:query:;type:frozen:blocked;\
         type:query:ok;type:day:2026-03-04;type:clock:14:30",
    );
    assert_eq!(
        typed["script"]["missed"],
        serde_json::json!(["type:frozen:blocked"]),
        "{typed}"
    );
    assert_eq!(typed["script"]["steps"], 6, "{typed}");
    assert!(probe_texts(&typed).contains(&"14:30"), "{typed}");
    assert!(probe_texts(&typed).contains(&"ok"), "{typed}");
    assert!(probe_texts(&typed).contains(&"2026-03-04"), "{typed}");

    // A handler can accept a submit without changing the scene.
    check_refusals(
        run,
        &[
            "submit:frozen",
            "submit:ghost",
            "submit:plain",
            "submit:day",
            "submit:echo",
            "submit:absent",
        ],
    );
    let sent = run("submit:frozen;submit:query;submit:quiet;submit:query");
    assert_eq!(
        sent["script"]["missed"],
        serde_json::json!(["submit:frozen"]),
        "{sent}"
    );
    assert_eq!(sent["script"]["steps"], 3, "{sent}");
    assert!(probe_texts(&sent).contains(&"Sent 2"), "{sent}");
    // Commit even when the field has no handler or the commit removes the field.
    for field in ["plain", "draft"] {
        let submit = format!("submit:{field}");
        let drafted = run(&format!(
            "focus:{field};type:cue:x;wait-for:typed:2000;{submit}"
        ));
        assert_eq!(
            drafted["script"]["missed"],
            serde_json::json!([submit]),
            "{drafted}"
        );
        assert_eq!(drafted["script"]["steps"], 3, "{drafted}");
        assert!(probe_texts(&drafted).contains(&"Draft x"), "{drafted}");
        assert!(probe_texts(&drafted).contains(&"Sent 0"), "{drafted}");
    }
    let direct = run("focus:draft;submit:draft");
    assert_eq!(
        direct["script"]["missed"],
        serde_json::json!([]),
        "{direct}"
    );
    assert!(probe_texts(&direct).contains(&"Sent 1"), "{direct}");

    // An already mounted target must not yield to the queued callback.
    let misses = [
        "press:locked",
        "press:Step",
        "wait-for:playtest",
        "wait-for:playtest:5001",
        "wait-for::25",
    ];
    let early = run(&format!(
        "press:playtest;wait-for:locked:5000;{}",
        misses.join(";")
    ));
    let ready = run("press:playtest;wait-for:Step:2000;press:Step");
    let late = run("wait-for:Step:25;press:playtest;wait-for:Step:2000;press:Step");
    assert_eq!(
        early["script"]["missed"],
        serde_json::json!(misses),
        "{early}"
    );
    assert_eq!(early["script"]["steps"], 2);
    assert!(early["script"].get("timeouts").is_none());
    assert!(probe_texts(&early).contains(&"Ready"));
    assert_eq!(ready["script"]["missed"], serde_json::json!([]), "{ready}");
    assert_eq!(ready["script"]["steps"], 3);
    assert!(ready["script"].get("timeouts").is_none());
    assert!(probe_texts(&ready).contains(&"Resume"), "{ready}");
    assert_eq!(
        late["script"]["missed"],
        serde_json::json!(["wait-for:Step:25"]),
        "{late}"
    );
    let timeouts = late["script"]["timeouts"].as_array().unwrap();
    assert_eq!(timeouts.len(), 1);
    assert_eq!(timeouts[0]["test_id"], "Step");
    assert!(
        (25..2000).contains(&timeouts[0]["waited_ms"].as_u64().unwrap()),
        "{late}"
    );
    assert_eq!(late["script"]["steps"], 3);
    assert!(probe_texts(&late).contains(&"Resume"), "{late}");

    // A burst counts and times only accepted presses, then the script continues.
    check_refusals(
        run,
        &[
            "bench-press:locked:3",
            "bench-press:absent:2",
            "bench-press:absent:9223372036854775807",
        ],
    );
    let bursts = [
        "bench-press:once:3",
        "bench-press:playtest",
        "bench-press:playtest:0",
        "bench-press:playtest:-1",
        "bench-press:playtest:1.5",
        "bench-press:playtest:5001",
    ];
    let burst = run(&format!(
        "{};bench-press:playtest:5000;press:playtest",
        bursts.join(";")
    ));
    assert_eq!(
        burst["script"]["missed"],
        serde_json::json!(bursts),
        "{burst}"
    );
    assert_eq!(burst["script"]["steps"], 5002, "{burst}");
    // Without a worker, a timing covers the engine's turn too.
    assert!(burst["script"].get("timing").is_none(), "{burst}");
}

pub(super) fn check_worker_bursts(executable: &Path, out_root: &Path) {
    // Steps match the presses the engine ran, past the size of the worker's queue.
    // A button can disable itself on the last repeat or before it.
    let bursts = run_with_probe_and_script(
        executable,
        &out_root.join("list-bursts.json"),
        Some(concat!(
            "press:next;bench-press:tens:9;bench-press:next:64;",
            "bench-press:tens:40;bench-press:absent:40;",
            "bench-press:next:5000;bench-press:detail:3"
        )),
    );
    let missed = serde_json::json!([
        "bench-press:tens:40",
        "bench-press:absent:40",
        "bench-press:detail:3"
    ]);
    assert_eq!(bursts["script"]["missed"], missed, "{bursts}");
    assert_eq!(bursts["script"]["steps"], 5081, "{bursts}");
    assert!(probe_texts(&bursts).contains(&"Cursor 5081"), "{bursts}");
}

#[test]
#[ignore = "packages a persisted counter and relaunches the same AppKit executable"]
fn seeded_probe_settings_stay_in_the_selected_directory() {
    use std::os::unix::fs::PermissionsExt;

    struct Domain(String);
    impl Drop for Domain {
        fn drop(&mut self) {
            let _ = Command::new("defaults").args(["delete", &self.0]).output();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let id = format!(
        "org.example.settings.{}",
        root.file_name().unwrap().to_str().unwrap().replace('.', "")
    );
    fs::write(
        root.join("app.json"),
        format!(r#"{{"app":{{"id":"{id}","name":"Probe"}}}}"#),
    )
    .unwrap();
    fs::write(
        root.join("app.contract"),
        r#"component App:
  state n = 0 persist
  action inc():
    n = n + 1
  view:
    button(testId="inc", press=inc()):
      text `Count ${n}`
"#,
    )
    .unwrap();
    let product = build_app(
        root,
        &MacosBuildOptions {
            out_dir: Some(root.join("out")),
            unsigned: true,
            ..Default::default()
        },
    )
    .unwrap();
    let domain = Domain(id);
    let defaults = |op: &str, args: &[&str]| {
        let result = Command::new("defaults")
            .args([op, &domain.0, "exact.state.n"])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        result.stdout
    };
    defaults("write", &["-string", "7"]);
    let report = root.join("report.json");
    let error = root.join("stderr");
    let run = |args: &[&str], press: bool, expected: Result<&str, &str>| {
        fs::write(&report, b"previous").unwrap();
        let mut cmd = Command::new(&product.executable);
        cmd.current_dir(root)
            .args(["--exact-background", "--exact-exit-after-probe"])
            .args(args)
            .stderr(fs::File::create(&error).unwrap());
        if press {
            cmd.args(["--exact-script", "press:inc"]);
        }
        let status = run_probe_command(&product.executable, &mut cmd);
        let diagnostic = fs::read_to_string(&error).unwrap();
        let bytes = fs::read(&report).unwrap();
        match expected {
            Ok(text) => {
                assert!(status.success(), "{diagnostic}");
                let scene = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(probe_texts(&scene), [text], "{args:?}");
            }
            Err(reason) => {
                assert_eq!(status.code(), Some(1), "{diagnostic}");
                assert!(diagnostic.contains(reason), "{diagnostic}");
                assert_eq!(bytes, b"previous");
            }
        }
    };
    let settings = "--exact-settings-dir";
    let probe = "--exact-probe";
    let in_dir =
        |dir, press, expected| run(&[probe, "report.json", settings, dir], press, expected);
    in_dir("A", true, Ok("Count 1"));
    in_dir("B", false, Ok("Count 0"));
    in_dir("A", false, Ok("Count 1"));
    run(&[probe, "report.json"], false, Ok("Count 7"));
    in_dir("app.json", true, Err(settings));
    assert_eq!(defaults("read", &[]), b"7\n");
    run(&[probe, "report.json", settings], true, Err(settings));
    run(&[settings, "A"], true, Err(probe));
    let slot = fs::read_dir(root.join("A"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(&slot).unwrap(), b"1");
    let mut value = vec![b'1'];
    value.resize(256 * 1024, b' ');
    fs::write(&slot, &value).unwrap();
    in_dir("A", false, Ok("Count 1"));
    value.push(b' ');
    fs::write(&slot, value).unwrap();
    in_dir("A", false, Ok("Count 0"));
    fs::remove_file(&slot).unwrap();
    std::os::unix::fs::symlink(root.join("app.json"), &slot).unwrap();
    in_dir("A", true, Err("read"));
    assert!(slot.is_symlink());

    let locked = root.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    in_dir("locked", true, Err("save"));
    assert_eq!(defaults("read", &[]), b"7\n");
}

#[test]
#[ignore = "links and launches a routed AppKit release without native chrome"]
fn routed_home_links_with_the_minimal_session() {
    let ws = workspace_root();
    let out = ws.join("target/macos-routed-home");
    let product = build_app(
        &ws.join("host/macos/tests/package/routed"),
        &release_in(out.clone()),
    )
    .unwrap();
    assert!(product.no_std);
    let probe = run_with_probe(&product.executable, &out.join("home.json"));
    assert_eq!(probe["window_count"], 1);
    assert_eq!(probe_texts(&probe), ["Home"]);
}

#[test]
#[ignore = "builds Shop and navigates to its AppKit entry control"]
fn shop_loads_local_modules_in_the_search_tab() {
    shop_search(false);
}

#[test]
#[ignore = "builds release Shop with the AppKit list worker and navigates to its entry control"]
fn shop_loads_local_modules_on_the_list_worker() {
    shop_search(true);
}

fn shop_search(release: bool) {
    let dir = tempfile::tempdir().unwrap();
    let product = build_app(
        &workspace_root().join("apps/shop"),
        &MacosBuildOptions {
            release,
            out_dir: Some(dir.path().join("out")),
            unsigned: true,
            ..Default::default()
        },
    )
    .unwrap();
    let receipt =
        fs::read_to_string(product.bundle.join("Contents/Resources/ExactModules.json")).unwrap();
    assert!(receipt.contains("local/item-entry") && receipt.contains("local/item-code"));
    let probe = run_with_probe_and_script(
        &product.executable,
        &dir.path().join("report.json"),
        Some("press:tab-search"),
    );
    assert!(
        probe_texts(&probe).contains(&"Search products by name."),
        "{probe}"
    );
}

fn check_app_modules(cache: &Path) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(app.join("app.contract"), include_str!("Panel.contract")).unwrap();
    fs::create_dir_all(app.join("modules/apple")).unwrap();
    fs::write(
        app.join("modules/apple/Panel.swift"),
        include_str!("../NativePanel.swift"),
    )
    .unwrap();
    fs::write(
        app.join("app.json"),
        r#"{
        "app":{"id":"org.example.launchparts","name":"LaunchParts"},
        "modules":["sample-panel","later-panel"],
        "launch":["reader","gate"],
        "host":{"macos":{"resources":[{"from":"sample","to":"Resources/Example/data.txt"}]}}
    }"#,
    )
    .unwrap();
    fs::write(app.join("sample"), "sample data").unwrap();
    for (name, source) in [
        (
            "reader",
            r#"import Foundation
enum ReaderLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    let file = Bundle.main.resourceURL!.appendingPathComponent("Example/data.txt")
    print(try String(contentsOf: file, encoding: .utf8))
    return { print("reader closed") }
  }
}"#,
        ),
        (
            "gate",
            r#"import Foundation
enum GateLaunch: ExactLaunchPart {
  static func launch() throws -> () -> Void {
    print("gate open")
    if CommandLine.arguments.contains("--refuse") { throw CocoaError(.userCancelled) }
    return { print("gate closed") }
  }
}"#,
        ),
    ] {
        let root = app.join(format!("modules/{name}/apple/launch"));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(format!("{name}.swift")), source).unwrap();
    }
    let host = exact_macos::build::build_or_stamp_dev_host_generation(app, cache, Some(3)).unwrap();
    assert!(host.bundle.starts_with(cache.join("app-gen-3")));
    let log = app.join("events");
    for mode in ["--refuse", "--refuse-props", "normal", "--close-at-quit"] {
        let report = app.join(format!("{mode}.json"));
        let mut cmd = Command::new(&host.executable);
        cmd.current_dir(app)
            .env("CFFIXED_USER_HOME", app)
            .args([
                "--exact-background",
                "--exact-exit-after-probe",
                "--exact-probe",
            ])
            .arg(&report)
            .stdout(fs::File::create(&log).unwrap());
        if mode != "normal" {
            cmd.arg(mode);
        }
        if mode != "--refuse" {
            cmd.args([
                "--exact-script",
                "scroll:rows:900;scroll-settle:rows;press:other",
            ]);
        }
        let status = run_probe_command(&host.executable, &mut cmd);
        let events = fs::read_to_string(&log).unwrap();
        if mode == "--refuse" {
            assert!(!status.success() && !report.exists());
            assert_eq!(events, "sample data\ngate open\nreader closed\n");
        } else {
            assert!(status.success());
            let scene = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
            let labels = probe_texts(&scene);
            assert!(
                labels.contains(&"mounted") && !labels.contains(&"stale"),
                "{scene}"
            );
            assert_eq!(scene["script"]["steps"], 3, "{scene}");
            assert_eq!(scene["script"]["missed"], serde_json::json!([]), "{scene}");
            assert_eq!(scene["window_count"], 2, "{scene}");
            let recovery = if mode == "--refuse-props" {
                "panel recovered\n"
            } else {
                ""
            };
            assert_eq!(
                events,
                format!("sample data\ngate open\n{recovery}panel module closed\nauxiliary module closed\ngate closed\nreader closed\n")
            );
        }
    }
}

pub(super) fn check_image_results(app: &Path, out: &Path) {
    let fixture = r#"component App:
  state fallback = false
  state photos = 0
  state symbols = 0
  state failures = 0
  state reason = ""
  action photoLoaded:
    photos = photos + 1
  action symbolLoaded:
    symbols = symbols + 1
  action failed(message: string):
    failures = failures + 1
    reason = message
    fallback = true
  view:
    column:
      image (fallback ? "assets/sample.png" : "assets/missing.png") width=80 height=40 load=photoLoaded error=failed
      image "symbol:sf/star.fill" width=40 height=40 load=symbolLoaded
      text `${reason} ${failures}, photo ${photos}, symbol ${symbols}`
"#;
    fs::write(app.join("app.contract"), fixture).unwrap();
    let product = build_app(app, &release_in(out.join("image-results-build"))).unwrap();
    let report = out.join("image-results.json");
    let mut cmd = Command::new(&product.executable);
    cmd.args(["--exact-background", "--exact-probe"])
        .arg(&report)
        .arg("--exact-snapshot-png")
        .arg(out.join("image-results.png"))
        .arg("--exact-exit-after-probe");
    assert!(run_probe_command(&product.executable, &mut cmd).success());
    let probe = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    let texts = probe_texts(&probe);
    assert!(texts.contains(&"error 1, photo 1, symbol 1"), "{texts:?}");
}

#[test]
#[ignore = "builds and launches fresh and reused AppKit hosts"]
fn fresh_and_reused_hosts_render_the_same_plan() {
    use exact_macos::build::build_or_stamp_dev_host;
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path();
    let apps = workspace_root().join("apps");
    let render = |phase: &str| {
        let app = build_or_stamp_dev_host(&apps.join("apple-vectors"), cache).unwrap();
        let decision: serde_json::Value =
            serde_json::from_slice(&fs::read(cache.join("host-decision.json")).unwrap()).unwrap();
        assert_eq!(decision["action"], phase, "{decision}");
        let probe = run_with_probe(&app.executable, &cache.join(format!("{phase}.json")));
        assert!(probe["view_count"].as_u64().unwrap() >= 10);
        (
            app.plan_digest,
            probe["view_count"].clone(),
            probe["texts"].clone(),
        )
    };
    let fresh = render("rebuilt");
    let hello = build_or_stamp_dev_host(&apps.join("hello"), cache).unwrap();
    let plan = hello.bundle.join("Contents/Resources/plan.bin");
    let original = fs::read(&plan).unwrap();
    let record = cache.join("host-decision.json");
    fs::remove_file(&record).unwrap();
    fs::create_dir(&record).unwrap();
    assert!(build_or_stamp_dev_host(&apps.join("apple-vectors"), cache).is_err());
    assert_eq!(
        fs::read(plan).unwrap(),
        original,
        "failed publication replaced Hello"
    );
    fs::remove_dir(record).unwrap();
    assert_eq!(render("reused"), fresh);
}

#[test]
#[ignore = "builds the module guide example and launches two AppKit processes"]
fn process_identity_survives_refresh_windows_and_runtime_replacement() {
    let name = "ProcessIdentity";
    let home = build_window_fixture(
        &workspace_root().join("apps/process-identity"),
        &workspace_root().join("target/macos-process-identity"),
        name,
        include_str!("ProcessIdentity.swift"),
        WindowMode::Offscreen,
    );
    let launch = || {
        run_window(&home, name, ["--exact-background"]);
        let report = fs::read(home.path().join("identity.json")).unwrap();
        serde_json::from_slice::<[String; 4]>(&report).unwrap()
    };
    let stable = |values: &[String; 4]| {
        !values[0].is_empty() && values.iter().all(|value| value == &values[0])
    };
    let valid = |a: &[String; 4], b: &[String; 4]| stable(a) && stable(b) && a[0] != b[0];
    let mut first = launch();
    let next = launch();
    assert!(
        valid(&first, &next),
        "initial, refresh, second window, replacement: {first:?}, relaunched: {next:?}"
    );

    // Reject a value persisted across launches and one scoped to the second window.
    assert!(!valid(&first, &first));
    first[2] = next[2].clone();
    assert!(!valid(&first, &next));
}

#[test]
#[ignore = "packages a release app whose engine runs on a worker thread"]
fn seeded_worker_probe_misses_text_a_person_cannot_type() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.example.workertype","name":"WorkerType"}}"#,
    )
    .unwrap();
    let source = r#"component App:
  state query = ""
  state sent = 0
  state blurs = 0
  state day = "2026-01-01"
  state clock = "10:00"
  state rows = range(40)
  action leave:
    blurs = blurs + 1
  action edit(value: string):
    query = value
  action send:
    sent = sent + 1
  view:
    column width="100%" height="100%":
      input value=query input=edit submit=send blur=leave aria-label="Query" testId="query" width=120 height=24
      input value=query input=edit submit=send aria-label="Locked" testId="locked" disabled=true width=120 height=24
      input value=query input=edit aria-label="Fixed" testId="fixed" readonly=true width=120 height=24
      column inert=true:
        input value=query input=edit submit=send aria-label="Inert" testId="inert" width=120 height=24
      input value=query aria-label="Shown" testId="shown" width=120 height=24
      input aria-label="Free" testId="free" width=120 height=24
      input value=query submit=send pointer-events="none" aria-label="Ghost" testId="ghost" width=120 height=24
      input type="date" bind=day min="2026-01-01" max="2026-12-31" aria-label="Day" testId="day"
      input type="time" bind=clock min="09:00" max="17:00" aria-label="Clock" testId="clock"
      text `echo:${query}` testId="echo"
      text `Sent ${sent}` testId="sent"
      text `Blurs ${blurs}` testId="blurs"
      list virtualized=true width="100%" height=200:
        for i in rows key=i:
          row width="100%" height=40:
            text `Row ${i}`
"#;
    fs::write(app.join("app.contract"), source).unwrap();
    let plan = contract::compile(source).unwrap();
    let config = exact_macos::MacosAppConfig::load(app).unwrap();
    assert!(exact_macos::build::select_for_plan(&plan, &config, true).worker_engine);
    let built = build_app(
        app,
        &release_in(workspace_root().join("target/macos-worker-type")),
    )
    .unwrap();
    let run = |script: &str| {
        run_with_probe_and_script(&built.executable, &app.join("report"), Some(script))
    };

    // A worker post does not report these refusals, so the host checks each target.
    let refused = check_refusals(
        run,
        &[
            "type:locked:blocked",
            "type:fixed:blocked",
            "type:inert:blocked",
            "type:shown:blocked",
            "type:free:blocked",
            "type:echo:blocked",
        ],
    );
    assert!(probe_texts(&refused).contains(&"echo:"), "{refused}");

    let typed = run("type:locked:blocked;type:query:ok;type:query:ok");
    assert_eq!(
        typed["script"]["missed"],
        serde_json::json!(["type:locked:blocked"]),
        "{typed}"
    );
    assert_eq!(typed["script"]["steps"], 2, "{typed}");
    assert!(probe_texts(&typed).contains(&"echo:ok"), "{typed}");

    let left = run("focus:query;blur:locked;blur:echo;type:query:ok;blur:query;blur:query");
    check_focus(&left, "", 3, &["blur:locked", "blur:echo", "blur:query"]);
    assert!(probe_texts(&left).contains(&"Blurs 1"), "{left}");

    let invalid = [
        "type:day:garbage",
        "type:day:2026-02-30",
        "type:day:2025-12-31",
        "type:day:2027-01-01",
        "type:clock:24:00",
        "type:clock:08:59",
        "type:clock:17:01",
    ];
    let refused = check_refusals(run, &invalid);
    for value in ["2026-01-01", "10:00"] {
        assert!(probe_texts(&refused).contains(&value), "{refused}");
    }
    let dated = run("type:day:2026-03-04;type:day:garbage;type:clock:17:00;type:query:ok");
    assert_eq!(
        dated["script"]["missed"],
        serde_json::json!(["type:day:garbage"]),
        "{dated}"
    );
    assert_eq!(dated["script"]["steps"], 3, "{dated}");
    for value in ["2026-03-04", "17:00", "echo:ok"] {
        assert!(probe_texts(&dated).contains(&value), "{dated}");
    }

    // The host checks for an enabled handler before the worker accepts the post.
    let refusals = [
        "submit:locked",
        "submit:inert",
        "submit:ghost",
        "submit:shown",
        "submit:echo",
    ];
    let sent = run(&format!("{};submit:query", refusals.join(";")));
    assert_eq!(
        sent["script"]["missed"],
        serde_json::json!(refusals),
        "{sent}"
    );
    assert_eq!(sent["script"]["steps"], 1, "{sent}");
    assert!(probe_texts(&sent).contains(&"Sent 1"), "{sent}");
}

#[test]
#[ignore = "drives a packaged AppKit alert whose cancel handler keeps it open"]
fn seeded_probe_misses_a_close_request_no_open_dialog_receives() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"org.example.probeclose","name":"ProbeClose"}}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"component App:
  state cancels = 0
  state closes = 0
  action block:
    cancels = cancels + 1
    preventDefault()
  action closed:
    closes = closes + 1
  view:
    column:
      text "Heading" testId="heading"
      text `cancels:${cancels}|closes:${closes}` testId="state"
      button commandfor="confirm" command="show-modal" testId="open":
        text "Open"
      button commandfor="pinned" command="show-modal" testId="open-pinned":
        text "Open pinned"
      button commandfor="note" command="show-modal" testId="open-note":
        text "Open note"
      dialog id="confirm" role="alertdialog" aria-label="Discard?" cancel=block close=closed testId="confirm":
        text "Unsaved work."
        button commandfor="confirm" command="close" testId="done":
          text "Done"
      dialog id="pinned" aria-label="Pinned" closedby="none" cancel=block close=closed testId="pinned":
        text "Pinned."
        button commandfor="pinned" command="close":
          text "OK"
      dialog id="note" aria-label="Note" close=closed testId="note":
        text "Note."
"#,
    )
    .unwrap();
    let cache = workspace_root().join("target/macos-probe-close");
    let host = exact_macos::build::build_or_stamp_dev_host(app, &cache).unwrap();
    let run = |script: &str| {
        run_with_probe_and_script(&host.executable, &app.join("report"), Some(script))
    };
    let state = |probe: &serde_json::Value, expected: &str| {
        assert!(probe_texts(probe).contains(&expected), "{probe}");
    };

    // Neither a label nor a closed dialog can receive the request.
    let refused = run("request-close:heading;request-close:confirm;request-close:absent");
    assert_eq!(
        refused["script"]["missed"],
        serde_json::json!([
            "request-close:heading",
            "request-close:confirm",
            "request-close:absent"
        ]),
        "{refused}"
    );
    assert_eq!(refused["script"]["steps"], 0, "{refused}");
    state(&refused, "cancels:0|closes:0");

    // An open dialog that refuses to close still received the request.
    let guarded =
        run("request-close:heading;press:open;request-close:confirm;request-close:confirm");
    assert_eq!(
        guarded["script"]["missed"],
        serde_json::json!(["request-close:heading"]),
        "{guarded}"
    );
    assert_eq!(guarded["script"]["steps"], 3, "{guarded}");
    assert_eq!(guarded["dialogs_open"], 1, "{guarded}");
    state(&guarded, "cancels:2|closes:0");

    // A dialog with `closedby="none"` takes no close request.
    let pinned = run("press:open-pinned;request-close:pinned");
    assert_eq!(
        pinned["script"]["missed"],
        serde_json::json!(["request-close:pinned"]),
        "{pinned}"
    );
    assert_eq!(pinned["script"]["steps"], 1, "{pinned}");
    assert_eq!(pinned["dialogs_open"], 1, "{pinned}");
    state(&pinned, "cancels:0|closes:0");

    // Without a `cancel` handler the request closes the dialog.
    let allowed = run("press:open-note;request-close:note");
    assert_eq!(
        allowed["script"]["missed"],
        serde_json::json!([]),
        "{allowed}"
    );
    assert_eq!(allowed["script"]["steps"], 2, "{allowed}");
    assert_eq!(allowed["dialogs_open"], 0, "{allowed}");
    state(&allowed, "cancels:0|closes:1");

    // An explicit close still dismisses the guarded dialog, which then refuses requests.
    let closed = run("press:open;request-close:confirm;press:done;request-close:confirm");
    assert_eq!(
        closed["script"]["missed"],
        serde_json::json!(["request-close:confirm"]),
        "{closed}"
    );
    assert_eq!(closed["script"]["steps"], 3, "{closed}");
    assert_eq!(closed["dialogs_open"], 0, "{closed}");
    state(&closed, "cancels:1|closes:1");
}

#[test]
#[ignore = "packages AppKit fields whose plans select no scroll view"]
fn probe_submits_a_field_without_a_scroll_view() {
    let dir = tempfile::tempdir().unwrap();
    let out = workspace_root().join("target/macos-field-submit");
    // A title selects native hints without selecting the inputs archive.
    for (name, extra, release) in [
        ("plain", "", true),
        ("hinted", r#" title="Send""#, true),
        ("development", "", false),
    ] {
        let app = dir.path().join(name);
        fs::create_dir(&app).unwrap();
        fs::write(
            app.join("app.json"),
            format!(r#"{{"app":{{"id":"org.example.submit{name}","name":"Submit"}}}}"#),
        )
        .unwrap();
        let source = format!(
            r#"component App:
  state draft = ""
  state count = 0
  action send:
    count = count + 1
  view:
    column:
      input bind=draft submit=send aria-label="Draft" testId="draft"{extra} width=120 height=24
      text `Count ${{count}}`
"#
        );
        fs::write(app.join("app.contract"), &source).unwrap();
        let plan = contract::compile(&source).unwrap();
        let config = exact_macos::MacosAppConfig::load(&app).unwrap();
        let selected = exact_macos::build::select_for_plan(&plan, &config, release);
        assert_eq!(selected.archive_plan.piece, "shown", "{name}");
        let product = build_app(
            &app,
            &MacosBuildOptions {
                release,
                unsigned: true,
                out_dir: Some(out.join(name)),
                ..Default::default()
            },
        )
        .unwrap();
        let probe = run_with_probe_and_script(
            &product.executable,
            &app.join("report.json"),
            Some("type:draft:hi;submit:draft;submit:draft"),
        );
        assert_eq!(
            probe["script"]["missed"],
            serde_json::json!([]),
            "{name} {probe}"
        );
        assert!(probe_texts(&probe).contains(&"Count 2"), "{name} {probe}");
    }
}

#[test]
#[ignore = "builds and launches a localized development app"]
fn development_window_uses_the_device_language_and_hour_cycle() {
    localized_window("", "")
}

#[test]
#[ignore = "builds and launches a localized collection app"]
fn collection_window_uses_the_device_language_and_hour_cycle() {
    localized_window(
        r#"type Note = { id: string }
collection notes: Note key id origin:
  order (id)
"#,
        r#"      list virtualized=true height=240 estimated-item-height=48:
        for n in notes:
          row height=48:
            text n.id
"#,
    )
}

fn localized_window(declarations: &str, list: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let strings = app.join("strings");
    fs::create_dir_all(&strings).unwrap();
    fs::write(strings.join("en.json"), r#"{"label":"Title"}"#).unwrap();
    fs::write(strings.join("de.json"), r#"{"label":"Titel"}"#).unwrap();
    fs::copy(
        workspace_root().join("apps/notes/fixtures/local/app.json"),
        app.join("app.json"),
    )
    .unwrap();
    let source = r#"component App:
  state initial = t("label")
  action english:
    setLocale("en")
  action restore:
    setLocale("")
  view:
    column:
      text initial
      text t("label")
      text formatTime(46800000, 0, "short")
      button "English" press=english testId="english"
      button "System" press=restore testId="restore"
"#;
    fs::write(
        app.join("app.contract"),
        format!("{declarations}{source}{list}"),
    )
    .unwrap();
    let host =
        exact_macos::build::build_or_stamp_dev_host(&app, &dir.path().join("cache")).unwrap();
    for (script, label) in [
        ("press:english", "Title"),
        ("press:english;press:restore", "Titel"),
    ] {
        let report = dir.path().join("probe.json");
        let mut cmd = Command::new(&host.executable);
        cmd.args([
            "-AppleLanguages",
            "(de-AT)",
            "-AppleLocale",
            "en_US@hours=h23",
            "--exact-background",
            "--exact-script",
            script,
            "--exact-exit-after-probe",
            "--exact-probe",
        ])
        .arg(&report)
        .arg("--exact-origin-dir")
        .arg(dir.path().join("data"));
        assert!(run_probe_command(&host.executable, &mut cmd).success());
        let probe = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        let texts = probe_texts(&probe);
        assert!(texts.starts_with(&["Titel", label, "13:00"]), "{texts:?}");
    }
}

#[test]
#[ignore = "builds a release app and re-signs its unsigned copy for a disk image"]
fn mcp_relay_is_signed_inside_the_release_and_disk_image() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    for name in ["app.contract", "store.rs"] {
        fs::copy(
            workspace_root().join("host/macos/tests/mail").join(name),
            app.join(name),
        )
        .unwrap();
    }
    fs::write(app.join("app.json"),
        r#"{"app":{"name":"Mail","id":"test.mail"},"host":{"macos":{"store":true,"mcpRelay":true}}}"#,
    ).unwrap();
    let mut options = release_in(workspace_root().join("target/macos-mcp"));
    options.signing_identity = Some("-".into());
    let mut product = build_app(app, &options).unwrap();
    let helper = product.bundle.join("Contents/Helpers/exact-mcp");
    assert!(product.hardened_runtime && helper.is_file());
    let symbols = Command::new("/usr/bin/unzip")
        .arg("-Z1")
        .arg(product.dsym_archive.as_ref().unwrap())
        .output()
        .unwrap();
    let files = String::from_utf8_lossy(&symbols.stdout);
    assert!(
        symbols.status.success() && files.contains("DWARF/exact-mcp"),
        "{files}"
    );
    let unsigned = app.join("Mail.app");
    assert!(Command::new("/usr/bin/ditto")
        .arg(&product.bundle)
        .arg(&unsigned)
        .status()
        .unwrap()
        .success());
    product.bundle = unsigned;
    let helper = product.bundle.join("Contents/Helpers/exact-mcp");
    for path in [&product.bundle, &helper] {
        assert!(Command::new("/usr/bin/codesign")
            .arg("--remove-signature")
            .arg(path)
            .status()
            .unwrap()
            .success());
    }
    product.signed = false;
    product.hardened_runtime = false;
    exact_macos::package::package_dmg(&product, app, Some("-")).unwrap();
}
