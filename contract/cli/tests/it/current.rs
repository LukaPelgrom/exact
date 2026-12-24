//! LLP 1161.001: `current(x)`, whether a resource shows an answer to its
//! current call arguments, through each row of D1's table.

use crate::exact_runner::{
    Answer, DataError, DataSource, Event, FailureKind, Kernel, Outcome, Request, Response, Runner,
    Store, Value,
};
use exact_kernel_style::PropId;

#[derive(Default)]
struct Search {
    saves: usize,
}

impl DataSource for Search {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!()
    }
    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        if source == "saveEdit" {
            self.saves += 1;
            return Ok(Answer::Now(Value::str("saved")));
        }
        let q = args[0].as_str().unwrap_or("");
        Ok(Answer::Later(Request::get(&format!(
            "https://search.test/?q={q}"
        ))))
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        if let Outcome::Failed { message, .. } = outcome {
            return Err(DataError::Unavailable(message));
        }
        Ok(Answer::Now(Value::str(&format!(
            "for {}",
            args[0].as_str().unwrap_or("")
        ))))
    }
}

const SRC: &str = r#"component App:
  state query = "a"
  state tick = 0
  resource results = search(query) with tick as shape string else empty()
  mutation saved as shape string refreshes results
  derive shown = current(results)
  derive readFailed = failed(results)
  derive code = match failure(results) { case some(e) => e.code, case none => "" }
  action save:
    send saved = saveEdit()
  action search(q: string):
    query = q
  action retry:
    refresh results
  action later:
    tick = tick + 1
  view:
    column:
      text (current(results) ? results : "loading") testId="out"
      if current(results) && failed(results):
        button "Retry" press=retry testId="retry"
"#;

fn boot() -> Runner<Search> {
    Runner::boot(
        contract::compile(SRC).unwrap(),
        Search::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn ok() -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: vec![],
        body: b"{}".to_vec(),
    })
}

fn offline() -> Outcome {
    Outcome::Failed {
        kind: FailureKind::Network,
        message: "offline".into(),
    }
}

fn current<D: DataSource>(r: &Runner<D>) -> bool {
    r.derive("shown") == Some(&Value::Bool(true))
}

fn text<D: DataSource>(r: &Runner<D>) -> String {
    let k = r.kernel();
    let key = k.find_first_by_test_id("out").unwrap();
    k.node_by_key(key)
        .unwrap()
        .props
        .str(PropId::Text)
        .unwrap()
        .to_string()
}

/// Lands the one request out.
fn land(r: &mut Runner<Search>, outcome: Outcome) {
    let requests = r.take_requests();
    assert_eq!(requests.len(), 1, "one request out");
    r.fulfill(requests[0].ticket, outcome).unwrap();
}

#[test]
fn the_placeholder_is_not_current_and_the_answer_is() {
    let mut r = boot();
    assert!(!current(&r), "boot shows the placeholder");
    assert_eq!(text(&r), "loading");
    land(&mut r, ok());
    assert!(current(&r));
    assert_eq!(text(&r), "for a");
}

#[test]
fn new_arguments_are_not_current_until_their_answer_lands() {
    let mut r = boot();
    land(&mut r, ok());
    r.act("search", vec![Value::str("b")]).unwrap();
    assert!(!current(&r), "the shown answer is a's");
    assert_eq!(r.resource("results"), Some(&Value::str("for a")));
    assert_eq!(text(&r), "loading");
    land(&mut r, ok());
    assert!(current(&r));
    assert_eq!(text(&r), "for b");
}

#[test]
fn a_refresh_and_a_with_value_leave_it_current() {
    let mut r = boot();
    land(&mut r, ok());
    r.act("retry", vec![]).unwrap();
    assert!(current(&r), "a refresh of the same arguments");
    assert_eq!(text(&r), "for a");
    land(&mut r, ok());
    r.act("later", vec![]).unwrap();
    assert!(current(&r), "a `with` value is context, not identity");
    land(&mut r, ok());
    assert!(current(&r));
}

#[test]
fn a_failure_for_new_arguments_is_not_current_and_a_failed_refresh_is() {
    let mut r = boot();
    land(&mut r, ok());

    r.act("save", vec![]).unwrap();
    land(&mut r, offline());
    assert_eq!(r.slot("saved"), Some(&Value::some(Value::str("saved"))));
    assert!(current(&r), "a's answer still answers a");
    assert_eq!(text(&r), "for a");
    assert_eq!(r.derive("readFailed"), Some(&Value::Bool(true)));
    assert_eq!(r.derive("code"), Some(&Value::str("error")));

    let retry = r.kernel().find_first_by_test_id("retry").unwrap();
    r.dispatch(retry, Event::Press).unwrap();
    assert_eq!(r.data_ref().saves, 1);
    assert_eq!(r.derive("readFailed"), Some(&Value::Bool(false)));
    assert_eq!(r.derive("code"), Some(&Value::str("")));
    land(&mut r, ok());
    assert_eq!(text(&r), "for a");
    assert_eq!(r.derive("code"), Some(&Value::str("")));
    assert!(r.kernel().find_by_test_id("retry").is_empty());

    r.act("search", vec![Value::str("b")]).unwrap();
    land(&mut r, offline());
    assert!(!current(&r), "a's answer kept, b failed");
    assert_eq!(r.derive("readFailed"), Some(&Value::Bool(true)));
    assert!(r.kernel().find_by_test_id("retry").is_empty());
    assert_eq!(text(&r), "loading");

    r.act("search", vec![Value::str("a")]).unwrap();
    assert!(current(&r), "back to the arguments the kept answer answers");
    assert_eq!(r.derive("code"), Some(&Value::str("")));
}

#[test]
fn a_mutation_or_a_derive_is_refused() {
    for (decl, arg) in [
        ("mutation sent as shape string", "sent"),
        ("derive d = 1", "d"),
    ] {
        let src =
            format!("component App\n  {decl}\n  view\n    text (current({arg}) ? \"y\" : \"n\")\n");
        let errors = contract::compile(&src).unwrap_err();
        assert!(
            format!("{errors:?}").contains("type-current-argument"),
            "{arg}: {errors:?}"
        );
    }
}
