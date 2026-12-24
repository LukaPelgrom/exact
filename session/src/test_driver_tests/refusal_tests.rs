use super::*;

const SAMPLE_MANIFEST: &str =
    r#"{"app":{"id":"com.example.sample","name":"Sample"},"host":{"ios":{}}}"#;

fn check_compile_refusal(dir: &Dir, app: &str, code: &str, at: (usize, usize), token: &str) {
    std::fs::write(dir.0.join("app.contract"), app).unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "first":
  expect tree has "clock"
test "second":
  expect tree missing "clock"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    assert_eq!(
        out.text, "2 tests, 0 failed, 2 unknown",
        "{:?}",
        out.findings
    );
    let [error] = out.findings.as_slice() else {
        panic!("{:?}", out.findings);
    };
    assert_eq!(error.id, "session.refused");
    assert!(error.message.contains(code), "{error:?}");
    let span = error.range.as_ref().unwrap();
    assert_eq!(span.file, "app.contract");
    assert_eq!((span.line, span.column), at);
    assert_eq!(&app[span.start..span.end], token);
    for (i, name) in ["first", "second"].iter().enumerate() {
        let row = &out.result["tests"][i];
        assert_eq!(row["name"], *name);
        assert!(row["unknown"].as_str().unwrap().contains("compile"));
        assert_eq!(row["failures"], serde_json::json!([]));
        assert_eq!(row["inputs"], serde_json::json!([]));
        assert!(row["checkpoint"].is_null());
    }
}

#[test]
fn seeded_app_compile_error_is_located_once_and_leaves_tests_unknown() {
    let dir = Dir::fresh().unwrap();
    let app = r#"component App:
  view:
    Clock()

component Clock:
  resource time = exactTime()
  view:
    text "Time" testId="clock"
"#;
    check_compile_refusal(&dir, app, "[type-child-resource]", (6, 3), "resource");

    let (root, clock) = app.split_once("\n\n").unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        format!("use Clock from \"./Clock.contract\"\n{root}\n"),
    )
    .unwrap();
    std::fs::write(dir.0.join("Clock.contract"), clock).unwrap();
    std::fs::create_dir(dir.0.join("src")).unwrap();
    let imported = exact_test(&dir.0.join("src/.."), "app.test.contract");
    let span = imported.findings[0].range.as_ref().unwrap();
    assert_eq!(span.file, "Clock.contract");
    assert_eq!(&clock[span.start..span.end], "resource");
}

#[test]
fn collection_compile_error_is_located_once_before_any_test_starts() {
    let dir = Dir::fresh().unwrap();
    let app = r#"type Note = { id: string, title: string }
collection notes: Note key id origin:
  order (id)
component Notes:
  view:
    list virtualized=true height=200 estimated-item-height=40:
      for note in notes:
        text note.title color="notacolor"
"#;
    std::fs::write(dir.0.join("app.json"), SAMPLE_MANIFEST).unwrap();
    check_compile_refusal(&dir, app, "[lower-attr-value]", (8, 25), "color");
}

const LOADS: &str = r#"source load() -> string:
  url "https://fixture.example/item"
component App:
  resource item = load() as shape string else empty()
  state count = 1
  action add:
    count = count + 1
  view:
    column:
      text(`${count}`, testId="count")
      button("Add one", press=add, testId="add")
      text(item, testId="item")
"#;

/// The file and line each finding points at, with its message.
fn located(out: &exact_op::Outcome) -> Vec<(&str, usize, &str)> {
    (out.findings.iter())
        .map(|finding| {
            let at = finding.range.as_ref().expect("a source range");
            (at.file.as_str(), at.line, finding.message.as_str())
        })
        .collect()
}

