use super::*;

#[test]
fn state_literals_check_list_order_and_explicit_options() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state items = ["bar", "baz"]
  state x: number? = some(5)
  state plain = 5
  state empty: number? = none
  state scores = [some(-2), some(3)]
  view:
    text "Test"
"#,
    )
    .unwrap();
    let file = "app.test.contract";
    let script = r#"test "literals":
  expect state items == ["bar", "baz"]
  expect state x == some(5)
  expect state x == 5
  expect state scores == [some(-2), some(3)]
  expect state items in [] ["bar", "baz"]
  expect state x in none some(5)
  expect state x in some(1) 5
"#;
    std::fs::write(dir.0.join(file), script).unwrap();
    let outcome = exact_test(&dir.0, file);
    assert_eq!(outcome.text, "1 tests, 0 failed", "{:?}", outcome.findings);

    let wrong = [
        r#"items == ["baz", "bar"]"#,
        r#"items == ["bar"]"#,
        r#"items == ["bar", "baz", "extra"]"#,
        "plain == some(5)",
        "empty == some(5)",
        "x == some(4)",
        "scores == [-2, some(3)]",
        "scores == [some(-2), none]",
        "items in [] [true]",
        "plain in none some(5)",
    ];
    let mut source = String::from("test \"mismatches\":\n");
    for condition in wrong {
        source.push_str(&format!("  expect state {condition}\n"));
    }
    std::fs::write(dir.0.join(file), source).unwrap();
    let failed = failures(&exact_test(&dir.0, file));
    assert_eq!(failed[0].1.len(), wrong.len(), "{failed:?}");
    let messages = &failed[0].1;
    assert!(
        messages[0].contains(r#"index 0: expected "baz", got "bar""#),
        "{messages:?}"
    );
    assert!(messages[1].contains("got a list of length 2"));
    assert!(messages[3].contains("expected == some(5), got 5"));
    assert!(messages[5].contains("expected == some(4), got some(5)"));
    assert!(messages[6].contains("index 0: expected -2, got some(-2)"));
}

#[test]
fn seeded_committed_sends_include_the_queue_but_exclude_refused_actions() {
    let rows = super::expect_no_failures_tests::reported(
        r#"type Receipt = { saved: bool }
source save(value: string, qty: number) -> Receipt:
  url "https://example.org/items"
  method "POST"
  body json
component App:
  mutation saved as shape Receipt queue
  state n = 0.5
  state label = ""
  action refuse:
    send saved = save("Water", 3)
    label = range(n).join(",")
  action store:
    send saved = save("Coffee", 1)
    send saved = save("Tea", 2)
  view:
    column:
      button "Save" press=store testId="save"
      button "Refuse" press=refuse testId="refuse"
"#,
        r#"test "queued":
  tap "refuse" expect refusal
  expect sent save times == 0
  tap "save"
  expect fetch "https://example.org/items" times == 1
  expect sent save times == 2
  expect sent save.0 == "Tea"
  expect sent save.1 == 2
  expect sent save.0 == "Coffee"
  expect sent save.1 == "2"
  reload
  expect sent save times == 0
"#,
    );
    let errors = &rows[0].1;
    assert_eq!(errors.len(), 2, "{rows:?}");
    assert!(errors[0].contains("Tea") && errors[0].contains("Coffee"));
    assert!(errors[1].contains(r#""2""#) && errors[1].contains("got 2"));
}

#[test]
fn seeded_committed_state_paths_require_two_present_scalars() {
    let rows = super::expect_no_failures_tests::reported(
        r#"component App:
  state rows = [1, 2, 1]
  view:
    text "List"
"#,
        r#"test "compare":
  expect state rows.0 == state rows.2
  expect state rows.0 == state rows.1
  expect state rows.3 == state rows.4
  expect state rows == state rows
"#,
    );
    let errors = &rows[0].1;
    assert_eq!(errors.len(), 3, "{rows:?}");
    assert!(errors[0].contains("rows.0 (1)") && errors[0].contains("rows.1 (2)"));
    assert!(errors[1].contains("outside list"));
    assert!(errors[2].contains("scalar"));
}

#[test]
fn seeded_committed_state_path_ignores_data_in_an_imported_file() {
    let dir = Dir::fresh().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.0.join(name), text).unwrap();
    write("data.json", "3");
    write(
        "helper.contract",
        r#"data foo: number from "./data.json"
fn label() -> string = "Sample"
"#,
    );
    write(
        "app.contract",
        r#"use label from "./helper.contract"
component App:
  state foo = 1
  state a = 1
  view:
    text label()
test "compare":
  expect state a == state foo
"#,
    );
    let out = exact_test(&dir.0, "app.contract");
    assert_eq!(out.text, "1 tests, 0 failed", "{:?}", out.findings);
}
