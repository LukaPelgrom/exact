use contract_syntax::{Step, TestDecl};
use exact_session::request_json::{matches_request, parse_expected, Body};

fn expected(test: &TestDecl) -> Result<(&str, &str, Option<Body>), String> {
    let Some(Step::ExpectRequest { method, url, body, .. }) = test.steps.last() else {
        panic!("expected a request assertion");
    };
    Ok((method, url, parse_expected(body.as_deref())?))
}

#[test]
fn a_timer_requesting_a_native_edit_cannot_earn_a_held_claim() {
    let dir = crate::replay::Dir(crate::replay::fresh().unwrap());
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  action replace:
    setRangeText("draft", "New")
  task change when true:
    after(20, replace)
  view:
    input aria-label="Draft" id="draft" testId="draft"
"#,
    )
    .unwrap();
    let tests =
        contract::tests("test \"replace\"\n  clock +20\n  expect tree has \"draft\"\n").unwrap();
    let carrier = exact_session::built_carrier();
    let app = super::TestApp::new(&dir.0, &carrier);
    let claim = super::check(&tests[0], app, false, &super::Journal::default());
    let super::Outcome::Unknown { obligation } = claim.outcome() else {
        panic!("{claim}");
    };
    assert!(obligation.contains("line 2") && obligation.contains("setRangeText"), "{claim}");
}

#[test]
fn enter_replays_the_named_field_only_as_a_complete_key() {
    use exact_session::api::Input;
    let input = Input::Enter { target: "search title".into() };
    let steps = crate::replay::test_steps(&[input.to_string()]).unwrap();
    for suffix in ["", " down", " up", " for 20"] {
        let source = format!(
            "test \"submit\":\n  before data\n  {}{suffix}\n  expect no requests\n",
            steps[0]
        );
        let tests = contract::tests(&source).unwrap();
        let Step::Key { target, key, phase, duration, .. } = &tests[0].steps[1] else {
            panic!("expected a replayed key");
        };
        assert_eq!(target, "search title");
        assert_eq!(key, "Enter");
        assert_eq!(phase.is_none() && duration.is_none(), suffix.is_empty());
        let required = exact_session::test_driver::host_requirement(&tests[0]);
        assert_eq!(required.is_none(), suffix.is_empty());
    }
}