#[test]
fn seeded_each_failure_points_at_its_step_in_the_named_file() {
    let dir = Dir::fresh().unwrap();
    std::fs::create_dir(dir.0.join("flows")).unwrap();
    std::fs::write(dir.0.join("app.contract"), LOADS).unwrap();
    let file = "flows/second.test.contract";
    let test = r#"test "passes":
  expect text "count" == "1"
test "reads":
  tap "add"
  expect text "count" == "3"
  expect state count == 4
test "stops":
  fail fetch "https://unmet.example/" times 1
  fail fetch "https://replaced.example/" times 1
  expect state count == 2
  fail fetch "https://replaced.example/" times 2
  tap "nowhere"
  expect state count == 9
"#;
    std::fs::write(dir.0.join(file), test).unwrap();
    let out = exact_test(&dir.0, file);
    assert_eq!(out.text, "3 tests, 2 failed", "{:?}", out.findings);
    let unmet = |line, url, times| {
        let step = format!("fail fetch \"https://{url}.example/\" times {times}");
        (
            line,
            format!("stops: line {line}: `{step}` matched no release"),
        )
    };
    let reads = [
        r#"expected text "count" to be "3", got Some("2")"#,
        "state count: expected == 4, got 2",
    ];
    let wanted = [
        (5, format!("reads: {}", reads[0])),
        (6, format!("reads: {}", reads[1])),
        unmet(11, "replaced", 2),
        unmet(8, "unmet", 1),
        unmet(9, "replaced", 1),
        (
            12,
            "stops: the Contract test found no control \"nowhere\"".into(),
        ),
        (10, "stops: state count: expected == 2, got 1".into()),
    ];
    let wanted: Vec<_> = (wanted.iter())
        .map(|(line, why)| (file, *line, why.as_str()))
        .collect();
    assert_eq!(located(&out), wanted);
    // Each failure of a row stays one string.
    assert_eq!(out.result["tests"][1]["failures"], serde_json::json!(reads));
}

