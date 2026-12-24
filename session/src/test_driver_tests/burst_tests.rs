use super::*;

const APP: &str = include_str!("../../tests/fixtures/burst/app.contract");

const KEYS: &str = r#"answer call "leave" with true
test "settled"
  type "search" "abc"
  type "search" key "Escape"
  type "list" key "j"
  expect state selected == 1
test "back to back"
  type "search" "abc"
  burst
    type "search" key "Escape"
    type "list" key "j"
  expect state selected == 1
  expect state copied == true
  expect focused "list"
test "wrong focus"
  burst
    type "list" key "j"
    type "search" key "Escape"
"#;

#[test]
fn seeded_burst_exposes_a_stale_focus_copy_and_replays_both_keys_before_the_reply() {
    let dir = Dir::fresh().unwrap();
    let mode = CompileMode::Authored;
    let tests = contract::tests(KEYS).unwrap();
    for stale in [false, true] {
        let source = if stale {
            APP.replace("&& current", "&& copied")
        } else {
            APP.to_owned()
        };
        std::fs::write(dir.0.join("app.contract"), source).unwrap();
        for (index, test) in tests.iter().enumerate() {
            run(
                &dir.0,
                crate::built_carrier(),
                test,
                mode,
                |client, result| {
                    assert!(result.unknown.is_none(), "{result:?}");
                    if index == 2 {
                        assert_eq!(result.failures.len(), 1, "{result:?}");
                        assert_eq!(result.failures[0].0.line, 17);
                        assert!(result.failures[0].1.contains("focused"), "{result:?}");
                        return Ok(());
                    }
                    assert!(result.failures.is_empty(), "{result:?}");
                    assert_eq!(
                        result.assertions.len(),
                        usize::from(stale && index == 1),
                        "{result:?}"
                    );
                    if let Some((span, _)) = result.assertions.first() {
                        assert_eq!(span.line, 12);
                    }
                    let turns = recorded(client, Range::Since(None))?;
                    let inputs: Vec<_> = turns.iter().map(|t| t.input.to_string()).collect();
                    assert_eq!(inputs.len(), 5, "{inputs:?}");
                    assert_eq!(inputs[2], r#"key search "Escape""#);
                    assert_eq!(inputs[if index == 1 { 3 } else { 4 }], r#"key list "j""#);
                    assert!(inputs[if index == 1 { 4 } else { 3 }].starts_with("deliver "));
                    let after = client.checkpoint();
                    assert!(matches!(
                        call(client, Op::Reopen(after.clone()))?,
                        Answer::Url(_)
                    ));
                    assert_eq!(client.checkpoint(), after);
                    Ok(())
                },
            )
            .unwrap();
        }
    }
}

#[test]
fn burst_accepts_only_indented_inputs_and_keeps_each_line() {
    let tests =
        contract::tests("test \"edit\"\n  burst\n    tap \"draft\"\n    type \"draft\" \"a\"\n")
            .unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    let block = &json[0]["steps"][0];
    assert_eq!(block["op"], "burst");
    assert_eq!(block["line"], 2);
    assert_eq!(block["steps"][0]["line"], 3);
    assert_eq!(block["steps"][1]["line"], 4);
    for input in [
        "",
        "burst\n      tap \"a\"",
        "clock data",
        "expect focused \"a\"",
        "tap \"a\" hover",
        "type \"a\" key \"j\" down",
    ] {
        let text = format!("test \"bad\"\n  burst\n    {input}\n");
        let err = contract::tests(&text).unwrap_err();
        assert_eq!(err.span.line, if input.is_empty() { 2 } else { 3 });
        assert!(err.message.contains("burst"), "{err}");
    }
}

#[test]
fn burst_keeps_startup_replies_and_counts_a_request_from_the_first_input() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Item = { id: number }
source read() -> Item:
  url "https://fixture.example/load"
source save() -> Item:
  url "https://fixture.example/save"
  method "POST"
component App:
  resource item = read() as shape Item else empty()
  mutation saved as shape Item then finish
  state done = false
  state log = ""
  action start:
    send saved = save()
  action finish:
    done = true
  action edit(text: string):
    log = `${text}/${item.id}/${done}/${failed(saved)}`
  view:
    column:
      button "Save" press=start testId="save"
      input aria-label="Status" input=edit testId="log"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"answer fetch "https://fixture.example/" with 200 {"id":7}
test "two replies"
  before data
  burst
    tap "save"
    type "log" "first"
  expect request POST "https://fixture.example/save"
  expect state log == "first/0/false/false"
  expect state done == true
  type "log" "next"
  expect state log == "next/7/true/false"
test "a fault"
  fail fetch "https://fixture.example/save" times 1
  burst
    tap "save"
    type "log" "first"
  expect state log == "first/7/false/false"
  expect refusal "saved"
  expect no failures
test "a repeated save cancels the first answer"
  fail fetch "https://fixture.example/save" times 1
  burst
    tap "save"
    tap "save"
    type "log" "first"
  expect fetch "https://fixture.example/save" method POST times == 2
  expect state log == "first/7/false/false"
  expect state done == true
  expect no failures
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    assert_eq!(out.text, "3 tests, 0 failed", "{:?}", out.findings);
}

#[test]
fn password_keys_do_not_leave_an_unreplayable_turn() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state escaped = false
  action checkKey(key: string):
    escaped = key == "Escape"
  view:
    input aria-label="Secret" type="password" testId="pwd" autofocus=true keydown=checkKey
"#,
    )
    .unwrap();
    let tests = contract::tests("test \"key\"\n  type \"pwd\" key \"Escape\"\n").unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        CompileMode::Authored,
        |client, result| {
            let turns = recorded(client, Range::Since(None))?;
            let checkpoint = client.checkpoint();
            let reopened = call(client, Op::Reopen(checkpoint.clone()));
            assert!(matches!(reopened, Ok(Answer::Url(_))), "{reopened:?}");
            assert_eq!(client.checkpoint(), checkpoint);
            assert_eq!(result.failures.len(), 1);
            assert!(result.failures[0].1.contains("password"), "{result:?}");
            assert_eq!(turns.len(), 1);
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn burst_stops_at_a_presenter_command_even_on_the_last_input() {
    let dir = Dir::fresh().unwrap();
    let source = APP
        .replace("selected = selected + 1", "selectText(\"draft\")")
        .replace("type=\"search\"", "type=\"search\" id=\"draft\"");
    std::fs::write(dir.0.join("app.contract"), source).unwrap();
    let tests = contract::tests(
        r#"answer call "leave" with true
test "last"
  burst
    type "search" key "Escape"
    type "list" key "j"
test "middle"
  burst
    type "search" key "Escape"
    type "list" key "j"
    type "search" "later"
"#,
    )
    .unwrap();
    let carrier = crate::built_carrier();
    let app = TestApp::new(&dir.0, &carrier);
    for (test, line) in tests.iter().zip([5, 9]) {
        let (result, _) = app.authored(test).unwrap();
        let (span, reason) = result.unknown.as_ref().unwrap();
        assert_eq!(span.line, line);
        assert!(reason.contains("selectText"), "{result:?}");
        assert_eq!(result.turns.len(), 3, "{result:?}");
        assert!(result.hits.is_empty());
    }
}

#[test]
fn authored_keys_require_a_bounded_nonempty_value() {
    use exact_engine_api::{Engine, MAX_NATIVE_KEY_BYTES};
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), APP).unwrap();
    let mut engine = CompileMode::Authored.engine(&dir.0).unwrap();
    engine.open("/").unwrap();
    let node = engine.authored_focus().unwrap();
    let full = "é".repeat(MAX_NATIVE_KEY_BYTES / 2);
    for (key, expected) in [
        (String::new(), Verdict::AppRefused),
        (format!("{full}x"), Verdict::AppRefused),
        (full, Verdict::Accepted),
    ] {
        assert_eq!(engine.post(Event::Key { node, key }), Verdict::Queued);
        assert_eq!(engine.run(), expected);
    }
}
