use super::{examples, run, Scratch};

#[test]
fn fullscreen_commands_and_changes_name_their_supported_hosts() {
    let app = br#"component App:
  state full = false
  action changed(active: bool):
    full = active
  action toggle:
    if full:
      exitFullscreen()
    else:
      requestFullscreen("player")
  view:
    column id="player" fullscreenchange=changed:
      button "Toggle" press=toggle
"#;
    let files: super::Files = &[
        ("app.contract", app),
        (
            "app.json",
            br#"{"app":{"id":"org.example.player","name":"Player"}}"#,
        ),
    ];
    for host in ["ios", "android", "linux", "macos", "web"] {
        let (out, _) = run(&format!("exact check {host}"), files);
        assert_eq!(
            out.exit_code == 0,
            host == "web",
            "{host}: {:?}",
            out.findings
        );
        for name in ["requestFullscreen", "exitFullscreen", "fullscreenchange"] {
            let supported = host == "web" || host == "macos" && name == "exitFullscreen";
            let refusal = out.findings.iter().find(|f| f.message.contains(name));
            assert_eq!(
                refusal.is_none(),
                supported,
                "{host}: {name} {:?}",
                out.findings
            );
            if let Some(f) = refusal {
                assert!(f.message.contains("Remove"), "{host}: {f:?}");
            }
        }
    }
}

#[test]
fn web_tests_preflight_the_whole_case_before_launch() {
    let suite = br#"test "point" on web
  tap "go"
  tap "go" at 3 5
  clock settle
test "fault"
  fail call "undeclared" as unavailable times 1
test "device" on ios
  back
"#;
    let (out, _) = run(
        "exact test web screen.test.contract",
        &[("app.contract", b"broken"), ("screen.test.contract", suite)],
    );
    assert_eq!(out.exit_code, 1, "{out:?}");
    assert_eq!(out.findings.len(), 3);
    for (i, (line, reason)) in [(3, "tap"), (6, "fail"), (7, "ios")]
        .into_iter()
        .enumerate()
    {
        let row = &out.result["tests"][i];
        let finding = &out.findings[i];
        assert_eq!(finding.id, "verify.incomplete");
        let range = finding.range.as_ref().unwrap();
        assert_eq!(range.file, "screen.test.contract");
        assert_eq!(range.line, line);
        let why = row["unknown"].as_str().unwrap();
        assert!(
            why.contains(reason) && why.contains(&format!(":{line}:")),
            "{why}"
        );
        assert!(finding.message.contains(why));
        assert_eq!(row["inputs"], serde_json::json!([]));
        assert!(row["checkpoint"].is_null());
    }
}

#[test]
fn burst_needs_the_hostless_reply_schedule() {
    let suite = br#"test "edit"
  burst
    tap "go"
    type "go" "next"
"#;
    let files: super::Files = &[("app.contract", b"broken"), ("app.test.contract", suite)];
    for command in [
        "exact test web",
        "exact check web app.test.contract",
        "exact check ios app.test.contract",
    ] {
        let (out, _) = run(command, files);
        let refusal = out
            .findings
            .iter()
            .find(|f| f.message.contains("`burst`"))
            .unwrap_or_else(|| panic!("{command}: {out:?}"));
        assert!(refusal.message.contains("exact test"), "{refusal:?}");
        assert_eq!(refusal.range.as_ref().unwrap().line, 2);
    }
}

#[test]
fn host_checks_report_a_burst_beside_an_unrelated_syntax_error() {
    let suite = br#"test "edit"
  burst
    tap "go"
test "invalid"
  notACommand "go"
"#;
    for host in ["web", "ios"] {
        let (out, _) = run(
            &format!("exact check {host} app.test.contract"),
            &[("app.test.contract", suite)],
        );
        assert_eq!(out.result["errors"], 2, "{out:?}");
        for (line, reason) in [(2, "do not support `burst`"), (5, "notACommand")] {
            assert!(
                out.findings.iter().any(|f| f.message.contains(reason)
                    && f.range.as_ref().is_some_and(|r| r.line == line)),
                "{out:?}"
            );
        }
    }
}

#[test]
fn only_an_explicit_web_host_selects_browser_tests() {
    let suite = b"test \"browser\" on web\n  back\n";
    for (line, root) in [("exact test", ""), ("exact test ./web", "web/")] {
        let (out, _) = run(
            line,
            &[
                (&format!("{root}app.contract"), b"broken"),
                (&format!("{root}app.test.contract"), suite),
            ],
        );
        assert_eq!(
            out.result["tests"][0]["unknown"],
            "requires a host from web"
        );
    }
    let (out, _) = run("exact test ios", &[]);
    assert_eq!(out.findings[0].id, "cli.host-unsupported");
}