#[test]
fn seeded_a_failure_before_the_first_step_points_at_the_line_that_caused_it() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), LOADS).unwrap();
    let elsewhere = r#"answer fetch "https://other.example/" with 200 "1""#;
    let item = r#"answer fetch "https://fixture.example/item" with 200 "\"a\"""#;
    let pass = r#"pass fetch "https://fixture.example/item""#;
    let safe_area = r#"prefer safe-area "1 2 3 4""#;
    for (steps, line, why) in [
        (vec![r#"time-zone "Mars/Olympus""#], 1, "Mars/Olympus"),
        (
            vec![r#"prefer safe-area "1 2""#, r#"at "/""#],
            2,
            "safe-area",
        ),
        (
            vec![safe_area, "prefer prefers-color-scheme sepia", r#"at "/""#],
            3,
            "sepia",
        ),
        (vec![elsewhere, r#"at "/""#], 3, "No reply for GET"),
        (vec![r#"at "/""#, elsewhere], 2, "No reply for GET"),
        (vec![elsewhere], 1, "No reply for GET"),
        (
            vec![item, r#"at "/""#, elsewhere, "clock settle", pass, "reload"],
            7,
            "No reply for GET",
        ),
    ] {
        let test = format!("test \"launch\":\n  {}\n", steps.join("\n  "));
        std::fs::write(dir.0.join("app.test.contract"), &test).unwrap();
        let out = exact_test(&dir.0, "app.test.contract");
        let [(file, at, said)] = located(&out)[..] else {
            panic!("{test}{:?}", out.findings);
        };
        assert!(said.contains(why), "{test}{said}");
        assert_eq!((file, at), ("app.test.contract", line), "{test}{said}");
    }
}

#[test]
fn seeded_hostless_tests_stop_at_the_first_command_that_needs_a_presenter() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  home "/"
  note "/note"
component App:
  state selecting = false
  action arm:
    selecting = true
  action edit:
    if selecting:
      selectText("draft")
    else:
      focus("draft")
  action open:
    openWindow(path("note"))
  action raise:
    focus()
  view:
    column:
      input aria-label="Draft" id="draft" testId="draft"
      button "Arm" press=arm testId="arm"
      button "Edit" press=edit testId="edit"
      button "Open" press=open testId="open"
      button "Raise" press=raise testId="raise"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "select":
  tap "arm"
  tap "edit"
  expect tree has "draft"
  tap "open"
test "focus":
  tap "edit"
  expect focused "draft"
test "open":
  reload
  tap "open"
  expect tree has "draft"
test "unavailable is not a refused input":
  tap "open" expect refusal
test "raise window":
  tap "raise"
test "wrong":
  tap "edit"
  expect tree missing "draft"
test "wrong before selection":
  expect tree missing "draft"
  tap "arm"
  tap "edit"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    assert_eq!(
        out.text, "7 tests, 1 failed, 5 unknown",
        "{:?}",
        out.findings
    );
    let rows = &out.result["tests"];
    for (row, finding, line, command) in [
        (&rows[0], &out.findings[0], 3, "selectText"),
        (&rows[2], &out.findings[1], 11, "openWindow"),
        (&rows[3], &out.findings[2], 14, "openWindow"),
        (&rows[4], &out.findings[3], 16, "focus()"),
    ] {
        let why = row["unknown"].as_str().unwrap();
        assert!(why.contains(command) && why.contains("presenter"), "{why}");
        assert_eq!(finding.id, "verify.incomplete");
        assert_eq!(finding.range.as_ref().unwrap().line, line);
        assert_eq!(row["failures"], serde_json::json!([]));
        let checkpoint = row["checkpoint"].as_str().unwrap();
        assert!(finding.actual.as_ref().unwrap().ends_with(checkpoint));
    }
    assert_eq!(
        rows[0]["inputs"],
        serde_json::json!(["open /", "press arm", "press edit"])
    );
    assert_eq!(
        rows[2]["inputs"],
        serde_json::json!(["open /", "open /", "press open"])
    );
    assert_eq!(out.findings[4].id, "verify.false");
    assert_eq!(out.findings[5].id, "verify.false");
    assert!(out.findings[5].actual.is_some());
    assert_eq!(out.findings[6].id, "verify.incomplete");
    assert!(out.findings[6].actual.is_none());
}

#[test]
fn a_presenter_stop_keeps_delivered_replies_and_leaves_later_faults_unchecked() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"source load() -> string:
  url "https://fixture.example/item"
component App:
  resource item = load() as shape string else empty()
  action refreshItem:
    refresh item
  action selectDraft:
    setSelectionRange("draft", 0, 2)
    focus()
  view:
    column:
      input aria-label="Draft" value=item id="draft" testId="draft"
      button "Select" press=selectDraft testId="select"
      button "Refresh" press=refreshItem testId="refresh"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "select before refresh":
  answer fetch "https://fixture.example/item" with 200 "\"Saved\""
  expect text "draft" == "Saved"
  fail fetch "https://fixture.example/item" times 1
  tap "select"
  tap "refresh"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    let row = &out.result["tests"][0];
    assert_eq!(row["failures"], serde_json::json!([]));
    assert_eq!(row["injected"].as_array().unwrap().len(), 1);
    assert_eq!(
        row["inputs"],
        serde_json::json!(["open /", "deliver 1 response 200", "press select"])
    );
    assert_eq!(out.findings.len(), 1);
    let finding = &out.findings[0];
    assert_eq!(finding.id, "verify.incomplete");
    assert_eq!(finding.range.as_ref().unwrap().line, 5);
    assert!(finding.message.contains("setSelectionRange"));
}

#[test]
fn type_expect_refusal_handles_bounds_disabled_readonly_accepted_and_missing() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.json"), SAMPLE_MANIFEST).unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state day = "2026-12-06"
  action pick(value: string):
    day = value
  view:
    column:
      input type="date" value=day min="1980-01-01" max="2026-12-31" change=pick aria-label="Day" testId="day"
      input type="date" value=day disabled=true change=pick aria-label="Disabled day" testId="disabled-day"
      input type="date" value=day readonly=true change=pick aria-label="Readonly day" testId="readonly-day"
"#,
    )
    .unwrap();

    // Out-of-bounds, invalid, disabled, and readonly writes succeed with `expect refusal`,
    // leave state untouched, and let subsequent steps and assertions run normally.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "refused date writes leave day unchanged":
  type "day" "1970-01-01" expect refusal
  expect state day == "2026-12-06"
  type "day" "2027-01-01" expect refusal
  type "day" "2026-02-29" expect refusal
  type "disabled-day" "2000-01-01" expect refusal
  type "readonly-day" "2000-01-01" expect refusal
  expect state day == "2026-12-06"
  type "day" "2000-01-01"
  expect state day == "2000-01-01"
"#,
    )
    .unwrap();
    let passed = exact_test(&dir.0, "app.test.contract");
    assert!(
        passed.findings.is_empty(),
        "expected refusal date test must pass: {:?}",
        passed.findings
    );
    assert_eq!(passed.text, "1 tests, 0 failed");

    // An accepted write, a missing target, and a plain refused write must all fail clearly.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "accepted write fails expect refusal":
  type "day" "2000-01-01" expect refusal

test "missing target fails expect refusal":
  type "missing" "1970-01-01" expect refusal

test "plain type remains strict on refusal":
  type "day" "1970-01-01"
"#,
    )
    .unwrap();
    let failed = exact_test(&dir.0, "app.test.contract");
    assert_eq!(failed.text, "3 tests, 3 failed", "{:?}", failed.findings);
    assert_eq!(failed.findings.len(), 3, "{:?}", failed.findings);
    assert!(
        failed.findings[0]
            .message
            .contains("the Contract test expected Type to be refused, but it was accepted"),
        "{:?}",
        failed.findings[0]
    );
    assert!(
        failed.findings[1]
            .message
            .contains("the Contract test found no field \"missing\""),
        "{:?}",
        failed.findings[1]
    );
    assert!(
        failed.findings[2]
            .message
            .contains("the Contract test's Type was refused"),
        "{:?}",
        failed.findings[2]
    );
}

#[test]
fn tap_expect_refusal_handles_non_interactive_disabled_inert_refusing_accepted_and_missing() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.json"), SAMPLE_MANIFEST).unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state open = false
  state count = 0
  state n = 0.5
  state value = ""
  action show:
    open = true
  action bump:
    count = count + 1
  action refuse:
    value = range(n).join(",")
  view:
    column:
      row testId="pending":
        text "Pending"
      button "Open" press=show testId="open"
      button "Disabled" disabled=true press=bump testId="disabled"
      column inert=true:
        button "Inert" press=bump testId="inert-btn"
      button "Refuse" press=refuse testId="refuse"
      if open:
        column testId="sheet":
          text "Sheet"
"#,
    )
    .unwrap();

    // Non-interactive rows (`CommitRefused`), disabled/inert buttons (`Dropped`),
    // refusing actions (`CommitRefused`), and non-menu contextmenu taps (`CommitRefused`)
    // all satisfy `expect refusal` and allow remaining assertions to run.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "refused taps do nothing and continue":
  tap "pending" expect refusal
  expect tree missing "sheet"
  tap "disabled" expect refusal
  tap "Disabled" expect refusal
  tap "inert-btn" expect refusal
  tap "refuse" expect refusal
  tap "pending" contextmenu expect refusal
  expect state count == 0
  expect state value == ""
  expect tree missing "sheet"
  tap "open"
  expect tree has "sheet"
"#,
    )
    .unwrap();
    let passed = exact_test(&dir.0, "app.test.contract");
    assert!(
        passed.findings.is_empty(),
        "expected refusal tap test must pass: {:?}",
        passed.findings
    );
    assert_eq!(passed.text, "1 tests, 0 failed");

    // An accepted tap, a missing target, and plain refused taps must all fail clearly.
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "accepted tap fails expect refusal":
  tap "open" expect refusal

