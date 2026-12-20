//! Hourly real browser leg: the CLI exits during launch, then waits for the same answer.
mod support;
use exact_session::{
    api::{Answer, Op},
    client::Client,
    Hosts, Started,
};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

struct Running {
    app: PathBuf,
    dir: PathBuf,
}
impl Running {
    fn start(root: &Path, name: &str, fail: bool) -> Self {
        let app = root.join(name);
        support::copy_app(&app);
        let dir = exact_session::default_dir(&app).unwrap();
        let hosts = Hosts::default().carrier(
            "web",
            Arc::new(move |app, dir| {
                exact_session_host::stage::advance(dir, "launch")?;
                std::thread::sleep(Duration::from_secs(2));
                if fail {
                    return Err("controlled launch failure; repair the carrier".into());
                }
                Ok(Box::new(exact_session_web::Web::launch_at(app, dir)?))
            }),
        );
        let served = app.clone();
        assert!(matches!(
            exact_session::start_with(&dir, move || exact_session::core_engine(&served), hosts),
            Ok(Started::New(_))
        ));
        Self { app, dir }
    }
    fn exact(&self, words: &[&str]) -> Value {
        support::exact(&self.app, words).unwrap()
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        exact_session::close(&self.dir).unwrap();
    }
}
fn answer(e: &Value) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!([
        e["result"],
        e["findings"],
        e["verdict"],
        e["exit_code"]
    ]))
    .unwrap()
}

