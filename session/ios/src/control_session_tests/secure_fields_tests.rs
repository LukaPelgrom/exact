use super::{fs, json, launch_isolated, root, Value};
use crate::Ios;
use exact_session_host::{Answered, Host, JournalDisposition, Record, Verdict};
use std::path::{Path, PathBuf};

fn write_app(out: &Path, source: &str) -> PathBuf {
    let app = out.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::copy(root().join("apps/hello/app.json"), app.join("app.json")).unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    app
}

fn open(host: &mut Ios) {
    let opened = host.send(Record::Open("/".into())).result.unwrap();
    assert!(matches!(opened, Answered::Opened(Ok(_))));
}

fn type_text(host: &mut Ios, id: &str, text: &str) -> JournalDisposition {
    let receipt = host.send_journaled(Record::Type {
        test_id: id.into(),
        text: text.into(),
    });
    let Ok(Answered::Input { verdict, .. }) = receipt.answer.result else {
        panic!("UIKit did not answer the edit for {id}");
    };
    assert_eq!(verdict, Verdict::Accepted);
    receipt.disposition
}

fn read(host: &mut Ios, id: &str) -> Vec<String> {
    let Answered::Texts(texts) = host.send(Record::Texts(id.into())).result.unwrap() else {
        panic!("the listener did not read {id}");
    };
    texts
}

#[test]
#[ignore = "keeps UIKit marked text private through Reveal on an owned simulator"]
fn secure_marked_draft_settles_through_the_listener() {
    for reader in ["change", "input"] {
        marked_draft_through_listener(reader);
    }
}

fn marked_draft_through_listener(reader: &str) {
    const SAMPLE: &str = "Marked-7c9f";
    const FINAL: &str = "Committed-Marked-7c9f";
    let out = root().join(format!(
        "target/resident-marked-{reader}-{}",
        std::process::id()
    ));
    let app = secure_editor_fixture(&out, reader);
    let name = format!("marked-draft-{reader}-{}", std::process::id());
    let mut host = launch_isolated(&name, &app, &out).unwrap();
    host.seed = "field-holds-composition".into();
    host.send(Record::Relaunch).result.unwrap();
    open(&mut host);
    // Mount the keyboard before starting a marked draft in the secure field.
    type_text(&mut host, "other", "Marked-setup");
    assert_eq!(read(&mut host, "model"), [":0"]);
    type_text(&mut host, "editor", SAMPLE);
    let pending = if reader == "input" {
        format!("{SAMPLE}:1")
    } else {
        ":0".into()
    };
    assert_eq!(read(&mut host, "model"), [pending.clone()]);
    host.send(Record::Press("reveal".into())).result.unwrap();
    assert_eq!(read(&mut host, "mode"), ["Revealed"]);
    assert_eq!(read(&mut host, "model"), [pending]);
    let expected_turns = if reader == "input" {
        type_text(&mut host, "editor", FINAL);
        assert_eq!(read(&mut host, "model"), [format!("{FINAL}:2")]);
        2
    } else {
        type_text(&mut host, "other", "Marked-blur");
        assert_eq!(read(&mut host, "model"), [format!("{SAMPLE}:1")]);
        1
    };

    let line = crate::exchange_line(&mut host.stream, &json!({"texts": "model"})).unwrap();
    let reply: Value = serde_json::from_slice(&line).unwrap();
    let turns = reply["captureTurns"]
        .as_array()
        .unwrap_or_else(|| panic!("the listener needs a turn record: {}", reply["error"]));
    let bytes = json!(SAMPLE.as_bytes()).to_string();
    let mut count = 0;
    for turn in turns {
        let event = &turn["cause"]["Event"];
        if let Some(edit) = event
            .get("Text")
            .or_else(|| event["Shown"]["input"].get("Text"))
        {
            count += 1;
            assert_eq!(turn["verdict"], "Accepted");
            assert!(edit["text"] == "", "the {reader} edit retained text");
        }
        for part in ["cause", "writes"] {
            let value = turn[part].to_string();
            assert!(
                !value.contains(SAMPLE) && !value.contains(bytes.trim_matches(['[', ']'])),
                "the {reader} marked draft leaked into {part}",
            );
        }
    }
    assert_eq!(count, expected_turns, "{reader} text turns");
    eprintln!("resident {reader}: {expected_turns} accepted private text turns");
    host.send(Record::Close).result.unwrap();
}

