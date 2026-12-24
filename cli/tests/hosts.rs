//! Host selection for session verbs (LLP 1172.025 A2a) and other verbs with optional hosts.
use exact_cli::parse::{parse, Grammar};
use exact_cli::spec::{Cancellation, OpSpec, Progress, TargetSpec};
use exact_diag::Applicability;
use exact_op::{Outcome, Request};
use std::path::Path;

fn nothing(_: &Request) -> Outcome {
    Outcome::default()
}

/// A session verb that takes a test id, aimed at `hosts` or at the engine.
fn session(verb: &'static str, hosts: &'static [&'static str]) -> OpSpec {
    let target = TargetSpec {
        name: "test-id",
        required: true,
        help: "h",
    };
    OpSpec {
        verb,
        summary: "s",
        description: "d",
        handler: nothing,
        hosts,
        engine: true,
        without_host: None,
        target: Some(target),
        flags: &[],
        args: &[],
        side_effects: &[],
        progress: Progress::None,
        cancellation: Cancellation::Instant,
        refusals: &[],
        output: "{}",
        refused: None,
    }
}

fn line(words: &str) -> Result<Request, Vec<exact_diag::Diagnostic>> {
    let ops: &'static [OpSpec] = Box::leak(Box::new([
        OpSpec {
            engine: false,
            target: None,
            ..session("help", &[])
        },
        session("show", &["web"]),
        session("press", &[]),
    ]));
    let grammar = Grammar {
        ops,
        hosts: &["web", "ios"],
        global_flags: &[],
    };
    let args: Vec<String> = words.split_whitespace().map(String::from).collect();
    parse(&grammar, &args, Path::new(".")).map(|(_, r)| r)
}

#[test]
fn a_session_verb_with_no_host_acts_on_the_engine_and_takes_a_host_its_row_names() {
    let r = line("show list").unwrap();
    assert_eq!((r.host, r.target.as_deref()), (None, Some("list")));
    let r = line("show web list").unwrap();
    assert_eq!((r.host, r.target.as_deref()), (Some("web"), Some("list")));
    assert_eq!(line("press row-1").unwrap().host, None);
}

#[test]
fn a_host_the_session_cannot_hold_is_refused_by_name() {
    let errors = line("press ios row-1").unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].id, "cli.host-unsupported");
    let message = "`press` acts on the session's engine, and the session holds no `ios`";
    assert_eq!(errors[0].message, message);
    assert_eq!(errors[0].host_fact.as_ref().unwrap().host, "ios");
    assert_eq!(
        errors[0].fixes[0].applicability,
        Applicability::PossiblyWrong
    );
    let errors = line("show ios list").unwrap_err();
    assert_eq!(errors[0].message, "`show` does not run on `ios`");
}

/// The parser hands each accepted host to the session. The record reader
/// uses the engine, and the selection pair also serves the web carrier.
#[test]
fn session_rows_take_the_hosts_they_list() {
    let session_rows = exact_cli::table::OPERATIONS.iter().filter(|o| o.engine);
    let listed: Vec<(&str, usize)> = session_rows.map(|o| (o.verb, o.hosts.len())).collect();
    assert_eq!(listed.len(), 23, "{listed:?}");
    for op in exact_cli::table::OPERATIONS.iter().filter(|op| op.engine) {
        let hosts: &[&str] = match op.verb {
            "record" => &[],
            "select" | "deselect" | "undo" => &["web"],
            _ => &["web", "ios"],
        };
        assert_eq!(op.hosts, hosts, "{}", op.verb);
    }

    let run = |words: &[&str]| {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        exact_cli::run(&words, Path::new("."))
    };
    let envelope = run(&["record", "web", "2"]);
    assert_eq!(envelope.findings[0].id, "cli.host-unsupported");
    let message = "`record` acts on the session's engine, and the session holds no `web`";
    assert_eq!(envelope.findings[0].message, message);
    let missing_session = if cfg!(unix) {
        "session.no-app"
    } else {
        "cli.host-unsupported"
    };
    let envelope = run(&["open", "web", "/"]);
    assert_eq!(envelope.findings[0].id, missing_session);
    let envelope = run(&["set-token", "web", "note.ink", "--value", "#fff"]);
    assert_eq!(envelope.findings[0].id, missing_session);
}

#[test]
fn help_and_input_schemas_explain_each_optional_host() {
    for (verb, action) in [
        ("check", "checks Contract and configured hosts"),
        ("build", "builds for the web"),
        ("dev", "serves the app interactively"),
        ("test", "runs hostless"),
    ] {
        let op = exact_cli::operation(verb).unwrap();
        let help = exact_cli::help::verb(op);
        let host = &exact_cli::schema::input(op)["properties"]["host"];
        assert!(
            help.contains(&format!("optional (with none, {action}).")),
            "{verb}: {help}"
        );
        assert_eq!(
            host["description"],
            format!("When the host is null, the command {action}."),
            "{verb}: {host}"
        );
    }
}

