use super::*;

const NO_FAILURES: &str = "expected no failures, but ";

/// The failures each test in `tests` reports against `app`, by name.
pub(super) fn reported(app: &str, tests: &str) -> Vec<(String, Vec<String>)> {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    std::fs::write(dir.0.join("app.test.contract"), tests).unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    let rows = failures(&outcome);
    assert!(!rows.is_empty(), "{:?}", outcome.findings);
    rows
}

/// The one failure `row` reports, which `expect no failures` wrote.
fn one(row: &(String, Vec<String>)) -> &str {
    let [failure] = row.1.as_slice() else {
        panic!("{row:?}");
    };
    failure
        .strip_prefix(NO_FAILURES)
        .unwrap_or_else(|| panic!("{row:?}"))
}

#[test]
fn an_app_with_no_failure_passes() {
    let rows = reported(
        "component Probe:\n  view:\n    text \"Hello\" testId=\"hello\"\n",
        "test \"clean\":\n  expect tree has \"hello\"\n  expect no failures\n",
    );
    assert_eq!(rows, [("clean".to_owned(), vec![])]);
}

#[test]
fn a_resource_fails_the_assertion_unless_the_test_failed_it() {
    let rows = reported(
        APP,
        r#"test "an answered error status":
  answer fetch "https://fixture.example/item" with 503
  expect tree has "failure"
  expect no failures
test "a lost connection":
  fail fetch "https://fixture.example/item"
  expect tree has "failure"
  expect no failures
test "a reply of another shape":
  answer fetch "https://fixture.example/item" with 200 {"title":false}
  expect no failures
  expect no failures
"#,
    );
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows[0].1.is_empty() && rows[1].1.is_empty(), "{rows:?}");
    // The second line reads nothing: the failure stands, and arrived before the first.
    assert!(
        one(&rows[2]).starts_with("resource item failed: "),
        "{rows:?}"
    );
}

#[test]
fn a_send_fails_the_assertion_after_a_later_send_clears_it() {
    let rows = reported(
        CARD,
        r#"answer fetch "https://cards.example/items/a" method GET with 200 {"id":"a","title":"Card"}

test "an answered error status":
  answer fetch "https://cards.example/items/a" method PATCH with 409
  tap "save"
  expect text "save-failed" == "true"
  expect no failures
test "a reply the app cannot read, then one it can":
  answer fetch "https://cards.example/items/a" method PATCH with 200 "unreadable"
  tap "save"
  expect text "save-failed" == "true"
  answer fetch "https://cards.example/items/a" method PATCH with 200 {"id":"a","title":"Renamed"}
  tap "save"
  expect text "save-failed" == "false"
  expect no failures
"#,
    );
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[0].1.is_empty(), "{rows:?}");
    assert!(one(&rows[1]).starts_with("send saved failed: "), "{rows:?}");
}

/// The failures `row` reports, each of which `expect no failures` wrote.
fn each(row: &(String, Vec<String>)) -> Vec<&str> {
    let failures = row.1.iter();
    failures
        .map(|failure| failure.strip_prefix(NO_FAILURES).expect(failure))
        .collect()
}

/// In each test a second reply fails as the first did: the step reads both, and a third
/// line, with no reply before it, reads the failure that stands no further.
#[test]
fn a_reply_that_fails_the_same_way_again_fails_the_assertion_again() {
    let rows = reported(
        CARD,
        r#"test "a refreshed resource":
  answer fetch "https://cards.example/items/a" method GET with 200 "unreadable"
  answer fetch "https://cards.example/items/a" method PATCH with 200 {"id":"a","title":"Renamed"}
  expect no failures
  tap "save"
  expect text "save-failed" == "false"
  expect no failures
  expect no failures
test "a second send":
  answer fetch "https://cards.example/items/a" method GET with 200 {"id":"a","title":"Card"}
  answer fetch "https://cards.example/items/a" method PATCH with 200 "unreadable"
  tap "save"
  expect no failures
  tap "save"
  expect no failures
  expect no failures
"#,
    );
    assert_eq!(rows.len(), 2, "{rows:?}");
    for (row, target) in rows.iter().zip(["resource shown", "send saved"]) {
        let read = each(row);
        assert_eq!(read.len(), 2, "{rows:?}");
        assert!(
            read[0].starts_with(&format!("{target} failed: ")),
            "{rows:?}"
        );
        assert_eq!(read[0], read[1]);
    }
}