#[test]
fn request_assertion_checks_count_method_url_and_json() {
    let body = r#"{"id":1,"title":""}"#;
    let value = parse_expected(Some(body)).unwrap();
    let matches = |issued: &[_]| matches_request("PATCH", "/1", value.as_ref(), issued).unwrap();
    let request =
        |method: &str, url: &str, body: &str| (method.into(), url.into(), body.as_bytes().to_vec());
    let good = request("PATCH", "/1", r#"{ "title":"", "id": 1 }"#);
    assert!(matches(std::slice::from_ref(&good)));
    for wrong in [
        vec![],
        vec![good.clone(), good],
        vec![request("POST", "/1", r#"{"id":1,"title":""}"#)],
        vec![request("PATCH", "/2", r#"{"id":1,"title":""}"#)],
        vec![request("PATCH", "/1", r#"{"id":"1","title":""}"#)],
        vec![request("PATCH", "/1", r#"{"id":1,"title":"","extra":0}"#)],
        vec![request("PATCH", "/1", r#"{"id":1,"title":"wrong","\u0074itle":""}"#)],
        vec![request("PATCH", "/1", "invalid JSON")],
    ] {
        assert!(!matches(&wrong), "{wrong:?}");
    }
}

#[test]
fn a_parsed_request_assertion_keeps_the_authors_number_and_string() {
    let tests = contract::tests(
        r#"test "order"
  before data
  tap "send"
  expect request PATCH "/1" {"n":9007199254740993,"d":1.00000000000000000001,"s":"quoted \"value\""}
"#,
    )
    .unwrap();
    let (method, url, value) = expected(&tests[0]).unwrap();
    let check = |body: &str| {
        matches_request(
            method,
            url,
            value.as_ref(),
            &[("PATCH".into(), "/1".into(), body.as_bytes().into())],
        )
        .unwrap()
    };
    assert!(check(
        r#"{"s":"quoted \"value\"","n":9007199254740993.0,"d":100000000000000000001e-20}"#
    ));
    assert!(!check(r#"{"s":"quoted \"value\"","n":9007199254740992,"d":1.00000000000000000001}"#));
    assert!(!check(r#"{"s":"quoted \"value\"","n":9007199254740993,"d":1.0}"#));
}

#[test]
fn duplicate_expected_members_and_missing_methods_are_refused() {
    let tests = contract::tests(
        r#"test "ambiguous"
  before data
  tap "send"
  expect request PATCH "/1" {"title": "wrong", "\u0074itle": ""}
"#,
    )
    .unwrap();
    assert!(matches!(expected(&tests[0]), Err(e) if e.contains("duplicate JSON member")));
    for step in ["request", "expect request 1"] {
        let error = contract::tests(&format!("test \"missing method\"\n  {step}\n")).unwrap_err();
        assert_eq!(error.id, "syntax-expected-step");
        assert!(error.to_string().contains("GET, POST, PUT, PATCH or DELETE"));
    }
}

#[test]
fn bodiless_and_null_get_request_assertions_match_empty_body() {
    let tests = contract::tests(
        r#"test "get bodiless"
  before data
  tap "load"
  expect request GET "https://api.example/items"

test "get null"
  before data
  tap "load"
  expect request GET "https://api.example/items" null
"#,
    )
    .unwrap();
    let (method, url, body) = expected(&tests[0]).unwrap();
    assert!(body.is_none());
    let get = |body| [("GET".into(), "https://api.example/items".into(), body)];
    assert!(matches_request(method, url, None, &get(vec![])).unwrap());
    assert!(!matches_request(method, url, None, &get(b"{}".to_vec())).unwrap());
    let (method, url, body) = expected(&tests[1]).unwrap();
    assert!(matches_request(method, url, body.as_ref(), &get(vec![])).unwrap());
}

#[test]
fn seeded_unavailable_pointer_and_scroll_targets_replay_as_false() {
    let dir = crate::replay::Dir(crate::replay::fresh().unwrap());
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state visible = true
  action hide(e: PointerEvent):
    visible = false
  view:
    column:
      view testId="disabled" disabled=true pointerdown=hide
      text "Hidden" testId="hidden" display="none"
      if visible:
        view testId="retired" pointerdown=hide
"#,
    )
    .unwrap();
    let tests = contract::tests(
        r#"test "disabled":
  tap "disabled" drag 0 -80
test "retired":
  tap "retired" drag 0 -80
test "hidden":
  scroll "hidden"
test "missing":
  scroll "missing"
"#,
    )
    .unwrap();
    let carrier = exact_session::built_carrier();
    let app = super::TestApp::new(&dir.0, &carrier);
    for test in tests {
        let claim = super::check(&test, app, false, &super::Journal::default());
        assert!(matches!(claim.outcome(), super::Outcome::False { .. }), "{claim}");
    }
}

#[test]
fn burst_replays_a_stale_focus_copy_before_the_typescript_answer() {
    let dir = crate::replay::Dir(crate::replay::fresh().unwrap());
    let source = include_str!("../../tests/fixtures/burst/app.contract");
    std::fs::write(dir.0.join("app.contract"), source.replace("&& current", "&& copied")).unwrap();
    std::fs::write(dir.0.join("app.ts"), "export function leave(): boolean { return true; }")
        .unwrap();
    let tests = contract::tests(
        r#"test "stale"
  burst
    type "search" key "Escape"
    type "list" key "j"
  expect no requests
  expect state copied == true
  expect state selected == 1
"#,
    )
    .unwrap();
    let carrier = exact_session::built_carrier();
    let app = super::TestApp::new(&dir.0, &carrier);
    let claim = super::check(&tests[0], app, false, &super::Journal::default());
    let super::Outcome::False { counterexample, .. } = claim.outcome() else {
        panic!("{claim}");
    };
    assert_eq!(claim.detail(), "state selected: expected == 1, got 0");
    assert_eq!(
        serde_json::json!(counterexample)["inputs"],
        serde_json::json!([
            "open /",
            "key search \"Escape\"",
            "key list \"j\"",
            "deliver 1 called"
        ])
    );
}

#[test]
fn burst_keys_need_a_handler_to_support_request_claims() {
    let key = super::Input::Key { target: "list".into(), key: "j".into() };
    assert!(super::require_handler(&key, &super::Handler::Absent).is_err());
}