#[cfg(unix)]
#[test]
fn live_ios_open_keeps_input_and_reads_out_of_replay() {
    use exact_session_host::{About, Answer, Answered, Host, Record, Revisions, Through, Verdict};
    use std::sync::Arc;

    struct Device {
        about: About,
        reads: usize,
        live: bool,
    }
    impl Host for Device {
        fn about(&self) -> &About {
            &self.about
        }

        fn send(&mut self, record: Record) -> Answer {
            let result = match record {
                Record::Requests => Answered::Requests(vec![]),
                Record::Cancelled => Answered::Cancelled(vec![]),
                Record::Url => Answered::Url("/".into()),
                Record::OpenLive(url) => {
                    self.live = true;
                    if url == "/bad" {
                        return Answer {
                            at: Revisions::default(),
                            result: Err(Box::new(exact_diag::Diagnostic::new(
                                exact_diag::ids::SESSION_REFUSED,
                                "The first frame failed after clock setup.",
                            ))),
                        };
                    }
                    Answered::Opened(Ok(url))
                }
                Record::Open(url) if !self.live => Answered::Opened(Ok(url)),
                Record::Press(_) if self.live => Answered::Input {
                    verdict: Verdict::Accepted,
                    through: Through::Platform,
                },
                Record::Texts(_) => {
                    self.reads += 1;
                    Answered::Texts(vec![self.reads.to_string()])
                }
                Record::Clock { .. } if !self.live => Answered::Clocked { now_ms: 1. },
                Record::Close => Answered::Closed,
                other => panic!("unexpected {other:?}"),
            };
            Answer {
                at: Revisions::default(),
                result: Ok(result),
            }
        }
    }

    let scratch = tempfile::tempdir().unwrap();
    let app = scratch.path();
    std::fs::write(
        app.join("app.contract"),
        "component App\n  view\n    text \"Ready\"\n",
    )
    .unwrap();
    let dir = exact_session::default_dir(app).unwrap();
    let hosts = exact_session::Hosts::default().carrier(
        "ios",
        Arc::new(|_, _| {
            Ok(Box::new(Device {
                reads: 0,
                live: false,
                about: About {
                    host: "ios".into(),
                    platform: Some("ios".into()),
                    refuses: vec![],
                    design: String::new(),
                },
            }))
        }),
    );
    let engine = exact_session::core_engine_for(app, &dir);
    let server = exact_session::start_with(&dir, engine, hosts).unwrap();
    let run = |line: &str| {
        let args = line
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        exact_cli::run(&args, app)
    };
    assert_ne!(run("open ios /bad --live").exit_code, 0);
    assert_eq!(run("open ios /").exit_code, 0);
    assert_eq!(run("close ios").exit_code, 0);
    let open_handle = |line: &str, before: &str| {
        let start = run(line);
        assert_eq!(start.result["checkpoint"], before, "{start:?}");
        let handle = start.result["handle"]["handle"].as_str().unwrap();
        let done = run(&format!("wait {handle} --within 2000"));
        assert_eq!(done.result["checkpoint"], "live", "{done:?}");
    };
    open_handle("open ios / --live --handle", "");
    let press = run("press ios start");
    assert_eq!(press.result["through"], "platform", "{press:?}");
    assert_eq!(press.result["checkpoint"], "live");
    // Three observations require the wait to notice changes without another input.
    let wait = run("wait ios reading --shows 3 --within 2000");
    assert_eq!(wait.exit_code, 0, "{wait:?}");
    assert_eq!(run("show ios reading").result["texts"][0], "4");
    for line in [
        "clock ios +1",
        "clock ios settle",
        "reopen ios live",
        "set-token ios ink --value red",
        "set-style ios reading --property gap --value 12",
    ] {
        let refused = run(line);
        assert!(
            refused.findings[0].message.contains("close ios"),
            "{refused:?}"
        );
        assert_eq!(refused.result["checkpoint"], "live");
    }
    open_handle("open ios / --live --handle", "live");
    open_handle("open ios / --handle", "live");
    assert_eq!(run("close ios").exit_code, 0);
    let read = run("requests ios");
    assert!(read.result["checkpoint"]
        .as_str()
        .unwrap()
        .starts_with("0."));
    for url in ["/bad", "/"] {
        let refused = run(&format!("open ios {url} --live"));
        assert!(
            refused.findings[0].message.contains("close ios"),
            "{refused:?}"
        );
        assert_eq!(refused.result["checkpoint"], read.result["checkpoint"]);
    }
    let held = run("open ios /");
    assert!(held.result["checkpoint"]
        .as_str()
        .unwrap()
        .starts_with("1."));
    assert_eq!(run("open ios / --live").findings[0].id, "session.refused");
    for line in ["open / --live", "open web / --live"] {
        assert_eq!(run(line).findings[0].id, "session.conflicting-arguments");
    }
    let client = exact_session::client::Client::connect(&dir).unwrap();
    client
        .call(exact_session::api::Op::Host {
            host: "ios#2".into(),
            record: serde_json::json!({"open_live": "/"}),
        })
        .unwrap();
    assert_eq!(client.checkpoint(), "live");
    let held = client.call(exact_session::api::Op::Host {
        host: "ios#2".into(),
        record: serde_json::json!({"clock": {"by_ms": 1.0}}),
    });
    let held = held.unwrap_err().message;
    assert!(held.contains("close ios#2"), "{held}");
    assert_eq!(run("clock ios +1").result["now_ms"], 1.);
    drop(client);
    exact_session::close(&dir).unwrap();
    if let exact_session::Started::New(handle) = server {
        handle.join();
    }
}
