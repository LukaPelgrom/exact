//! The shared notes walk, through the built command and the real iOS carrier.
#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use serde_json::Value;
use std::{path::Path, process::Command, time::Instant};
#[path = "../../tests/support/walk.rs"]
mod walk;
struct Closing(std::path::PathBuf, std::path::PathBuf, Vec<u8>);
impl Drop for Closing {
    fn drop(&mut self) {
        if exact_session::socket(&self.0).exists() {
            exact_session::close(&self.0).expect("close the session this check started");
        }
        if std::fs::read(&self.1).ok().as_ref() != Some(&self.2) {
            std::fs::write(&self.1, &self.2).expect("restore the design this walk edited");
        }
    }
}
fn exact(app: &Path, words: &[&str]) -> Result<Value, String> {
    let output = Command::new(tools::tool(
        &exact_apple_tool::root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    ))
    .args(words)
    .arg("--json")
    .current_dir(app)
    .output()
    .map_err(|e| e.to_string())?;
    let answer: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("{e}: {}", String::from_utf8_lossy(&output.stderr)))?;
    use std::io::Write;
    let mut trace = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(exact_apple_tool::root().join("target/ios-cli-transcript.jsonl"))
        .unwrap();
    writeln!(trace, "{}", serde_json::json!([words, &answer])).unwrap();
    Ok(answer)
}
#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn notes_cli_ios() {
    let _ = tools::tool(
        &exact_apple_tool::root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    );
    let fixture = std::env::temp_dir().join(format!("ex3-cli-notes-{}", std::process::id()));
    let app = fixture.join("notes");
    struct Remove(std::path::PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let _remove = Remove(fixture);
    exact_session::copy_app(&exact_apple_tool::root().join("apps/notes"), &app).unwrap();
    let dir = exact_session::default_dir(&app).unwrap();
    assert!(
        !exact_session::socket(&dir).exists(),
        "a session already runs; close it first"
    );
    let _closing = Closing(
        dir.clone(),
        app.join("app.forma"),
        std::fs::read(app.join("app.forma")).unwrap(),
    );
    let transcript = exact_apple_tool::root().join("target/ios-cli-transcript.jsonl");
    std::fs::write(&transcript, "").unwrap();
    let started = Instant::now();
    let start = exact(&app, &["open", "/"]).unwrap();
    assert_eq!(start["verdict"], "pass");
    let result = walk::edits(&app, Some("ios"), "kept", "replayed");
    let leases = exact_apple_tool::simulator::leases(&dir.join("ios"))
        .expect("read the launched host lease");
    assert_eq!(leases.len(), 1, "one lease belongs to this host");
    let device = leases[0]["device"]
        .as_str()
        .expect("the launched host records its device")
        .to_owned();
    let closed = walk::close(&app, &dir, &["ios"]);
    let trace = std::fs::read_to_string(&transcript).unwrap();
    eprintln!(
        "iOS CLI: {} processes, {:.3}s; {result:?}",
        trace.lines().count(),
        started.elapsed().as_secs_f64()
    );
    assert_eq!(closed, Ok(()));
    assert!(!exact_session::socket(&dir).exists());
    assert!(
        !exact_session_host::lease::Registry::machine()
            .unwrap()
            .list()
            .unwrap()
            .iter()
            .any(|lease| lease.resource == format!("simulator:pool:{device}")
                && lease.holder.session == dir.file_name().unwrap().to_str().unwrap()),
        "close leaves its device leased"
    );
    let host_dir = dir.join("ios");
    let leases = if host_dir.exists() {
        exact_apple_tool::simulator::leases(&host_dir).unwrap()
    } else {
        vec![]
    };
    assert!(leases.is_empty(), "close leaves this session's leases");
    assert!(!dir.exists());
    eprintln!("iOS close: device {device} released; 0 leases; host and session directories absent");
    assert_eq!(result, Ok(()));
}