#[test]
fn a_call_that_fails_the_same_way_again_fails_the_assertion_again() {
    let dir = Dir::fresh().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.0.join(name), text).unwrap();
    write(
        "app.json",
        r#"{"app":{"id":"dev.exact.items","name":"Items"}}"#,
    );
    write(
        "app.contract",
        r#"type Item = {
  title: string,
}

component App:
  mutation saved as shape Item
  action save:
    send saved = store()
  view:
    column:
      text `${failed(saved)}` testId="save-failed"
      button press=save testId="save":
        text "Save"
"#,
    );
    write("app.ts", "export { store } from './items';");
    write(
        "items.ts",
        r#"export function store() { throw new Error("no hill"); }"#,
    );
    write(
        "app.test.contract",
        r#"test "a second call"
  tap "save"
  expect text "save-failed" == "true"
  expect no failures
  tap "save"
  expect no failures
  expect no failures
"#,
    );
    let outcome = crate::cli::test_with_builder(&request(&dir.0, "app.test.contract"), ITEMS);
    let rows = failures(&outcome);
    assert_eq!(rows.len(), 1, "{:?}", outcome.findings);
    let read = each(&rows[0]);
    assert_eq!(read.len(), 2, "{rows:?}");
    assert!(read[0].starts_with("send saved failed: "), "{rows:?}");
    assert_eq!(read[0], read[1]);
}

/// Builds the app module of a test here from its `items.ts`.
const ITEMS: crate::cli::AppBuilder = crate::cli::AppBuilder {
    typescript: items,
    rust: |_, _| Ok(None),
};

fn items(input: crate::cli::TypeScriptInput) -> Result<Vec<u8>, String> {
    let source =
        std::fs::read_to_string(input.app.join("items.ts")).map_err(|_| "missing items.ts")?;
    Ok(exact_js_ibex_compile::compile_module("items.ts", &source)
        .unwrap()
        .bytes)
}

#[test]
fn an_arranged_failure_cannot_mask_a_decode_error_after_reload() {
    let rows = reported(
        APP,
        r#"test "a different reply after reload":
  fail fetch "https://fixture.example/item" times 1
  expect tree has "failure"
  answer fetch "https://fixture.example/item" with 200 {"title":false}
  reload
  expect tree has "failure"
  expect no failures
"#,
    );
    assert!(
        one(&rows[0]).starts_with("resource item failed: "),
        "{rows:?}"
    );
}

#[test]
fn a_failed_reply_survives_a_success_in_the_same_clock_step() {
    let app = CARD.replace(
        "  action save:",
        r#"  task pulse mount:
    every(50, tick)
  action tick:
    id = id == "a" ? "b" : "c"
  action save:"#,
    );
    let rows = reported(
        &app,
        r#"test "a short-lived decode failure":
  answer fetch "https://cards.example/items/a" with 200 {"id":"a","title":"First"}
  answer fetch "https://cards.example/items/b" with 200 "unreadable"
  answer fetch "https://cards.example/items/c" with 200 {"id":"c","title":"Last"}
  clock +100 real
  expect text "title" == "Last"
  expect no failures
  expect no failures
"#,
    );
    assert!(
        one(&rows[0]).starts_with("resource shown failed: "),
        "{rows:?}"
    );
}

#[test]
fn a_reload_keeps_pending_failures_and_observes_new_turns_from_launch() {
    let rows = reported(
        include_str!("../../tests/refused-reply.contract"),
        r#"test "a refusal on each launch":
  fail fetch "https://fixture.example/" as decode times 2
  expect tree has "status"
  reload
  expect tree has "status"
  expect no failures
  expect no failures
"#,
    );
    let refusals = each(&rows[0]);
    assert_eq!(refusals.len(), 2, "{rows:?}");
    assert!(refusals.iter().all(|why| why.contains("NonFiniteValue")));
}

#[test]
fn a_refused_turn_fails_the_assertion() {
    let rows = reported(
        include_str!("../../tests/refused-reply.contract"),
        r#"test "a reply the app refuses":
  fail fetch "https://fixture.example/" as decode times 1
  expect tree has "status"
  expect no failures
"#,
    );
    let refused = one(&rows[0]);
    assert!(
        refused.starts_with("turn ") && refused.contains("NonFiniteValue"),
        "{rows:?}"
    );
}