#[test]
#[ignore = "uses a real browser and its same-origin history"]
fn standalone_web_tests_use_the_selected_root_and_browser_inputs() {
    let tests = examples::authored_tests();
    let file = format!(
        r#"use Badge from "../shared/Badge.contract"
routes nav:
  tab home "/":
    detail "/detail"
  tab other "/other"
component Card:
  state query = "start"
  action change(value: string):
    query = value
  action go:
    nav = push(nav, "/detail")
  view:
    column:
      Badge()
      input value=query input=change aria-label="Search" testId="search"
      text query testId="echo"
      text top(nav).name testId="title"
      button "Go" press=go testId="go"
{}
test "no previous entry"
  expect text "badge" == "Hello"
  back
"#,
        tests.opening
    );
    let (out, _) = run(
        "exact test web components/Card.contract",
        &[
            ("app.contract", b"broken"),
            ("components/Card.contract", file.as_bytes()),
            (
                "shared/Badge.contract",
                b"component Badge:\n  view:\n    text \"Hello\" testId=\"badge\"\n",
            ),
        ],
    );
    let rows = &out.result["tests"];
    assert_eq!(out.exit_code, 1, "{out:?}");
    assert_eq!(out.findings.len(), 1, "{out:?}");
    assert_eq!(
        rows[0]["inputs"],
        serde_json::json!(["open /", "type search", "press go", "back"])
    );
    assert_eq!(rows[1]["inputs"], serde_json::json!(["open /other"]));
    assert_eq!(rows[2]["inputs"], serde_json::json!(["open /"]));
    assert!(rows[2]["failures"][0]
        .as_str()
        .unwrap()
        .contains("browser history"));
}

#[test]
fn web_tests_refuse_every_other_step_before_launch() {
    use contract_syntax::Step;
    use std::collections::BTreeSet;

    // ExpectPerf must follow Perf. A refusal names the enclosing block.
    let refused = r#"tap "id" expect refusal
tap "id" drag 10 0
scroll "id"
tap "@browser" dismissed
expect sent save times == 0
expect state x == state y
size 500x700
stored draft "old"
epoch 1
time-zone "UTC"
locale "fr-FR"
prefer prefers-color-scheme light
before data
answer fetch "/a" with 200 {}
fail fetch "/a"
answer call "op" with 1
fail call "op" as unavailable times 1
defer send saved
release send saved
pass fetch "/a"
request POST "/a" {}
fresh
seed 1
type "id" "x" expect refusal
type "id" key "Escape"
pick "id" cancel
authorize cancel
type "id" copy
clock settle
rotate portrait
fold 130
keyboard height 100
await keyboard overlap
resize 500x700
screenshot "file.png"
expect refusal "edit"
expect disabled "id"
expect focused "id"
expect layout "id" left == 0
expect name "id" == "A"
expect drag "id" has "text/plain" == "A"
reload
close
expect state x == 0
expect mediasession title == "Song"
expect mediasession has "play"
expect sound has "note"
expect wakelock held
tap midi "keys" 90 00 08
burst
    tap "id"
perf
    tap "id"
  expect perf built "id" <= 1
expect fetch "/a" method POST times == 1
expect request GET "/a"
expect no requests
expect no failures
type "id" "x" append
tap "id" modifiers "Shift"
tap "id" at 3 5
tap "id" dragenter text "A"
tap "id" drop text "A"
tap "id" hover
tap "id" dblclick
tap "id" contextmenu
tap "id" into "key"
tap "id" history -1
tap "id" pinch 2
tap "id" wheel 1 2
tap "id" mediasession "play"
"#;
    let mut suite = String::new();
    for (n, line) in refused.lines().enumerate() {
        if !line.starts_with(' ') {
            suite.push_str(&format!("test \"case {n}\"\n  "));
        }
        suite.push_str(line);
        suite.push('\n');
    }
    let tests = contract::tests(&suite).unwrap();
    let mut kinds = BTreeSet::from([
        "At",
        "Back",
        "ExpectText",
        "ExpectTree",
        "ScreenshotRegion",
        "Tap",
        "Type",
    ]);
    kinds.extend(tests.iter().flat_map(|t| t.steps.iter().map(Step::kind)));
    assert_eq!(kinds, Step::KINDS.iter().copied().collect());
    let (out, _) = run(
        "exact test web",
        &[
            ("app.contract", b"broken"),
            ("app.test.contract", suite.as_bytes()),
        ],
    );
    assert_eq!(out.findings.len(), tests.len());
    for (case, finding) in tests.iter().zip(out.findings) {
        assert_eq!(finding.id, "verify.incomplete");
        if matches!(
            case.steps[0],
            Step::DeferSend { .. } | Step::ReleaseSend { .. }
        ) {
            assert!(finding.message.contains("send saved"));
            assert!(finding.message.contains("`exact test` without a host"));
        }
        assert_eq!(
            finding.range.unwrap().line,
            case.steps[0].span().line as usize
        );
        assert!(
            finding.message.contains("web tests do not support"),
            "{}",
            finding.message
        );
    }
}