#[test]
#[ignore = "real browser and deliberately slow launch run hourly"]
fn hourly_handles_web_and_cli_equality() {
    let scratch = support::Scratch::new("handle-web");
    let a = Running::start(&scratch.0, "a", false);
    let b = Running::start(&scratch.0, "b", false);
    support::exact_binary();
    let initial = a.exact(&["checkpoint"])["result"]["checkpoint"].clone();
    let start = Instant::now();
    let started = a.exact(&["open", "web", "/", "--handle"]);
    let returned = start.elapsed();
    assert!(
        returned < Duration::from_millis(200),
        "handle took {returned:?}: {started}"
    );
    let handle = started["result"]["handle"]["handle"].as_str().unwrap();
    let miss = a.exact(&["wait", handle, "--within", "1"]);
    assert_eq!(miss["findings"][0]["id"], "session.wait-missed");
    assert!(miss["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains("launch"));
    let busy = a.exact(&["show", "web", "title"]);
    assert!(busy["findings"][0]["message"]
        .as_str()
        .unwrap()
        .contains(handle));
    let listed = a.exact(&["handles"]);
    assert_eq!(listed["result"]["handles"][0]["state"], "running");
    let done = a.exact(&["wait", handle, "--within", "10000"]);
    assert_eq!(done["verdict"], "pass");
    assert!(start.elapsed() >= Duration::from_secs(2));
    assert_eq!(a.exact(&["checkpoint"])["result"]["checkpoint"], initial);
    let blocked = b.exact(&["open", "web", "/"]);
    assert_eq!(
        answer(&done),
        answer(&blocked),
        "both forms return identical answer bytes"
    );
    let c = Client::connect(&a.dir).unwrap();
    let Answer::OpenDone(verdict) = c
        .call(Op::WaitHandle {
            handle: handle.into(),
            within_ms: 0,
        })
        .unwrap()
    else {
        panic!("no verdict")
    };
    // Text rendering is read through a later CLI process too.
    let text = std::process::Command::new(support::exact_binary())
        .args(["wait", handle, "--within", "0"])
        .current_dir(&a.app)
        .output()
        .unwrap();
    assert!(text.status.success());
    let rendered = String::from_utf8(text.stdout).unwrap();
    let (body, _) = rendered
        .split_once("\n\n")
        .expect("answer before command receipt");
    assert_eq!(format!("{body}\n").as_bytes(), verdict.text.as_bytes());
    let finished = b.exact(&["handles"]);
    assert_eq!(
        finished["result"]["handles"][0]["verdict"]["text"]
            .as_str()
            .unwrap()
            .as_bytes(),
        verdict.text.as_bytes()
    );
    let leases = a.exact(&["leases"]);
    assert!(leases["result"]["leases"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["resource"].as_str().unwrap().starts_with("port:") && l["alive"] == true));
    println!("real web handle returned in {returned:?}; launch and first scene {:?}; equal answer {} bytes", start.elapsed(), answer(&done).len());
    drop((a, b));
    let a = Running::start(&scratch.0, "fail-a", true);
    let b = Running::start(&scratch.0, "fail-b", true);
    let started = a.exact(&["open", "web", "/", "--handle"]);
    let handle = started["result"]["handle"]["handle"].as_str().unwrap();
    let done = a.exact(&["wait", handle, "--within", "10000"]);
    let blocked = b.exact(&["open", "web", "/"]);
    assert_ne!(done["verdict"], "pass");
    assert_eq!(
        answer(&done),
        answer(&blocked),
        "launch refusals match byte for byte"
    );
}

#[test]
#[ignore = "real browser and a development publication above the slot limit"]
fn seeded_web_admission_is_independent_of_the_session_engine() {
    let scratch = support::Scratch::new("web-admission");
    let app = &scratch.0;
    let source = app.join("app.contract");
    std::fs::write(
        app.join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    let run = |words: &[&str]| support::exact(app, words).unwrap();
    let pass = |words: &[&str]| {
        let result = run(words);
        assert_eq!(result["verdict"], "pass", "{words:?}: {result}");
        result
    };
    let refused = |words: &[&str], cause: &str| {
        let result = run(words);
        let finding = &result["findings"][0];
        assert_eq!(finding["id"], "session.refused", "{result}");
        let message = finding["message"].as_str().unwrap();
        assert!(
            message.starts_with(&format!("exact {}:", words[0])),
            "{message}"
        );
        for part in ["engine", cause] {
            assert!(message.contains(part), "missing {part} in {message}");
        }
    };

    // Mutate only the address of the button so the CLI can press the fixture.
    let pointer = include_str!("../../web/tests/fixtures/pointer-rows.contract")
        .replace("button \"Hold\"", "button \"Hold\" testId=\"hold\"");
    std::fs::write(&source, &pointer).unwrap();
    pass(&["open", "web", "/"]);
    pass(&["press", "web", "hold"]);
    let counts = pass(&["show", "web", "counts"]);
    assert_eq!(counts["result"]["texts"], serde_json::json!(["1/1/1"]));
    refused(&["show", "counts"], "pointerdown");
    assert_eq!(answer(&pass(&["show", "web", "counts"])), answer(&counts));
    assert_eq!(
        pass(&["close"])["result"]["closed"],
        serde_json::json!(["web"])
    );

    // Distinct components put 65,536 leaves in the plan before their containers.
    let mut imports = String::new();
    let mut body = String::from("component App:\n  view:\n    column:\n");
    let rows = "      text \"row\"\n".repeat(256);
    for n in 0..256 {
        let name = format!("Group{n}");
        imports += &format!("use {name} from \"./{name}.contract\"\n");
        body += &format!("      {name}()\n");
        let group = format!("component {name}:\n  view:\n    column:\n{rows}");
        std::fs::write(app.join(format!("{name}.contract")), group).unwrap();
    }
    body += "      text \"Last\" testId=\"last\"\n";
    std::fs::write(&source, imports + &body).unwrap();
    let started = pass(&["open", "web", "/", "--handle"]);
    let handle = started["result"]["handle"]["handle"].as_str().unwrap();
    pass(&["wait", handle, "--within", "120000"]);
    let before = pass(&["show", "web", "last"]);
    assert_eq!(before["result"]["texts"], serde_json::json!(["Last"]));
    refused(&["open", "/"], "nodes.boot-budget");
    refused(
        &["wait", "--presented", "--within", "0"],
        "nodes.boot-budget",
    );
    assert_eq!(answer(&pass(&["show", "web", "last"])), answer(&before));
    pass(&["close"]);

    // Starting the engine after browser input gives the same answers as a fresh session.
    let counter = "component App:\n  state n = 0\n  action bump:\n    n = n + 1\n  view:\n    column:\n      button \"Bump\" press=bump testId=\"bump\"\n      text n.toString() testId=\"count\"\n";
    std::fs::write(&source, counter).unwrap();
    let walk = || {
        [
            answer(&pass(&["open", "/"])),
            answer(&pass(&["show", "count"])),
            answer(&pass(&["press", "bump"])),
            answer(&pass(&["show", "count"])),
        ]
    };
    let fresh = walk();
    pass(&["close"]);
    pass(&["open", "web", "/"]);
    pass(&["press", "web", "bump"]);
    let web = pass(&["show", "web", "count"]);
    assert_eq!(web["result"]["texts"], serde_json::json!(["1"]));
    // A change between opens distinguishes deferral from an eager, ignored admission.
    std::fs::write(&source, pointer).unwrap();
    refused(&["open", "/"], "pointerdown");
    std::fs::write(&source, counter).unwrap();
    assert_eq!(walk(), fresh);
    pass(&["press", "bump"]);
    let publication = pass(&["why", "web/publication"]);
    assert_eq!(
        publication["result"]["checkpoint"],
        web["result"]["checkpoint"]
    );
    assert_eq!(answer(&pass(&["show", "web", "count"])), answer(&web));
    let again = pass(&["open", "web", "/", "--handle"]);
    assert_eq!(again["result"]["checkpoint"], web["result"]["checkpoint"]);
    let handle = again["result"]["handle"]["handle"].as_str().unwrap();
    pass(&["wait", handle, "--within", "10000"]);
    pass(&["close"]);
}