test "missing tap target fails expect refusal":
  tap "missing" expect refusal

test "missing context target fails expect refusal":
  tap "missing" contextmenu expect refusal

test "plain tap on non-interactive row stays strict":
  tap "pending"

test "plain tap on disabled button stays strict":
  tap "disabled"

test "plain tap on refusing action stays strict":
  tap "refuse"
"#,
    )
    .unwrap();
    let failed = exact_test(&dir.0, "app.test.contract");
    assert_eq!(failed.text, "6 tests, 6 failed", "{:?}", failed.findings);
    assert_eq!(failed.findings.len(), 6, "{:?}", failed.findings);
    assert!(
        failed.findings[0]
            .message
            .contains("the Contract test expected Tap to be refused, but it was accepted"),
        "{:?}",
        failed.findings[0]
    );
    assert!(
        failed.findings[1]
            .message
            .contains("the Contract test found no control \"missing\""),
        "{:?}",
        failed.findings[1]
    );
    assert!(
        failed.findings[2]
            .message
            .contains("the Contract test found no context target \"missing\""),
        "{:?}",
        failed.findings[2]
    );
    let action = &failed.findings[5].message;
    assert!(action.contains("Action `refuse`"), "{action}");
    assert!(
        action.contains("range requires a finite, nonnegative whole count"),
        "{action}"
    );
    for finding in &failed.findings[3..] {
        assert!(
            finding
                .message
                .contains("the Contract test's Tap was refused"),
            "unexpected finding: {finding:?}"
        );
    }
}

#[test]
fn expect_refusal_preserves_checkpoint_and_reopen_state() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state day = "2026-12-06"
  state count = 0
  action pick(value: string):
    day = value
  action bump:
    count = count + 1
  view:
    column:
      input type="date" value=day min="1980-01-01" max="2026-12-31" change=pick aria-label="Day" testId="day"
      row testId="pending":
        text "Pending"
      button "Disabled" disabled=true press=bump testId="disabled"