#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn stale_transport_does_not_block_a_fresh_launch() {
    let name = format!("failed-{}", std::process::id());
    let root = std::env::temp_dir().join(format!("ex-ios-{name}"));
    let socket = std::path::PathBuf::from(format!("/tmp/ex3-ios-{name}.sock"));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&socket)
        .unwrap();
    let fixture = staged_app("notes", "stale-transport");
    let launched = exact_session_ios::Ios::launch(&name, &fixture.0, &root);
    assert!(socket.exists(), "the stale endpoint is still occupied");
    std::fs::remove_file(socket).unwrap();
    drop(launched.expect("a fresh endpoint ignores the stale socket"));
    assert!(exact_apple_tool::simulator::leases(&root)
        .unwrap()
        .is_empty());
    assert!(!exact_session_host::lease::Registry::machine()
        .unwrap()
        .list()
        .unwrap()
        .iter()
        .any(|lease| lease.holder.session == name));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn notes_cli_token_colour() {
    let _ = tools::tool(
        &exact_apple_tool::root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    );
    let fixture = staged_app("notes", "token-colour");
    let app = &fixture.0;
    let dir = exact_session::default_dir(app).unwrap();
    assert!(!exact_session::socket(&dir).exists());
    let design = app.join("app.forma");
    let original = std::fs::read(&design).unwrap();
    let _closing = Closing(dir.clone(), design.clone(), original.clone());
    for words in [
        vec!["open", "/"],
        vec!["open", "ios", "/"],
        vec!["answer", "ios", "1", "--body", "data/notes.json"],
    ] {
        let answer = exact(app, &words).unwrap();
        assert_eq!(answer["verdict"], "pass", "{words:?}: {answer}");
    }
    let style = || {
        let answer = exact(
            app,
            &["style", "ios", "title-1", "--property", "text_color"],
        )
        .unwrap();
        assert_eq!(answer["verdict"], "pass", "{answer}");
        answer["result"]["value"].as_str().unwrap().to_owned()
    };
    assert_eq!(style(), "#1d4ed8ff");
    let mut times = Vec::new();
    for index in 0..10 {
        let (value, colour) = if index % 2 == 0 {
            ("#B91C1C", "#b91c1cff")
        } else {
            ("#1d4ed8", "#1d4ed8ff")
        };
        let start = Instant::now();
        let answer = exact(app, &["set-token", "ios", "note.ink", "--value", value]).unwrap();
        assert_eq!(answer["verdict"], "pass", "{answer}");
        assert_eq!(answer["result"]["applied"], "kept");
        assert_eq!(style(), colour);
        times.push(start.elapsed().as_secs_f64() * 1000.);
    }
    eprintln!("ten command-to-UIKit edits, milliseconds: {times:?}");
    times.sort_by(f64::total_cmp);
    eprintln!(
        "median {:.3} ms, range {:.3}..{:.3} ms",
        (times[4] + times[5]) / 2.,
        times[0],
        times[9]
    );
    assert_eq!(std::fs::read(design).unwrap(), original);
    walk::close(app, &dir, &["ios"]).unwrap();
}