#[test]
fn a_call_fails_the_assertion_unless_the_test_failed_it() {
    let dir = Dir::fresh().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.0.join(name), text).unwrap();
    write(
        "app.json",
        r#"{"app":{"id":"dev.exact.items","name":"Items"}}"#,
    );
    write(
        "app.contract",
        r#"type Item = {
  title: string,
}

component App:
  resource item = load() as shape Item else empty(title="Loading")
  view:
    column:
      text item.title testId="status"
      text `${failed(item)}` testId="failed"
"#,
    );
    write("app.ts", "export { load } from './items';");
    write(
        "items.ts",
        r#"export function load() { throw new Error("no hill"); }"#,
    );
    write(
        "app.test.contract",
        r#"test "the test's own failure"
  fail call "load" as unavailable times 1
  clock settle
  expect text "failed" == "true"
  expect no failures
test "the module's failure"
  clock settle
  expect text "failed" == "true"
  expect no failures
"#,
    );
    let outcome = crate::cli::test_with_builder(&request(&dir.0, "app.test.contract"), ITEMS);
    let rows = failures(&outcome);
    assert_eq!(rows.len(), 2, "{:?}", outcome.findings);
    assert!(rows[0].1.is_empty(), "{rows:?}");
    assert!(
        one(&rows[1]).starts_with("resource item failed: "),
        "{rows:?}"
    );
}

#[test]
fn a_named_refusal_requires_a_new_failed_send() {
    let rows = reported(
        CARD,
        r#"answer fetch "https://cards.example/items/a" method GET with 200 {"id":"a","title":"Card"}

test "retry succeeds before the failure is read":
  answer fetch "https://cards.example/items/a" method PATCH with 409
  tap "save"
  answer fetch "https://cards.example/items/a" method PATCH with 200 {"id":"a","title":"Renamed"}
  tap "save"
  expect text "save-failed" == "false"
  expect refusal "saved"
  expect no failures
test "a previous assertion spent the failure":
  answer fetch "https://cards.example/items/a" method PATCH with 409
  tap "save"
  expect refusal "saved"
  expect refusal "saved"
  tap "save"
  expect refusal "saved"
test "a failed resource is not a refused send":
  answer fetch "https://cards.example/items/a" method GET with 503
  expect text "load-failed" == "true"
  expect refusal "shown"
test "a wrong target leaves the real refusal available":
  answer fetch "https://cards.example/items/a" method PATCH with 409
  tap "save"
  expect refusal "other"
  expect refusal "saved"
test "checking a failure does not mask an unexpected decode error":
  answer fetch "https://cards.example/items/a" method PATCH with 200 "unreadable"
  tap "save"
  expect refusal "saved"
  expect no failures
"#,
    );
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert!(one(&rows[4]).starts_with("send saved failed: "), "{rows:?}");
    assert!(rows[0].1.is_empty(), "{rows:?}");
    for (row, name) in rows[1..4].iter().zip(["saved", "shown", "other"]) {
        assert_eq!(row.1, [format!("expected a new refused send for {name:?}")]);
    }
}

#[test]
fn authored_answers_reach_local_modules_and_named_sources_without_a_device() {
    let dir = Dir::fresh().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.0.join(name), text).unwrap();
    std::fs::create_dir_all(dir.0.join("modules/item-code")).unwrap();
    write(
        "modules/item-code/module.contract",
        "module:\n  async normalize(value: string) -> string\n",
    );
    write(
        "app.json",
        r#"{"app":{"id":"dev.exact.read","name":"Read"},"packages":["local/item-code"]}"#,
    );
    write(
        "app.contract",
        r#"use normalize as convert from "local/item-code"
component App:
  resource label = load() as shape string else empty()
  mutation itemCode as shape string then display
  state result = "none"
  action run:
    send itemCode = convert(value="bar")
  action display:
    match itemCode:
      some(code):
        result = code
      none:
        result = "absent"
  view:
    column:
      button "Run" press=run testId="run"
      text label testId="label"
      text result testId="result"
"#,
    );
    let steps = r#"test "read":
  answer source "load" with "Ready"
  answer call "normalize" with "BAR"
  expect text "label" == "Ready"
  tap "run"
  expect text "result" == "BAR"
  answer call "normalize" with "BAZ"
  tap "run"
  expect text "result" == "BAZ"
  expect no failures