"#,
    )
    .unwrap();
    let boot = parse(
        &dir.0,
        "test \"boot\":\n  expect state day == \"2026-12-06\"\n",
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0);
    let steps = parse(
        &dir.0,
        r#"test "steps":
  type "day" "1970-01-01" expect refusal
  tap "pending" expect refusal
  tap "disabled" expect refusal
  type "day" "2000-01-01"
"#,
        CompileMode::Authored,
    )
    .unwrap()
    .remove(0)
    .steps;

    run(
        &dir.0,
        crate::built_carrier(),
        &boot,
        CompileMode::Authored,
        |client, result| {
            assert!(
                result.assertions.is_empty() && result.failures.is_empty(),
                "{result:?}"
            );
            let before = client.checkpoint();
            // CommitRefused steps leave the checkpoint unchanged.
            run_step(client, &steps[0])?;
            assert_eq!(client.checkpoint(), before);
            run_step(client, &steps[1])?;
            assert_eq!(client.checkpoint(), before);
            // Dropped step leaves state unchanged and replays cleanly.
            run_step(client, &steps[2])?;
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2026-12-06"
            ));
            // Subsequent accepted write commits and survives reopen.
            run_step(client, &steps[3])?;
            let after = client.checkpoint();
            assert_ne!(after, before);
            assert!(matches!(
                call(client, Op::Reopen(after.clone()))?,
                Answer::Url(_)
            ));
            assert_eq!(client.checkpoint(), after);
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2000-01-01"
            ));
            assert!(matches!(
                call(client, Op::Reopen(before.clone()))?,
                Answer::Url(_)
            ));
            assert!(matches!(
                call(client, Op::TestValue("day".into()))?,
                Answer::TestValue(Ok(crate::api::TestValue::Text(ref s))) if s == "2026-12-06"
            ));
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn expecting_a_refusal_does_not_consume_the_turn_record() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state n = 0.5
  state value = ""
  action refuse:
    value = range(n).join(",")
  view:
    column:
      button "Disabled" disabled=true press=refuse testId="disabled"
      button "Refuse" press=refuse testId="refuse"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "a dropped input has no refused turn":
  tap "disabled" expect refusal
  expect no failures

test "each refused turn is reported once, even across reload":
  tap "refuse" expect refusal
  expect no failures
  expect no failures
  tap "refuse" expect refusal
  reload
  tap "refuse" expect refusal
  expect no failures
  expect no failures
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    let rows = failures(&out);
    assert_eq!(rows.len(), 2, "{:?}", out.findings);
    assert!(rows[0].1.is_empty(), "{rows:?}");
    assert_eq!(rows[1].1.len(), 3, "{rows:?}");
    for (message, turn) in rows[1].1.iter().zip([1, 2, 1]) {
        assert!(
            message.starts_with(&format!("expected no failures, but turn {turn} ")),
            "{rows:?}"
        );
    }
    let checkpoint = out.result["tests"][1]["checkpoint"].as_str().unwrap();
    let trace = format!(
        "open /; press refuse; press refuse; open /; press refuse -> checkpoint {checkpoint}"
    );
    assert_eq!(out.findings.len(), 3);
    assert_eq!(out.findings[0].actual.as_ref(), Some(&trace));
    for finding in &out.findings[1..] {
        assert_eq!(finding.lost.as_deref(), Some("The test failed."));
        assert!(finding.actual.is_none());
    }
}

#[test]
fn a_refused_test_step_reports_only_its_own_cause() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state query = ""
  derive rows = range(query == "" ? 0 : 65537)
  action expand:
    query = "x"
  view:
    column:
      input bind=query testId="query" aria-label="Query"
      button "Expand" press=expand testId="expand"
      button "Off" disabled=true press=expand testId="off"
      text `Count ${rows.length}`
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "type":
  type "query" "x"

test "tap":
  tap "expand"

test "dropped after refusal":
  tap "expand" expect refusal
  tap "off"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    let rows = failures(&out);
    assert_eq!(rows.len(), 3, "{:?}", out.findings);
    for ((_, messages), step) in rows[..2].iter().zip(["Type", "Tap"]) {
        assert_eq!(messages.len(), 1);
        assert!(
            messages[0].starts_with(&format!("the Contract test's {step} was refused")),
            "{messages:?}"
        );
        assert!(messages[0].contains("derive `rows`"), "{messages:?}");
        assert!(
            messages[0].contains("IterationLimit { pc: "),
            "{messages:?}"
        );
        assert!(messages[0].contains("65,536 list steps"), "{messages:?}");
    }
    assert_eq!(rows[2].1, ["the Contract test's Tap was refused"]);
}