fn secure_editor_fixture(out: &Path, reader: &str) -> PathBuf {
    let source = r#"component App
  state saved = ""
  state changes = 0
  state revealed = false
  action store(value: string)
    saved = value
    changes = changes + 1
  action reveal
    revealed = true
  view
    column
      input type=(revealed ? "text" : "password") value=saved READER=store testId="editor" aria-label="Editor"
      button "Reveal" press=reveal testId="reveal"
      input readonly=false testId="other" aria-label="Other"
      text `${saved}:${changes}` testId="model"
      text (revealed ? "Revealed" : "Secure") testId="mode"
"#;
    assert_eq!(source.matches("READER").count(), 1);
    write_app(out, &source.replacen("READER", reader, 1))
}

#[test]
#[ignore = "awaited privacy check for a held draft and a live composition after Reveal"]
fn revealed_held_capture_masks_listener_replies() {
    let mut findings = Vec::new();
    for (reader, sample) in [
        ("change", "Held-reply-431f"),
        ("input", "Marked-reply-431f"),
    ] {
        let name = format!("held-reply-{reader}-{}", std::process::id());
        let out = root().join("target").join(&name);
        let app = secure_editor_fixture(&out, reader);
        let mut host = launch_isolated(&name, &app, &out).unwrap();
        if reader == "input" {
            host.seed = "field-holds-composition".into();
            host.send(Record::Relaunch).result.unwrap();
        }
        open(&mut host);
        type_text(&mut host, "editor", sample);
        host.send(Record::Press("reveal".into())).result.unwrap();
        assert_eq!(read(&mut host, "mode"), ["Revealed"]);
        let start = host.journal.len();
        let disposition = type_text(&mut host, "editor", &format!("{sample}x"));
        if disposition != JournalDisposition::SecureType
            || !matches!(&host.journal[start..], [crate::replay::Entry::SecureType])
        {
            findings.push(format!(
                "{reader}: the edit after Reveal needs a secure marker"
            ));
        }
        let texts = read(&mut host, "editor");
        if texts != ["•••"] {
            findings.push(format!("{reader}: Texts must mask the held editor"));
        }
        let Answered::ReplayDrafts(drafts) = host.exchange(&Record::ReplayDrafts).unwrap() else {
            panic!("the listener needs a ReplayDrafts reply");
        };
        if drafts
            .fields
            .values()
            .filter(|value| value.starts_with('\0'))
            .count()
            != 1
            || drafts.fields.values().any(|value| value.contains(sample))
        {
            findings.push(format!(
                "{reader}: ReplayDrafts must return an opaque witness"
            ));
        }
        host.send(Record::Close).result.unwrap();
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[test]
#[ignore = "reads secure field replies through an owned UIKit simulator"]
fn secure_platform_reply_cells() {
    fn field_reply(answer: &Answered) -> Option<String> {
        match answer {
            Answered::Texts(_) | Answered::ReplayDrafts(_) => {
                Some(serde_json::to_string(answer).unwrap())
            }
            Answered::State(_)
            | Answered::Build(_)
            | Answered::StyleTrace(_)
            | Answered::Opened(_)
            | Answered::Input { .. }
            | Answered::Scrolled { .. }
            | Answered::Clocked { .. }
            | Answered::Screenshot(_)
            | Answered::Has(_)
            | Answered::Url(_)
            | Answered::Requests(_)
            | Answered::Cancelled(_)
            | Answered::Replied(_)
            | Answered::ReplyCommitRefused { .. }
            | Answered::ReplyRefused { .. }
            | Answered::Inspected { .. }
            | Answered::PublishedSite { .. }
            | Answered::SelectionRead(_)
            | Answered::SelectionStale(_)
            | Answered::Mounted(_)
            | Answered::Located(_)
            | Answered::TokenSet(_)
            | Answered::StyleSet(_)
            | Answered::Style(_)
            | Answered::Revisions
            | Answered::Relaunched
            | Answered::Closed => None,
        }
    }

    const SECRET: &str = "sample-private-value";
    let out = root().join(format!("target/resident-privacy-{}", std::process::id()));
    let app = write_app(
        &out,
        r#"component App
  state saved = ""
  state revealed = false
  action store(value: string)
    saved = value
  action reveal
    revealed = true
  view
    column
      input type=(revealed ? "text" : "password") value=saved input=store testId="editor" aria-label="Editor"
      button "Reveal" press=reveal testId="reveal"
      text (revealed ? "Revealed" : "Secure") testId="mode"
      textarea value=(revealed ? "C🌊b" : "B🌊c") testId="note" aria-label="Note"
"#,
    );
    let mut host = launch_isolated("secure-platform-replies", &app, &out).unwrap();
    let mut checked = 0;
    for seed in ["", "queues-reveal-before-capture", "unmasks-captured-field"] {
        let queued = seed == "queues-reveal-before-capture";
        let exposes = seed == "unmasks-captured-field";
        if !seed.is_empty() {
            host.seed = seed.into();
            host.send(Record::Relaunch).result.unwrap();
        }
        open(&mut host);
        let check = |host: &mut Ios, secret| {
            let (mode, note) = if secret {
                ("Secure", "B🌊c")
            } else {
                ("Revealed", "C🌊b")
            };
            assert_eq!(read(host, "mode"), [mode]);
            assert_eq!(read(host, "note"), [note]);
            assert_eq!(read(host, "").iter().filter(|v| *v == note).count(), 1);
            note
        };
        check(&mut host, true);
        let journal_start = host.journal.len();
        type_text(&mut host, "editor", SECRET);
        assert!(matches!(
            &host.journal[journal_start..],
            [crate::replay::Entry::SecureType]
        ));
        assert!(!format!("{:?}", host.journal).contains(SECRET));

        let mut leaks = Vec::new();
        let mut cells = Vec::new();
        let mut secure_witness = None;
        let stages: &[_] = if queued {
            &["queued Reveal"]
        } else {
            &["secure", "revealed"]
        };
        for &stage in stages {
            if stage == "revealed" {
                host.send(Record::Press("reveal".into())).result.unwrap();
            }
            let note = check(&mut host, stage == "secure");
            let mut record = |name, value: String| {
                let cell = format!("{stage}/{name}");
                let leaked = value.contains(SECRET);
                println!("{cell} {}", if leaked { "LEAK" } else { "clear" });
                if leaked {
                    leaks.push(cell.clone());
                }
                cells.push(cell);
            };
            for (surface, id) in [("texts", "editor"), ("screen", "")] {
                let reply = host.send(Record::Texts(id.into())).result.unwrap();
                record(surface, field_reply(&reply).expect("a field text reply"));
            }
            host.send(Record::Revisions).result.unwrap();
            assert!(
                host.presentation.is_array(),
                "the ordinary reply omitted its platform nodes"
            );
            record("platformNodes", host.presentation.to_string());
            let drafts = host.exchange(&Record::ReplayDrafts).unwrap();
            record(
                "replayDrafts",
                field_reply(&drafts).expect("a draft witness reply"),
            );
            let Answered::ReplayDrafts(drafts) = drafts else {
                panic!("no drafts reply")
            };
            assert_eq!(drafts.fields.len(), 2);
            assert_eq!(drafts.fields.values().filter(|v| *v == note).count(), 1);
            let witness = drafts.fields.into_values().find(|v| v != note).unwrap();
            if !exposes {
                assert!(witness.starts_with('\0'));
            }
            if let Some(earlier) = secure_witness.replace(witness.clone()) {
                assert_eq!(earlier, witness, "Reveal must preserve draft equality");
            }
        }
        if exposes {
            assert_eq!(leaks, cells, "the seed must expose every captured reply");
        } else {
            assert!(
                leaks.is_empty(),
                "{}/{} cells leak: {leaks:?}",
                leaks.len(),
                cells.len()
            );
            checked += cells.len();
        }
        if seed.is_empty() {
            let at = host.at;
            let journal = host.journal.clone();
            let product = host
                .replacement(&host.private_source(), None, None, None)
                .unwrap();
            let refusal = host
                .with_candidate(product, |candidate, _| {
                    candidate.play(&journal, |_, _, _| Ok(()))
                })
                .unwrap_err();
            assert!(refusal
                .message
                .contains("secure field input and cannot be replayed"));
            assert_eq!(host.journal, journal);
            assert_eq!(host.at, at);
        }
    }
    println!("0/{checked} UIKit capture cells leak");
}

#[test]
#[ignore = "checks router and frame refusals on an owned UIKit simulator"]
fn refused_open_after_secure_typing_respects_the_checkpoint() {
    use exact_session_host::{HostedCalls, ReplayCheck};

    let out = root().join(format!(
        "target/resident-secure-open-{}",
        std::process::id()
    ));
    let app = write_app(
        &out,
        r#"routes nav
  home "/"
  invalid "/invalid"
component App
  state saved = ""
  state returns = 0
  action store(value: string)
    saved = value
  action navigate(url: string)
    returns = url == "/" && saved != "" ? returns + 1 : returns
    saved = url == "/" && saved == "erase-on-return" ? "" : saved
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=navigate navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationScroll="content" navigationBar="none" width="100%" height="100%"
          if e.name == "home"
            scroll id="content" flex=1
              input type="password" width="100%" value=saved input=store testId="editor" aria-label="Editor"
              text saved == "" ? "Empty" : "Saved" testId="status"
              text `Returns ${returns}` testId="returns"
          else
            scroll id="content" height=100
            scroll id="content" height=100
"#,
    );
    let mut host = Ios::launch("secure-open", &app, &out).unwrap();
    open(&mut host);
    let home = host.replay_point();
    for sample in ["keep-on-return", "erase-on-return"] {
        type_text(&mut host, "editor", sample);
        assert_eq!(host.journal.last(), Some(&crate::replay::Entry::SecureType));
        let before = (host.pid, host.replay_point(), host.at);

        // A router refusal hasn't run the handler. The accepted draft is still live.
        let malformed = host.send(Record::Open("/%zz".into()));
        assert!(matches!(malformed.result, Ok(Answered::Opened(Err(_)))));
        assert!(matches!(host.send(Record::Url).result, Ok(Answered::Url(url)) if url == "/"));
        assert_eq!(read(&mut host, "status"), ["Saved"]);
        assert_eq!(read(&mut host, "returns"), ["Returns 0"]);
        assert_eq!(before, (host.pid, host.replay_point(), host.at));

        // A frame refusal follows the handler. Even a handler that keeps the field
        // can change other state on return to the accepted URL.
        let receipt = host.send_journaled(Record::Open("/invalid".into()));
        assert_eq!(receipt.disposition, JournalDisposition::Omit);
        let error = receipt.answer.result.unwrap_err();
        assert_eq!(error.id, "session.refused");
        assert!(!error.message.contains(sample));
        assert!(error
            .message
            .contains("navigationScroll `content` names multiple nodes in its route"));
        assert!(error
            .message
            .contains("reopen a checkpoint before the first secure edit"));
        assert_eq!(before, (host.pid, host.replay_point(), host.at));
        assert!(host.stream.is_none());

        let restored = host
            .reopen(
                home,
                ReplayCheck {
                    reached: &|_, _| Ok(()),
                    texts: &[],
                },
            )
            .unwrap();
        assert_eq!(restored.url, "/");
        assert_eq!(read(&mut host, "status"), ["Empty"]);
        assert_eq!(host.replay_point(), home);
    }
}
