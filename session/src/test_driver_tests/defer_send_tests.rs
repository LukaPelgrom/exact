use super::*;

#[test]
fn seeded_defer_send_keeps_the_real_reply_and_blocks_a_second_press() {
    let dir = Dir::fresh().unwrap();
    let write = |name, text| std::fs::write(dir.0.join(name), text).unwrap();
    write(
        "app.contract",
        r#"component App:
  state replies = ""
  mutation saved as shape string then finish
  mutation other as shape string
  action save:
    send saved = writeItem("a")
  action second:
    send other = writeItem("b")
  action finish:
    match saved:
      some(value):
        replies = replies + value
      none:
        replies = "missing"
  view:
    column:
      button("Save", testId="save", press=save, disabled=pending(saved))
      button("Other", testId="other", press=second, disabled=pending(other))
"#,
    );
    write(
        "app.ts",
        "export function writeItem(value: string): string { return value.toUpperCase() }",
    );
    write(
        "app.test.contract",
        r#"test "second press":
  defer send saved
  tap "save"
  clock settle
  expect disabled "save"
  tap "save" expect refusal
  expect sent writeItem times == 1
  expect state replies == ""
  release send saved
  expect enabled "save"
  expect state replies == "A"
  expect no failures
test "same source, different slot":
  defer send saved
  tap "save"
  tap "other"
  clock data
  expect enabled "other"
  expect state other == "B"
  expect disabled "save"
  release send saved
  tap "save"
  expect state replies == "AA"
test "arranged failure":
  fail call "writeItem" as unavailable times 1
  defer send saved
  tap "save"
  expect disabled "save"
  expect no failures
  release send saved
  expect refusal "saved"
  expect enabled "save"
  expect state replies == ""
  expect no failures
test "reload drops the old ticket":
  defer send saved
  tap "save"
  reload
  tap "save"
  expect enabled "save"
  expect state replies == "A"
"#,
    );
    let out = exact_test(&dir.0, "app.test.contract");
    assert_eq!(out.text, "4 tests, 0 failed", "{:?}", out.findings);
    let first = &out.result["tests"][0];
    assert_eq!(first["carrier_asks"], 1);
    assert_eq!(first["held_sends"], serde_json::json!({"4":{"saved":1}}));
}

#[test]
fn seeded_release_preserves_send_order_and_cancellation() {
    let dir = Dir::fresh().unwrap();
    let source = r#"component App:
  mutation result as shape string parallel
  action sendItem:
    send result = store()
  view:
    button("Send", press=sendItem, testId="send")
"#;
    let test = r#"test "ordered":
  answer call "store" with "A"
  defer send result
  tap "send"
  answer call "store" with "B"
  tap "send"
  clock settle
  expect state result == none
  answer call "store" with "C"
  release send result
  expect no failures
"#;
    // Only a queued second send starts after the last fixture change.
    for (mode, held, last) in [("parallel", 2, "B"), ("queue", 1, "C"), ("", 1, "B")] {
        std::fs::write(dir.0.join("app.contract"), source.replace("parallel", mode)).unwrap();
        let steps = format!("{test}  expect state result == \"{last}\"\n");
        std::fs::write(dir.0.join("app.test.contract"), steps).unwrap();
        let out = exact_test(&dir.0, "app.test.contract");
        assert_eq!(out.text, "1 tests, 0 failed", "{mode}: {:?}", out.findings);
        let row = &out.result["tests"][0];
        assert_eq!(row["held_sends"]["7"]["result"], held);
        let inputs = row["inputs"].as_array().unwrap();
        let delivered = if mode.is_empty() {
            vec!["deliver 2 called"]
        } else {
            vec!["deliver 1 called", "deliver 2 called"]
        };
        assert_eq!(&inputs[3..], delivered);
    }
}

#[test]
fn seeded_send_controls_require_a_mutation_and_a_matching_deferral() {
    let rows = expect_no_failures_tests::reported(
        CARD,
        r#"test "resource":
  defer send shown
test "no deferral":
  release send saved
test "duplicate":
  defer send saved
  defer send saved
test "the selected failure survives a change of fixture":
  answer fetch "https://cards.example/" method GET with 200 {"id":"a","title":"Card"}
  answer fetch "https://cards.example/" method PATCH with 409
  defer send saved
  tap "save"
  expect text "save-failed" == "false"
  answer fetch "https://cards.example/" method PATCH with 200 {"id":"a","title":"New"}
  release send saved
  expect text "save-failed" == "true"
  expect refusal "saved"
  expect no failures
"#,
    );
    assert_eq!(rows.len(), 4);
    for (row, why) in
        rows.iter()
            .zip(["mutation `shown`", "defer send saved", "release send saved"])
    {
        assert_eq!(row.1.len(), 1, "{row:?}");
        assert!(row.1[0].contains(why), "{row:?}");
    }
    assert!(rows[3].1.is_empty(), "{rows:?}");
}