"#;
    write("app.test.contract", steps);
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(
        failures(&outcome),
        [("read".into(), vec![])],
        "{:?}",
        outcome.findings
    );
    write("app.test.contract", &steps.replacen("\"BAR\"", "123", 1));
    assert!(exact_test(&dir.0, "app.test.contract")
        .findings
        .iter()
        .any(|d| d.message.contains("answer call")));
    write("app.test.contract", &steps.replace("normalize", "unknown"));
    assert!(exact_test(&dir.0, "app.test.contract")
        .findings
        .iter()
        .any(|d| d.message.contains("unknown")));
}

#[test]
fn account_collection_tests_answer_the_account_in_an_isolated_partition() {
    let dir = Dir::fresh().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/release");
    for name in ["app.contract", "app.json"] {
        std::fs::copy(fixture.join(name), dir.0.join(name)).unwrap();
    }
    let test = r#"test "account":
  at "/"
  answer call "exactAccount" with { "state": "signed-in", "subject": "fixture", "error": "" }
  expect tree has "sign-out"
  expect tree missing "sign-in"
"#;
    for (source, pass) in [
        (test.to_string(), true),
        (test.replace("signed-in", "signed-out"), false),
    ] {
        std::fs::write(dir.0.join("app.test.contract"), source).unwrap();
        let result = exact_test(&dir.0, "app.test.contract");
        let rows = failures(&result);
        assert_eq!(rows.len(), 1, "{:?}", result.findings);
        assert_eq!(rows[0].1.is_empty(), pass, "{rows:?}");
        assert!(!dir.0.join(".exact/data").exists());
    }
}

#[test]
fn seeded_committed_browser_dismissal_spends_one_live_call() {
    let dir = Dir::fresh().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.0.join(name), text).unwrap();
    write(
        "app.json",
        r#"{"app":{"id":"dev.exact.browser","name":"Browser"}}"#,
    );
    write("app.ts", "export { openBrowser } from './items';");
    write(
        "items.ts",
        r#"export function openBrowser(url: string) { return {action:"opened"} }"#,
    );
    write(
        "app.contract",
        r#"type BrowserResult = { action: string }
component App:
  mutation browser as shape BrowserResult
  mutation other as shape BrowserResult
  action second:
    send other = openBrowser("https://example.org/other")
  action launch:
    send browser = openBrowser("https://example.org")
  view:
    column:
      button "Open" press=launch testId="open"
      button "Second" press=second testId="second"
"#,
    );
    write(
        "app.test.contract",
        r#"test "dismiss":
  tap "open"
  expect sent openBrowser.0 == "https://example.org"
  clock data
  expect state browser == none
  tap "@browser" dismissed
  expect state browser.action == "dismissed"
  tap "@browser" dismissed
test "ordinary":
  tap "open"
  expect state browser.action == "opened"
test "closed":
  tap "@browser" dismissed
test "two pending":
  tap "open"
  tap "second"
  tap "@browser" dismissed
  expect state browser == none
  expect state other == none
test "answer wins":
  answer call "openBrowser" with {"action":"arranged"}
  tap "open"
  expect state browser.action == "arranged"
  tap "@browser" dismissed
"#,
    );
    let out = crate::cli::test_with_builder(&request(&dir.0, "app.test.contract"), ITEMS);
    let rows = failures(&out);
    assert_eq!(rows.len(), 5, "{:?}", out.findings);
    assert_eq!(rows[0].1, ["no open browser to dismiss"]);
    assert!(rows[1].1.is_empty(), "{rows:?}");
    assert_eq!(rows[2].1, rows[0].1);
    assert_eq!(rows[3].1, ["dismissal needs exactly one open browser"]);
    assert_eq!(rows[4].1, rows[0].1);

    let app = std::fs::read_to_string(dir.0.join("app.contract")).unwrap();
    write("app.contract", &app.replace("BrowserResult", "OtherResult"));
    write(
        "app.test.contract",
        r#"test "same name":
  tap "open"
  expect state browser.action == "opened"
  tap "@browser" dismissed
"#,
    );
    let out = crate::cli::test_with_builder(&request(&dir.0, "app.test.contract"), ITEMS);
    assert_eq!(failures(&out)[0].1, rows[0].1);
}