#[test]
fn the_grammar_reference_separates_the_steps_exact_test_cannot_run() {
    let examples = examples::authored_tests();
    let hostless = examples.hostless.len();
    let mut cases = examples.hostless;
    cases.extend(examples.unsupported);
    let suite = cases.concat();
    let app = br#"component App:
  state draft = "" persist
  resource meals = loadMeals() as shape string else empty()
  view:
    column:
      text(meals)
"#;
    let dir = Scratch::new(&[
        ("app.contract", app),
        ("app.test.contract", suite.as_bytes()),
    ]);
    // A request example must never reach the developer's test server.
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_exact"))
        .args(["test", "--json"])
        .current_dir(&dir.0)
        .env_remove("EXACT_TEST_SERVER")
        .env_remove("EXACT_TEST_PERSONAS")
        .output()
        .unwrap();
    let out: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {output:?}"));
    let tests = out["result"]["tests"]
        .as_array()
        .unwrap_or_else(|| panic!("{out}"));
    assert_eq!(tests.len(), cases.len());
    for (index, (source, test)) in cases.iter().zip(tests).enumerate() {
        // A supported step can still fail, for example when its target is absent.
        let refused = test["unknown"]
            .as_str()
            .is_some_and(|s| s.contains("requires a host"))
            || test["failures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.as_str().unwrap().contains("the hostless test cannot"));
        assert_eq!(refused, index >= hostless, "{source}{test}");
    }
}

#[test]
fn screenshots_are_local_to_a_case_and_need_a_presenter() {
    let save = r#"remember screenshot "stage" at 96 88 size 120 40 as typed"#;
    let check = r#"expect screenshot "stage" at 96 88 size 120 40 matches typed"#;
    let case = format!("test \"put\"\n  {save}\n  {check} within 2\n");
    let (out, _) = run(
        "exact test",
        &[
            ("app.contract", b"broken"),
            ("app.test.contract", case.as_bytes()),
        ],
    );
    let row = &out.result["tests"][0];
    assert_eq!(out.findings[0].id, "verify.incomplete", "{out:?}");
    assert!(row["unknown"].as_str().unwrap().contains("exact test web"));
    assert_eq!(row["inputs"], serde_json::json!([]));
    let steps: serde_json::Value =
        serde_json::from_str(&contract::tests_json(&contract::tests(&case).unwrap())).unwrap();
    assert_eq!(
        steps[0]["steps"],
        serde_json::json!([
            {"op":"remember-screenshot","target":"stage","rect":[96,88,120,40],"name":"typed","line":2},
            {"op":"expect-screenshot","target":"stage","rect":[96,88,120,40],"name":"typed","within":2,"line":3}
        ])
    );
    for bad in [
        format!("{case}test \"next\"\n  {check}\n"),
        case.replace(check, save).replace(" within 2", ""),
        case.replace("96 88", "-1 88"),
        case.replace("120 40", "120 0"),
        case.replace("within 2", "within 256"),
        case.replace("within 2", "within 1.5"),
        case.replacen("120 40", "40 120", 1),
    ] {
        assert!(contract::tests(&bad).is_err(), "{bad}");
    }
}

#[test]
fn check_names_the_host_for_an_inline_screenshot_test() {
    let source = r#"component App:
  view:
    box testId="stage" width=20 height=20
test "read":
  remember screenshot "stage" at 0 0 size 1 1 as original
  expect screenshot "stage" at 0 0 size 1 1 matches original
"#;
    let manifest = br#"{"name":"Stage","app":{"id":"test.stage","name":"Stage"}}"#;
    let check = |host, text: &str| {
        run(
            host,
            &[("app.contract", text.as_bytes()), ("app.json", manifest)],
        )
        .0
    };
    let out = check("exact check ios", source);
    assert_eq!(out.exit_code, 1, "{out:?}");
    assert!(out.findings[0].message.contains("exact test web"));
    assert_eq!(out.findings[0].range.as_ref().unwrap().line, 5);
    assert_eq!(check("exact check web", source).exit_code, 0);
    let app = Scratch::new(&[("app.contract", source.as_bytes()), ("app.json", manifest)]);
    for host in ["ios", "windows"] {
        let errors = contract::compile_path_ported_for_target(&app.0.join("app.contract"), host)
            .err()
            .expect("native publication must agree with admission");
        assert_eq!(errors[0].id, "screenshot-target");
    }
    let web = source.replace("\"read\":", "\"read\" on web:");
    assert_eq!(check("exact check ios", &web).exit_code, 0);
}
