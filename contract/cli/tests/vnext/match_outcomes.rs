//! `match` on a resource outside the view tree: in expressions, derives and actions.

use super::exact_runner::{Event, Outcome, Response, Runner};
use super::{boot, text_of, view_id, EmptySource};

fn press(r: &mut Runner<EmptySource>, id: &str) {
    let view = view_id(r, id);
    r.dispatch(view, Event::Press)
        .unwrap_or_else(|e| panic!("press {id}: {e:?}"));
}

fn answer(r: &mut Runner<EmptySource>, body: &str) {
    let requests = r.take_requests();
    assert_eq!(requests.len(), 1);
    r.fulfill(
        requests[0].ticket,
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }),
    )
    .unwrap();
}

#[test]
fn ok_binds_the_answer_in_expressions_and_actions() {
    let (plan, mut r) = boot(
        r#"
api shop:
  url "https://shop.example"
  source product() -> string:
    get "/product"
component App:
  resource item = shop.product()
  state assigned = "none"
  state branched = "none"
  derive label = match item { case Ok(v) => `derive ${v}`, case Pending => "wait", case Failed(e) => e.message }
  action read:
    assigned = match item { case Ok(v) => `set ${v}`, case Pending => "wait", case Failed(e) => e.message }
    match item:
      Ok(v):
        branched = `case ${v}`
      Pending:
        branched = "wait"
      Failed(e):
        branched = e.message
  action again:
    refresh item
  view:
    column:
      button("Read", press=read, testId="read")
      button("Again", press=again, testId="again")
      text(label, testId="derive")
      text(match item { case Pending => "wait", case Failed(e) => e.message, case Ok(v) => `last ${v}` }, testId="last")
      text(`${assigned}, ${branched}`, testId="action")
"#,
        EmptySource,
    );
    assert_eq!(text_of(&r, "derive"), "wait");
    assert_eq!(text_of(&r, "last"), "wait");
    press(&mut r, "read");
    assert_eq!(text_of(&r, "action"), "wait, wait");

    for name in ["Kettle", "Mug"] {
        answer(&mut r, &format!("\"{name}\""));
        assert_eq!(text_of(&r, "derive"), format!("derive {name}"));
        assert_eq!(text_of(&r, "last"), format!("last {name}"));
        press(&mut r, "read");
        assert_eq!(text_of(&r, "action"), format!("set {name}, case {name}"));
        press(&mut r, "again");
    }

    let warnings = contract_lower::termination::plan_warnings(&plan);
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A route component's resource is renamed when it moves to the app, and its
/// `when` condition adds the `Idle` case.
#[test]
fn ok_binds_the_answer_of_a_gated_route_resource() {
    let open = |id: &str| {
        let (_plan, mut r) = boot(
            &format!(
                r#"
api shop:
  url "https://shop.example"
  source product(id: string) -> string:
    get "/product/{{id}}"
routes nav
  home "/" Home
  detail "/product/:id" Detail
component App:
  action open:
    nav = push(nav, path("detail", "{id}"))
  view:
    column:
      outlet(nav)
      button("Open", press=open, testId="open")
component Home:
  view:
    text("Home")
component Detail(id: string):
  resource item = shop.product(id) when id != "none"
  state picked = ""
  action pick:
    match item:
      Ok(item):
        picked = item
      _:
        picked = "missing"
  view:
    column:
      button("Pick", press=pick, testId="pick")
      text(match item {{ case Ok(v) => v, case Idle => "idle", case Pending => "wait", case Failed(e) => e.message }}, testId="detail")
      text(picked, testId="picked")
"#
            ),
            EmptySource,
        );
        press(&mut r, "open");
        r
    };

    let mut idle = open("none");
    assert!(idle.take_requests().is_empty());
    assert_eq!(text_of(&idle, "detail"), "idle");
    press(&mut idle, "pick");
    assert_eq!(text_of(&idle, "picked"), "missing");

    let mut r = open("42");
    assert_eq!(text_of(&r, "detail"), "wait");
    answer(&mut r, "\"Kettle\"");
    assert_eq!(text_of(&r, "detail"), "Kettle");
    press(&mut r, "pick");
    assert_eq!(text_of(&r, "picked"), "Kettle");
}