/// `scroll` and `clock` aimed at iOS through the built command, on the list fixture: three
/// scrolls to the end ask pages 2, 3 and 4, the fourth asks nothing; the clock short of the
/// debounce asks nothing and past it asks the search once.
#[test]
#[ignore = "leases an iOS simulator and runs the list fixture"]
fn list_scroll_and_clock_cli_ios() {
    let _ = tools::tool(
        &exact_apple_tool::root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    );
    let fixture = staged_app("apple-list", "scroll-clock");
    let app = &fixture.0;
    let dir = exact_session::default_dir(app).unwrap();
    assert!(
        !exact_session::socket(&dir).exists(),
        "a session already runs; close it first"
    );
    let run = |words: &[&str]| {
        let answer = exact(app, words).unwrap();
        assert_eq!(answer["verdict"], "pass", "{words:?}: {answer}");
        eprintln!(
            "exact {}\n{}",
            words.join(" "),
            answer["text"].as_str().unwrap_or_default()
        );
        answer["result"].clone()
    };
    let outstanding = |want: &[&str]| {
        let result = run(&["requests", "ios"]);
        let asked = result["outstanding"].as_array().unwrap().clone();
        let urls: Vec<_> = asked
            .iter()
            .map(|w| w["url"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(urls, want);
        asked.first().map(|w| w["ticket"].to_string())
    };
    let walked = std::panic::catch_unwind(|| {
        run(&["open", "/"]);
        run(&["open", "ios", "/"]);
        let mut ticket = outstanding(&["https://list.example/rows/1"]).unwrap();
        run(&["answer", "ios", &ticket, "--body", "data/page-1.json"]);
        for n in 2..=5 {
            let scrolled = run(&["scroll", "ios", "rows", "--to", "end"]);
            let offset = scrolled["position"]["offset"].as_f64().unwrap();
            let maximum = scrolled["position"]["maximum"].as_f64().unwrap();
            assert!((offset - maximum).abs() <= maximum.abs().max(1.) * f64::from(f32::EPSILON));
            if n == 5 {
                outstanding(&[]);
                break;
            }
            ticket = outstanding(&[&format!("https://list.example/rows/{n}")]).unwrap();
            run(&[
                "answer",
                "ios",
                &ticket,
                "--body",
                &format!("data/page-{n}.json"),
            ]);
        }
        run(&["type", "ios", "search", "--text", "a"]);
        run(&["clock", "ios", "+299"]);
        outstanding(&[]);
        run(&["clock", "ios", "+1"]);
        outstanding(&["https://list.example/search/a"]);
        run(&["scroll", "ios", "rows", "--to", "100"]);
    });
    let closed = walk::close(app, &dir, &["ios"]);
    walked.unwrap();
    assert_eq!(closed, Ok(()));
}

#[test]
#[ignore = "leases an iOS simulator"]
fn state_and_presented_wait_rows_ios() {
    let fixture = staged_app("notes", "state-wait");
    let app = &fixture.0;
    let dir = exact_session::default_dir(app).unwrap();
    assert!(!exact_session::socket(&dir).exists());
    let _closing = Closing(
        dir,
        app.join("app.forma"),
        std::fs::read(app.join("app.forma")).unwrap(),
    );
    assert_eq!(
        exact(app, &["open", "/notes/1"]).unwrap()["verdict"],
        "pass"
    );
    assert_eq!(
        exact(app, &["open", "ios", "/notes/1"]).unwrap()["verdict"],
        "pass"
    );
    for (words, expected) in [
        (
            vec!["wait", "ios", "--state", "draft == \"\"", "--within", "0"],
            "pass",
        ),
        (
            vec![
                "wait",
                "ios",
                "--state",
                "draft == \"ready\"",
                "--within",
                "0",
            ],
            "session.wait-missed",
        ),
        (
            vec!["wait", "ios", "--state", "draft", "--within", "0"],
            "session.refused",
        ),
        (
            vec!["wait", "ios", "--state", "title == \"\"", "--within", "0"],
            "session.refused",
        ),
        (vec!["wait", "ios", "--presented", "--within", "0"], "pass"),
        (
            vec!["wait", "ios", "999999", "--presented", "--within", "0"],
            "session.wait-missed",
        ),
        (
            vec!["wait", "ios", "invalid", "--presented", "--within", "0"],
            "session.conflicting-arguments",
        ),
    ] {
        let answer = exact(app, &words).unwrap();
        eprintln!("iOS {}: {answer}", words.join(" "));
        if expected == "pass" {
            assert_eq!(answer["verdict"], "pass");
        } else {
            assert_eq!(answer["findings"][0]["id"], expected);
        }
        if expected == "session.wait-missed" {
            let last = answer["findings"][0]["message"].as_str().unwrap();
            if words.contains(&"--state") {
                assert!(last.contains("false") && last.contains("left") && last.contains("right"));
            } else {
                for word in ["engine", "applied", "presented"] {
                    assert!(last.contains(word));
                }
            }
        }
    }
    assert_eq!(
        exact(app, &["type", "ios", "title", "--text", "ready"]).unwrap()["verdict"],
        "pass"
    );
    // Typed into the simulator alone: the session's engine still holds the empty draft.
    let wait = |host: Option<&str>, expression: &str| {
        let mut words = vec!["wait"];
        words.extend(host);
        words.extend(["--state", expression, "--within", "0"]);
        exact(app, &words).unwrap()
    };
    let host = wait(Some("ios"), "draft == \"ready\"");
    eprintln!("iOS state hold after typing: {host}");
    assert_eq!(host["verdict"], "pass", "the simulator's state: {host}");
    let engine = wait(None, "draft == \"ready\"");
    assert_eq!(
        engine["findings"][0]["id"], "session.wait-missed",
        "{engine}"
    );
    let miss = wait(Some("ios"), "draft == \"other\"");
    eprintln!("iOS state miss: {miss}");
    let last = miss["findings"][0]["message"].as_str().unwrap();
    assert!(
        last.contains("= false; left = \"ready\"; right = \"other\""),
        "a miss names both sides' last values: {last}"
    );
    let shown = exact(app, &["show", "ios"]).unwrap();
    eprintln!("iOS screen: {}", shown["result"]);
    assert_eq!(shown["verdict"], "pass", "{shown}");
    let texts = shown["result"]["texts"].as_array().unwrap();
    for text in ["ready", "Save"] {
        assert!(texts.iter().any(|t| t == text), "{text} on screen: {shown}");
    }
}

#[test]
#[ignore = "walks routed tabs and visible-text waits through the real iOS session"]
fn routed_tabs_show_and_wait_follow_visible_content() {
    let _ = tools::tool(
        &exact_apple_tool::root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    );
    let fixture = staged_app("apple-tabs", "tab-walk");
    let app = &fixture.0;
    let dir = exact_session::default_dir(app).unwrap();
    assert!(
        !exact_session::socket(&dir).exists(),
        "fixture session is already in use"
    );
    struct Close(std::path::PathBuf);
    impl Drop for Close {
        fn drop(&mut self) {
            if exact_session::socket(&self.0).exists() {
                exact_session::close(&self.0).unwrap();
            }
        }
    }
    let _close = Close(dir);
    assert_eq!(exact(app, &["open", "/"]).unwrap()["verdict"], "pass");
    assert_eq!(
        exact(app, &["open", "ios", "/"]).unwrap()["verdict"],
        "pass"
    );
    for (button, text) in [
        (None, "Products"),
        (Some("tab-search"), "Search products"),
        (Some("tab-saved"), "Saved products"),
        (Some("tab-home"), "Products"),
        (Some("pending"), "Product detail"),
        (Some("tab-search"), "Search products"),
        (Some("tab-home"), "Product detail"),
    ] {
        if let Some(button) = button {
            let r = exact(app, &["press", "ios", button]).unwrap();
            assert_eq!(r["verdict"], "pass", "{r}");
        }
        for words in [
            vec!["show", "ios"],
            vec!["show", "ios", "root"],
            vec!["show", "ios", "outlet"],
        ] {
            let r = exact(app, &words).unwrap();
            assert_eq!(r["verdict"], "pass", "{r}");
            assert!(r["result"].to_string().contains(text), "{r}");
        }
    }
    assert_eq!(exact(app, &["back", "ios"]).unwrap()["verdict"], "pass");
    let covered = exact(app, &["press", "ios", "cover"]).unwrap();
    assert_eq!(covered["verdict"], "pass", "{covered}");
    let whole = exact(app, &["show", "ios"]).unwrap();
    assert!(
        !whole["result"].to_string().contains("\"Products\""),
        "{whole}"
    );
    let hidden = exact(app, &["show", "ios", "pending"]).unwrap();
    assert_eq!(hidden["exit_code"], 1, "{hidden}");
    assert_eq!(hidden["findings"][0]["id"], "session.refused", "{hidden}");
    assert!(hidden.to_string().contains("not visible"), "{hidden}");
    let wait = exact(
        app,
        &[
            "wait", "ios", "pending", "--shows", "Products", "--within", "100",
        ],
    )
    .unwrap();
    assert_eq!(wait["exit_code"], 1, "{wait}");
    assert_eq!(wait["findings"][0]["id"], "session.wait-missed", "{wait}");
    assert!(
        wait.to_string().contains("pending") && wait.to_string().contains("not visible"),
        "{wait}"
    );
    let restored = exact(app, &["press", "ios", "uncover"]).unwrap();
    assert_eq!(restored["verdict"], "pass", "{restored}");
    let show = exact(app, &["show", "ios", "pending"]).unwrap();
    assert_eq!(show["verdict"], "pass", "{show}");
}

#[test]
#[ignore = "refuses an ambiguous scroller on an iOS simulator"]
fn open_reports_the_frame_refusal() {
    let app = tempfile_app("frame", include_str!("support/refused_frame.contract"));
    let at = |url| exact(&app.0, &["open", "ios", url]).unwrap();
    let cold = at("/invalid");
    assert_eq!(cold["findings"][0]["id"], "session.refused", "{cold}");
    assert!(
        cold["result"]["checkpoint"]
            .as_str()
            .unwrap()
            .starts_with("0."),
        "{cold}"
    );
    let ready = at("/");
    assert_eq!(ready["verdict"], "pass", "{ready}");
    let checkpoint = ready["result"]["checkpoint"].as_str().unwrap();
    let show = || exact(&app.0, &["show", "ios", "ready"]).unwrap();
    let requests = || exact(&app.0, &["requests", "ios"]).unwrap();
    assert_eq!(show()["result"]["texts"], serde_json::json!(["Ready"]));
    let before = requests();
    assert_eq!(before["result"]["outstanding"].as_array().unwrap().len(), 1);
    let refused = at("/invalid");
    assert_eq!(refused["exit_code"], 1, "{refused}");
    assert_eq!(
        refused["result"]["checkpoint"],
        ready["result"]["checkpoint"]
    );
    assert_eq!(refused["findings"][0]["id"], "session.refused", "{refused}");
    assert!(
        refused["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains("navigationScroll `content` names multiple nodes in its route"),
        "{refused}"
    );
    assert_eq!(requests()["result"], before["result"]);
    assert_eq!(show()["result"]["texts"], serde_json::json!(["Ready"]));
    let unknown = at("/absent");
    assert_eq!(unknown["result"]["checkpoint"], checkpoint, "{unknown}");
    let replayed = exact(&app.0, &["reopen", "ios", checkpoint]).unwrap();
    assert_eq!(replayed["result"]["url"], "/", "{replayed}");
    assert_eq!(
        requests()["result"]["outstanding"],
        before["result"]["outstanding"]
    );
}

struct Fixture(std::path::PathBuf);

#[test]
#[ignore = "checks actual point admission on a real iOS simulator"]
fn typing_and_scrolling_require_the_hit_target() {
    let app = tempfile_app(
        "covered-input",
        include_str!("support/covered-input.contract"),
    );
    let run = |words: &[&str]| exact(&app.0, words).unwrap();
    let start = run(&["open", "ios", "/"]);
    assert_eq!(start["verdict"], "pass", "{start}");
    let mut failures = vec![];
    for words in [
        &["type", "ios", "field", "--text", "Covered"][..],
        &["scroll", "ios", "list", "--to", "end"][..],
    ] {
        let answer = run(words);
        if answer["findings"][0]["id"] != "session.refused"
            || answer["result"]["checkpoint"] != start["result"]["checkpoint"]
        {
            failures.push(format!("{words:?}: {answer}"));
        }
    }
    let before = run(&["show", "ios", "draft"]);
    if before["result"]["texts"] != serde_json::json!(["Initial"]) {
        failures.push(format!("a covered field changed: {before}"));
    }
    assert_eq!(run(&["press", "ios", "uncover"])["verdict"], "pass");
    assert_eq!(
        run(&["type", "ios", "field", "--text", "New"])["verdict"],
        "pass"
    );
    let scrolled = run(&["scroll", "ios", "list", "--to", "end"]);
    assert_eq!(scrolled["verdict"], "pass", "{scrolled}");
    assert!(scrolled["result"]["position"]["offset"].as_f64().unwrap() > 0.0);
    let offset = scrolled["result"]["position"]["offset"].as_f64().unwrap();
    let maximum = scrolled["result"]["position"]["maximum"].as_f64().unwrap();
    assert!((offset - maximum).abs() <= maximum.abs().max(1.) * f64::from(f32::EPSILON));
    assert_eq!(
        run(&["show", "ios", "draft"])["result"]["texts"],
        serde_json::json!(["New"])
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "presses an authored sheet and a native alert on a simulator"]
fn sheet_controls_and_alert_action_outcomes() {
    let app = tempfile_app(
        "dialog-input",
        include_str!("support/dialog-input.contract"),
    );
    let at = |words: &[&str]| exact(&app.0, words).unwrap();
    assert_eq!(at(&["open", "ios", "/"])["verdict"], "pass");
    let mut failures = vec![];
    assert_eq!(at(&["press", "ios", "open-sheet"])["verdict"], "pass");
    let sheet = at(&["press", "ios", "close-sheet"]);
    if sheet["verdict"] != "pass" {
        failures.push(format!("sheet control: {sheet}"));
        let close = at(&["close", "ios"]);
        assert_eq!(close["verdict"], "pass", "{close}");
        assert_eq!(at(&["open", "ios", "/"])["verdict"], "pass");
    } else {
        assert_eq!(
            at(&["show", "ios", "status"])["result"]["texts"],
            serde_json::json!(["Closed 1"])
        );
    }
    assert_eq!(at(&["press", "ios", "open-alert"])["verdict"], "pass");
    let action = at(&["press", "ios", "refuse-action"]);
    if !action.to_string().contains("CommitRefused") {
        failures.push(format!("alert action: {action}"));
    }
    let expected = if sheet["verdict"] == "pass" {
        "Closed 2"
    } else {
        "Closed 1"
    };
    assert_eq!(
        at(&["show", "ios", "status"])["result"]["texts"],
        serde_json::json!([expected])
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let dir = exact_session::default_dir(&self.0).unwrap();
        if exact_session::socket(&dir).exists() {
            exact_session::close(&dir).unwrap();
        }
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn staged_app(name: &str, check: &str) -> Fixture {
    let path = std::env::temp_dir().join(format!("ex-ios-{check}-{}", std::process::id()));
    exact_session::copy_app(&exact_apple_tool::root().join("apps").join(name), &path).unwrap();
    Fixture(path)
}

fn tempfile_app(name: &str, contract: &str) -> Fixture {
    let app = Fixture(std::env::temp_dir().join(format!("ex-ios-{name}-{}", std::process::id())));
    std::fs::create_dir(&app.0).unwrap();
    std::fs::write(app.0.join("app.contract"), contract).unwrap();
    std::fs::write(
        app.0.join("app.json"),
        format!(r#"{{"name":"Fixture","app":{{"id":"org.exact.{name}","name":"Fixture"}}}}"#),
    )
    .unwrap();
    app
}

#[test]
#[ignore = "drives UIKit controls on an iOS simulator"]
fn targeted_inputs_require_a_native_target() {
    let app = tempfile_app("inputs", include_str!("support/native-input.contract"));
    let run = |words: &[&str]| exact(&app.0, words).unwrap();
    let start = run(&["open", "ios", "/"]);
    assert_eq!(start["verdict"], "pass", "{start}");
    let mut failures = vec![];
    for (verb, target, extra, id) in [
        ("press", "missing", &[][..], "session.no-target"),
        (
            "type",
            "missing",
            &["--text", "Lost"][..],
            "session.no-target",
        ),
        (
            "scroll",
            "missing",
            &["--to", "end"][..],
            "session.no-target",
        ),
        ("press", "count", &[][..], "session.refused"),
        ("type", "count", &["--text", "Lost"][..], "session.refused"),
        ("scroll", "count", &["--to", "end"][..], "session.refused"),
        ("press", "disabled", &[][..], "session.refused"),
        ("press", "hidden-button", &[][..], "session.refused"),
        (
            "type",
            "disabled-field",
            &["--text", "Lost"][..],
            "session.refused",
        ),
        (
            "type",
            "hidden-field",
            &["--text", "Lost"][..],
            "session.refused",
        ),
        (
            "scroll",
            "hidden-list",
            &["--to", "end"][..],
            "session.refused",
        ),
    ] {
        let mut words = vec![verb, "ios", target];
        words.extend(extra);
        let answer = run(&words);
        let observation = run(&["show", "ios", "count"]);
        if answer["findings"][0]["id"] != id
            || !answer["findings"][0]["message"]
                .as_str()
                .is_some_and(|m| m.contains(target) && m.contains(verb))
            || answer["result"]["checkpoint"] != start["result"]["checkpoint"]
            || observation["result"]["checkpoint"] != start["result"]["checkpoint"]
            || observation["result"]["texts"] != serde_json::json!(["Count: 0"])
        {
            failures.push(format!("{verb} {target}: {answer}; observed {observation}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let empty = run(&["show", "ios", "field"]);
    assert_eq!(empty["result"]["texts"], serde_json::json!([""]), "{empty}");

    let press = run(&["press", "ios", "enabled"]);
    assert_eq!(press["result"]["through"], "platform", "{press}");
    assert_ne!(press["result"]["checkpoint"], start["result"]["checkpoint"]);
    let count = run(&["show", "ios", "count"]);
    assert_eq!(
        count["result"]["texts"],
        serde_json::json!(["Count: 1"]),
        "{count}"
    );
    let typed = run(&["type", "ios", "field", "--text", "Ready"]);
    assert_eq!(typed["result"]["through"], "platform", "{typed}");
    let field = run(&["show", "ios", "field"]);
    assert_eq!(
        field["result"]["texts"],
        serde_json::json!(["Ready"]),
        "{field}"
    );
    let scroll = run(&["scroll", "ios", "list", "--to", "end"]);
    assert_eq!(scroll["result"]["through"], "platform", "{scroll}");
    let position = &scroll["result"]["position"];
    let offset = position["offset"].as_f64().unwrap();
    let maximum = position["maximum"].as_f64().unwrap();
    assert!((offset - maximum).abs() < 0.01, "{scroll}");
    assert!(
        position["offset"].as_f64().is_some_and(|v| v > 0.0),
        "{scroll}"
    );
}

#[test]
#[ignore = "reads committed record arrays through the real iOS listener"]
fn record_array_wait_reads_ios() {
    let app = tempfile_app(
        "ios-wait-rows",
        include_str!("support/state-records.contract"),
    );
    let run = |words: &[&str]| {
        let answer = exact(&app.0, words).unwrap();
        assert_eq!(answer["verdict"], "pass", "{answer}");
    };
    run(&["open", "ios", "/"]);
    run(&["wait", "ios", "--state", "total == 3", "--within", "0"]);
    run(&["press", "ios", "change"]);
    run(&["wait", "ios", "--state", "total == 7", "--within", "0"]);
}
