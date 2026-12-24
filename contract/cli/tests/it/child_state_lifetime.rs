//! Child state lives with its row, arm or root instance. An inlined task
//! needs root state. A keyed child runs its tasks in its own frame.

mod keyed;

use crate::exact_runner::Kernel;
use crate::exact_runner::{
    Answer, DataError, DataSource, Event, Outcome, Request, Response, Runner, Store, Value,
};
use exact_kernel_style::PropId;

mod repeated_fills;

/// `items()` answers on the first delivery. `wait()` defers its reply.
struct Items;

impl DataSource for Items {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        match source {
            "items" => Ok(Value::list(
                [2.0, 3.0]
                    .map(|n| Value::record(vec![Value::Number(n)]))
                    .to_vec(),
            )),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        if source == "wait" {
            return Ok(Answer::Later(Request::get("https://wait.test/")));
        }
        self.query(source, args).map(Answer::Now)
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::list(
            [5.0, 6.0, 7.0]
                .map(|n| Value::record(vec![Value::Number(n)]))
                .to_vec(),
        )))
    }
}

fn boot(src: &str) -> Runner<Items> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e:?}"));
    boot_plan(plan)
}

fn boot_plan(plan: exact_plan::Plan) -> Runner<Items> {
    Runner::boot(
        plan,
        Items,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn texts(r: &Runner<Items>, id: &str) -> Vec<String> {
    let k = r.kernel();
    k.find_by_test_id(id)
        .into_iter()
        .map(|key| {
            k.node_by_key(key)
                .unwrap()
                .props
                .str(PropId::Text)
                .unwrap()
                .to_string()
        })
        .collect()
}

fn text(r: &Runner<Items>, id: &str) -> String {
    let all = texts(r, id);
    assert_eq!(all.len(), 1, "{id}: {all:?}");
    all[0].clone()
}

fn press(r: &mut Runner<Items>, id: &str) -> Result<(), crate::exact_runner::RunnerError> {
    let key = r.kernel().find_by_test_id(id)[0];
    let view = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(view, Event::Press).map(|_| ())
}

const COUNTER: &str = r#"
component Counter
  props
    start: number
    id: string
  state c = start
  action bump
    c = c + 1
  view
    text `${c}` press=bump testId=id role="button"
"#;

#[test]
fn a_child_state_initializes_from_a_resource_a_derive_and_a_binding_everywhere() {
    let src = format!(
        r#"
type P = {{
  n: number,
}}
component App
  state picked = some(P(n=40))
  action clear
    picked = none
  action pick
    picked = some(P(n=40))
  resource items = items() as shape P[]
  derive total = items.length * 10
  view
    column
      Counter(start=items.length, id="top-resource")
      Counter(start=total, id="top-derive")
      if total > 0
        Counter(start=total + 1, id="when-derive")
        Counter(start=items.length + 1, id="when-resource")
      match picked
        case some(p)
          Counter(start=p.n, id="match-binding")
          Counter(start=p.n + total, id="match-both")
        case none
          text "none"
      for p in items key=p.n.toString()
        Counter(start=p.n + total, id="each")
{COUNTER}"#
    );
    let mut r = boot(&src);
    // The root and match arm mount before the app call answers (LLP 1172.005 E20).
    // Only the conditional arm and rows first mount with the two returned items.
    assert_eq!(text(&r, "top-resource"), "0");
    assert_eq!(text(&r, "top-derive"), "0");
    assert_eq!(text(&r, "when-derive"), "21");
    assert_eq!(text(&r, "when-resource"), "3");
    assert_eq!(text(&r, "match-binding"), "40");
    assert_eq!(text(&r, "match-both"), "40");
    assert_eq!(texts(&r, "each"), ["22", "23"]);
    r.act("clear", vec![]).unwrap();
    r.act("pick", vec![]).unwrap();
    assert_eq!(text(&r, "match-both"), "60");
    assert_eq!(text(&r, "top-derive"), "0");
}

#[test]
fn hiding_a_when_arm_drops_its_childs_state_and_showing_it_starts_again() {
    let src = format!(
        r#"
component App
  state shown = true
  state base = 5
  action toggle
    shown = !shown
  action rebase
    base = base + 100
  view
    column
      if shown
        Counter(start=base, id="c")
      else
        Counter(start=base * 2, id="other")
{COUNTER}"#
    );
    let mut r = boot(&src);
    assert_eq!(text(&r, "c"), "5");
    // Writes from the child's own action persist while the arm shows.
    press(&mut r, "c").unwrap();
    press(&mut r, "c").unwrap();
    assert_eq!(text(&r, "c"), "7");
    // An initializer runs once per instance: a later change to what it
    // read does not run it again.
    r.act("rebase", vec![]).unwrap();
    assert_eq!(text(&r, "c"), "7");
    // Hidden: the arm's state is gone; the else arm starts its own.
    r.act("toggle", vec![]).unwrap();
    assert!(texts(&r, "c").is_empty());
    assert_eq!(text(&r, "other"), "210");
    press(&mut r, "other").unwrap();
    assert_eq!(text(&r, "other"), "211");
    // Shown again: a new instance, initialized now, from what it reads now.
    r.act("toggle", vec![]).unwrap();
    assert_eq!(text(&r, "c"), "105");
    r.act("toggle", vec![]).unwrap();
    assert_eq!(text(&r, "other"), "210", "the else arm restarted too");
}

#[test]
fn a_match_arm_keeps_its_childs_state_while_its_binding_changes() {
    let src = format!(
        r#"
component App
  state v = some(1)
  action next
    v = match v {{ case some(n) => some(n + 1), case none => none }}
  action clear
    v = none
  action set
    v = some(10)
  view
    column
      match v
        case some(n)
          Counter(start=n, id="c")
          text `${{n}}` testId="n"
        case none
          text "none"
{COUNTER}"#
    );
    let mut r = boot(&src);
    assert_eq!(text(&r, "c"), "1");
    press(&mut r, "c").unwrap();
    r.act("next", vec![]).unwrap();
    assert_eq!(text(&r, "n"), "2");
    assert_eq!(
        text(&r, "c"),
        "2",
        "same arm, same instance: its state stays"
    );
    r.act("clear", vec![]).unwrap();
    r.act("set", vec![]).unwrap();
    assert_eq!(
        text(&r, "c"),
        "10",
        "a new instance starts from its binding"
    );
}

#[test]
fn a_refused_commit_rolls_back_a_write_to_an_arms_child_state() {
    let src = r#"
component App
  state shown = true
  state count = 0
  action set(n: number)
    count = n
  view
    column
      if shown
        Counter(count=count)

component Counter
  props
    count: number
  state c = 1
  state checked = 0
  action bump
    c = c + 1
    checked = range(count).length
  view
    text `${c}` press=bump testId="c" role="button"
"#;
    let mut r = boot(src);
    press(&mut r, "c").unwrap();
    assert_eq!(text(&r, "c"), "2");
    // Trap after the first write in the same turn. A source reply has its own turn.
    r.act("set", vec![Value::Number(-1.0)]).unwrap();
    let before = r.kernel().export(None).unwrap();
    let refused = press(&mut r, "c").unwrap_err();
    assert!(refused.contains("RangeCount"), "{refused:?}");
    assert_eq!(r.kernel().export(None).unwrap(), before);
    r.act("set", vec![Value::Number(0.0)]).unwrap();
    press(&mut r, "c").unwrap();
    assert_eq!(text(&r, "c"), "3", "the refused bump left no trace");
}

#[test]
fn an_initializer_reads_a_resource_that_has_not_answered_as_its_placeholder() {
    let src = format!(
        r#"
type P = {{
  n: number,
}}
component App
  resource later = wait() as shape P[]
  view
    column
      text `${{later.length}}` testId="len"
      Counter(start=later.length, id="c")
{COUNTER}"#
    );
    let mut r = boot(&src);
    assert_eq!(text(&r, "len"), "0");
    assert_eq!(text(&r, "c"), "0", "the placeholder: an empty list");
    let ticket = r.take_requests()[0].ticket;
    r.fulfill(
        ticket,
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: Vec::new(),
        }),
    )
    .unwrap();
    assert_eq!(text(&r, "len"), "3");
    assert_eq!(text(&r, "c"), "0", "the answer does not run it again");
}

#[test]
fn keyed_child_reads_bind_props_gates_and_actions_per_use() {
    let mut runner = boot(
        r#"type Detail = {
  title: string,
}

source load(id: number) -> Detail:
  url "https://example.invalid/item/{id}"

component App:
  view:
    column:
      let id = 0
      for id, i in [3, 4] key=id:
        row:
          text i.toString()
          Group(id=id)
          Group(id=(id + 10))

component Group(id: number):
  view:
    Item(id=id)

component Item(id: number):
  state pinned = ""
  resource detail = load(id) when id != 4 as shape Detail else empty()
  derive title = detail.title
  action pin:
    pinned = title
  view:
    column:
      text title testId=`item-${id}`
      button `Pin ${id}` press=pin testId=`pin-${id}`
      text pinned testId=`pinned-${id}`
"#,
    );
    let work = runner.take_requests();
    assert_eq!(work.len(), 3);
    for id in [3, 13, 14] {
        let url = format!("https://example.invalid/item/{id}");
        let ticket = work.iter().find(|r| r.request.url == url).unwrap().ticket;
        let reply = Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: format!(r#"{{"title":"row {id}"}}"#).into_bytes(),
        });
        assert_eq!(runner.fulfill(ticket, reply).unwrap(), Some(()));
        assert_eq!(text(&runner, &format!("item-{id}")), format!("row {id}"));
    }
    assert_eq!(text(&runner, "item-4"), "");
    press(&mut runner, "pin-13").unwrap();
    assert_eq!(text(&runner, "pinned-13"), "row 13");
    assert_eq!(text(&runner, "pinned-3"), "");
}

/// A slot component that shows its fill under an `if` of its own, twice,
/// and once per row of a `for` over `items()` (two rows).
const SLOTS: &str = r#"
component Hide:
  slot
  state open = true
  action flip:
    open = !open
  view:
    column:
      text "flip" press=flip testId="flip" role="button"
      if open:
        children

component Twice:
  slot
  view:
    column:
      children
      children

component Rows:
  props:
    items: P[]
  slot
  view:
    column:
      for p in items key=p.n.toString():
        children
"#;

#[test]
fn a_fills_child_is_owned_by_the_arm_around_children_not_the_use_site() {
    let src = format!(
        r#"
type P = {{
  n: number,
}}
component App
  view
    column
      Hide()
        Counter(start=0, id="c")
{COUNTER}{SLOTS}"#
    );
    let mut r = boot(&src);
    press(&mut r, "c").unwrap();
    press(&mut r, "c").unwrap();
    assert_eq!(text(&r, "c"), "2");
    // The slot component's own `if` hides `children`: the fill's child
    // goes with it, though its use site never stopped rendering.
    press(&mut r, "flip").unwrap();
    assert!(texts(&r, "c").is_empty());
    press(&mut r, "flip").unwrap();
    assert_eq!(text(&r, "c"), "0", "shown again: a new instance");
}

#[test]
fn each_children_is_its_own_instance_twice_or_once_per_row() {
    let src = format!(
        r#"
type P = {{
  n: number,
}}
component App
  resource items = items() as shape P[]
  view
    column
      Twice()
        Counter(start=0, id="twice")
      Rows(items=items)
        Counter(start=10, id="row")
{COUNTER}{SLOTS}"#
    );
    let mut r = boot(&src);
    assert_eq!(texts(&r, "twice"), ["0", "0"]);
    assert_eq!(texts(&r, "row"), ["10", "10"]);
    // A press reaches the first of each: the other copy keeps its own count.
    press(&mut r, "twice").unwrap();
    press(&mut r, "twice").unwrap();
    assert_eq!(texts(&r, "twice"), ["2", "0"]);
    press(&mut r, "row").unwrap();
    assert_eq!(texts(&r, "row"), ["11", "10"]);
}

#[test]
fn a_nested_fill_keeps_its_counter_with_the_row_key() {
    let mut r = boot(&format!(
        r#"
component App
  state names = ["a", "b"]
  action swap
    names = ["b", "a"]
  view
    column
      Rows(names=names)
        Badge()
      Rows(names=names)
        text "other"

component Rows(names: string[])
  slot
  view
    column
      for name in names key=name
        children

component Badge
  view
    Counter(start=0, id="badge")
{COUNTER}"#
    ));
    press(&mut r, "badge").unwrap();
    assert_eq!(texts(&r, "badge"), ["1", "0"]);
    r.act("swap", vec![]).unwrap();
    assert_eq!(texts(&r, "badge"), ["0", "1"]);
}

#[test]
fn a_non_finite_prop_refuses_no_action_of_the_child() {
    let src = r#"
component App
  state d = 1
  action zero
    d = 0
  view
    column
      Meter(ratio=1 / d, odd=d / d)

component Meter
  props
    ratio: number
    odd: number
  state taps = 0
  state big = false
  state same = true
  action tap
    taps = taps + 1
  action check
    big = ratio > 1
    same = odd == odd
  view
    column
      text "tap" press=tap testId="tap" role="button"
      text "check" press=check testId="check" role="button"
      text `${taps} ${big} ${same}` testId="meter"
"#;
    let mut r = boot(src);
    r.act("zero", vec![]).unwrap();
    // `ratio` is now Infinity and `odd` NaN: the captured props are the
    // compiler's arguments, not the host's, so neither is refused.
    press(&mut r, "tap").unwrap();
    assert_eq!(text(&r, "meter"), "1 false true");
    press(&mut r, "check").unwrap();
    assert_eq!(text(&r, "meter"), "1 true false");
}

#[test]
fn a_child_waiting_for_a_derive_leaves_sibling_row_state_in_scope() {
    let source = r#"component Main:
  state values = ["first"]
  derive list = values
  view:
    column:
      SIBLINGS

component Count(items: string[]):
  state size = items.length
  view:
    text size.toString()

component Rows:
  state labels = ["visible"]
  derive shown = labels
  view:
    for name in shown key=name:
      Label(value=name)

component Label(value: string):
  state textValue = value
  view:
    text textValue testId="label"
"#;
    for siblings in [
        "Count(items=list)\n      Rows()",
        "Rows()\n      Count(items=list)",
    ] {
        let runner = boot(&source.replace("SIBLINGS", siblings));
        assert_eq!(text(&runner, "label"), "visible");
    }
}

/// An arm a use's argument decides never shows keeps its child's state in
/// the checker's slots and in the Lean program; only the plan leaves it out.
#[test]
fn a_decided_arm_keeps_its_childs_state_until_the_plan() {
    let src = r#"component App
  view
    column
      Button(loading=false)
component Button(loading: bool)
  view
    if loading:
      Spinner()
    else:
      text "go"
component Spinner
  state n = 0
  view
    text n
"#;
    let lean = contract::lean::lean(src, "App").unwrap();
    assert!(lean.contains("\"n#"), "{lean}");
    let plan = contract::compile(src).unwrap();
    assert!(plan.slots.is_empty(), "the spinner's state is not lowered");
}

/// A child's task is its instance's own: two uses run two timers, each
/// writing its own state.
#[test]
fn a_childs_task_runs_once_per_instance() {
    let src = "component App
  view
    column
      Clock(id=\"a\", step=1)
      Clock(id=\"b\", step=10)
component Clock
  props
    id: string
    step: number
  state n = 0
  action tick
    n = n + step
  task refresh mount
    every(1000, tick)
  view
    text `${n}` testId=id
";
    let mut r = boot(src);
    r.advance_timed(2_000.0);
    assert_eq!((text(&r, "a"), text(&r, "b")), ("2".into(), "20".into()));
    r.advance_timed(3_000.0);
    assert_eq!((text(&r, "a"), text(&r, "b")), ("3".into(), "30".into()));
}

#[test]
fn a_childs_task_under_an_arm_runs_while_the_arm_shows() {
    let lifted = r#"component App:
  state on = true
  action flip:
    on = !on
  view:
    column:
      button("Flip", press=flip, testId="flip")
      if on:
        Clock(step=10)
component Clock(step: number):
  state n = 0
  action tick:
    n = n + step
  task refresh mount:
    every(1000, tick)
  view:
    text(n.toString(), testId="n")
"#;
    let root = r#"component App:
  state on = true
  state n = 0
  action flip:
    on = !on
  action tick:
    n = n + 10
  task refresh when on:
    every(1000, tick)
  view:
    column:
      button("Flip", press=flip, testId="flip")
      if on:
        text(n.toString(), testId="n")
"#;
    for src in [root, lifted] {
        let mut r = boot(src);
        r.advance_timed(2_500.0);
        assert_eq!(text(&r, "n"), "20");
        press(&mut r, "flip").unwrap();
        assert_eq!(r.timer_due_ms(), None);
        r.advance_timed(4_500.0);
        assert!(texts(&r, "n").is_empty());
        press(&mut r, "flip").unwrap();
        assert_eq!(text(&r, "n"), "20");
        r.advance_timed(6_500.0);
        assert_eq!(text(&r, "n"), "40");
    }
}

/// Sharing a component's body leaves its `children` closed: what they ask and time
/// waits for the arm that shows them, as when the component expands inline.
#[test]
fn a_shared_components_children_ask_and_run_while_their_arm_shows() {
    let src = r#"type P = {
  n: number,
}
component App:
  state beats = 0
  action beat:
    beats = beats + 1
  view:
    column:
      Fold(id="a"):
        Feed(id="a-size", beat=beat)
      Fold(id="b"):
        Feed(id="b-size", beat=beat)
      Fold(id="c"):
        text("c")
      Fold(id="d"):
        text("d")
      text(beats.toString(), testId="beats")
component Fold(id: string):
  slot
  state open = false
  action turn:
    open = !open
  view:
    column:
      button(id, press=turn, testId=id)
      if open:
        children
component Feed(id: string, beat: action()):
  resource rows = wait() as shape P[]
  action tick:
    beat()
  task refresh mount:
    every(1000, tick)
  view:
    text(rows.length.toString(), testId=id)
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(plan.component_uses.len(), 2, "`c` and `d` share a body");
    let mut r = boot(src);
    assert!(r.take_requests().is_empty(), "both folds are closed");
    assert_eq!(r.timer_due_ms(), None);
    press(&mut r, "b").unwrap();
    assert_eq!(r.take_requests().len(), 1);
    r.advance_timed(2_000.0);
    assert_eq!(text(&r, "beats"), "2");
    press(&mut r, "b").unwrap();
    assert_eq!(r.timer_due_ms(), None);
}

/// `Fold` places its `children` in different ways. What they own must run as it does
/// in the inline expansion, whether one use, three or eight, which the checker can
/// leave unexpanded. The two folds that own nothing stay shared, and so does every
/// fold whose body shows them once, under no arm.
#[test]
fn what_a_fill_owns_runs_as_it_does_inline_wherever_the_body_shows_it() {
    const REST: &str = "component Card():
  slot
  view:
    column:
      children
component Panel(show: bool):
  slot
  view:
    column:
      if show:
        children
component Ask:
  resource rows = wait() as shape P[]
  view:
    text(rows.length.toString())
component Tick(beat: action()):
  action tick:
    beat()
  task refresh mount:
    every(1000, tick)
  view:
    text(\"tick\")
enum Mode =
  Shut
  Open
";
    // The view under the button, how often each fold runs its child's work at first,
    // and the shared uses left when three folds hold the child. A body that matches on
    // an enum is never shared.
    let views = [
        ("if open:\n        children", 0, 2),
        ("if !open:\n        text(\"shut\")\n      else:\n        children", 0, 2),
        ("match mode:\n        Open:\n          children\n        Shut:\n          text(\"shut\")", 0, 0),
        ("if open:\n        Card():\n          children", 0, 3),
        ("Card():\n        if open:\n          children", 0, 3),
        ("Panel(show=open):\n        children", 0, 3),
        ("children\n      if open:\n        children", 1, 2),
        ("children\n      children", 2, 2),
        ("children", 1, 5),
        ("Card():\n        children", 1, 6),
    ];
    let run = |plan| {
        let kernel = Kernel::with_monospace();
        let mut r = Runner::boot(plan, Items, kernel, Default::default(), "/").unwrap();
        let mut seen = Vec::new();
        for turn in 0..4 {
            if turn > 0 {
                press(&mut r, "f0").unwrap();
            }
            let asked = r.take_requests().len();
            r.advance_timed(f64::from(turn + 1) * 1_000.0);
            seen.push((asked, text(&r, "beats")));
        }
        seen
    };
    for (view, first, shared) in views {
        for (child, asks) in [("Ask()", true), ("Tick(beat=beat)", false)] {
            for uses in [1, 3, 8] {
                let folds: String = (0..uses)
                    .map(|i| format!("      Fold(id=\"f{i}\"):\n        {child}\n"))
                    .collect();
                let src = format!(
                    "type P = {{
  n: number,
}}
component App:
  state beats = 0
  action beat:
    beats = beats + 1
  view:
    let count = beats.toString()
    column:
      text(count, testId=\"beats\")
{folds}      Fold(id=\"p0\"):
        text(\"plain\")
      Fold(id=\"p1\"):
        text(\"plain\")
component Fold(id: string):
  slot
  state open = false
  state mode: Mode = Mode.Shut
  action turn:
    open = !open
    mode = mode == Mode.Shut ? Mode.Open : Mode.Shut
  view:
    column:
      button(id, press=turn, testId=id, appearance=\"none\")
      {view}
{REST}"
                );
                let case = format!("{child} in {view}, used {uses} times");
                let plan = contract::compile(&src).unwrap_or_else(|e| panic!("{case}: {e:?}"));
                if uses == 3 {
                    assert_eq!(plan.component_uses.len(), shared, "{case}");
                }
                let seen = run(plan);
                assert_eq!(seen, run(contract::compile_inline(&src).unwrap()), "{case}");
                let (asked, beats) = if asks {
                    (first * uses, 0)
                } else {
                    (0, first * uses)
                };
                assert_eq!(seen[0], (asked, beats.to_string()), "{case}");
            }
        }
    }
}

/// Inlining a call for what its `children` own can break a rule that the shared call
/// keeps. The page then compiles with every call shared.
#[test]
fn a_page_that_is_refused_with_calls_inlined_compiles_with_them_shared() {
    const REST: &str = "component Fold(start: bool):
  slot
  state open = start
  action turn:
    open = !open
  view:
    column:
      button(\"turn\", press=turn, appearance=\"none\")
      if open:
        children
component Panel(show: bool):
  slot
  view:
    column:
      if show:
        children
component Twice():
  slot
  view:
    column:
      children
      children
component Ask:
  resource rows = wait() as shape P[]
  view:
    text(rows.length.toString())
component Kept:
  resource rows = notes() as shape P[] else empty() keep
  view:
    text(rows.length.toString())
component Tick(beat: action()):
  action tick:
    beat()
  task refresh mount:
    every(1000, tick)
  view:
    text(\"tick\")
component Late(beat: action()):
  resource late = wait() as shape P[]
  view:
    column:
      Fold(start=late.length > 0):
        Tick(beat=beat)
component Send:
  mutation sent as shape P
  action go:
    send sent = command(\"save\")
  view:
    button(\"Send\", press=go, appearance=\"none\")
";
    let ask = "Fold(start=false):\n        Ask()";
    let plain = "text(\"last\")";
    // Eight uses let the checker leave a component unexpanded.
    for (call, uses, last, shared, asked) in [
        // Each copy of a mutation has its own answer, so this page expands.
        (ask, 8, "Twice():\n        Send()", 0, 1),
        // An arm cannot unmount a mutation while its answer is out.
        (ask, 8, "Fold(start=false):\n        Send()", 9, 9),
        // A state at the root cannot start from a view `let`.
        (ask, 8, "Fold(start=shut):\n        Ask()", 9, 10),
        // A state that a request reads cannot start from another request's answer.
        (ask, 8, "Fold(start=late.length > 0):\n        Ask()", 9, 10),
        // A request that keeps its answer cannot read the state of the arm around it.
        ("Fold(start=false):\n        Kept()", 2, plain, 2, 3),
        // A task's gate cannot read the clock, or a state that starts from an answer.
        (
            "Panel(show=performanceNow() < 5000):\n        Tick(beat=beat)",
            8,
            plain,
            8,
            1,
        ),
        (
            "Fold(start=false):\n        text(\"plain\")",
            8,
            "Late(beat=beat)",
            9,
            2,
        ),
    ] {
        let calls = format!("      {call}\n").repeat(uses);
        let src = format!(
            "source notes() as shape P[]
  url \"https://notes.example/notes\"
type P = {{
  n: number,
}}
component App:
  state beats = 0
  resource late = wait() as shape P[]
  action beat:
    beats = beats + 1
  view:
    let shut = false
    column:
{calls}      {last}
{REST}"
        );
        let case = format!("{call}, then {last}");
        let plan = contract::compile(&src).unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert_eq!(plan.component_uses.len(), shared, "{case}");
        assert_eq!(boot(&src).take_requests().len(), asked, "{case}");

        let frames = contract::ComponentTier::Frames;
        let tier = contract::compile_at_tier(&src, frames).unwrap();
        assert_eq!(tier.component_uses.len(), shared, "{case}");
        let file = contract_syntax::parse(&src).unwrap();
        let why = contract::why_json(&file, "App.beats");
        assert_eq!(why["matches"][0]["type"], "number", "{case}: {why}");
    }
}

/// `every(0, …)` is refused in an arm that a literal argument switches off, whether the
/// call around it is inlined or shared.
#[test]
fn an_invalid_interval_is_refused_in_an_arm_that_is_off() {
    // An arm cannot hold a mutation, so the second page is refused with its calls inlined.
    let tick = "  state n = 0\n  action go:\n    n = n + 1\n";
    let send = "  mutation sent as shape P\n  action go:\n    send sent = command(\"save\")\n";
    for (uses, work) in [(1, tick), (2, tick), (8, tick), (8, send)] {
        let on = "      Panel(show=true):\n        text(\"plain\")\n".repeat(uses - 1);
        let src = format!(
            "type P = {{
  n: number,
}}
component App:
  view:
    column:
{on}      Panel(show=false):
        Again()
component Panel(show: bool):
  slot
  view:
    column:
      if show:
        children
component Again:
{work}  task again mount:
    every(0, go)
  view:
    text(\"again\")
"
        );
        let id = contract::compile(&src).unwrap_err().id;
        assert_eq!(id, "lower-timer-interval", "{uses} uses, {work}");
    }
}

/// The checker and lowering can expand different calls, so a computed delay is checked on
/// the task that lowering read it from. They also reach the size limit apart.
#[test]
fn a_computed_delay_is_checked_on_its_own_task() {
    let page = |rows: &str, delay: &str, body: &str| {
        format!(
            "component App:
  state beats = 0
  action beat:
    beats = beats + 1
  view:
    column:
{rows}      Twice():
        Feed(beat=beat)
component Row(name: string = \"row\"):
  view:
    column:
{body}component Counter(start: number = 0):
  state n = start
  action up:
    n = n + 1
  view:
    button(n.toString(), press=up, appearance=\"none\")
component Twice():
  slot
  view:
    column:
      children
      children
component Feed(beat: action()):
  action tick:
    beat()
  task refresh when true:
    after({delay}, tick)
  view:
    text(\"feed\")
"
        )
    };
    let one = "      text(name)\n";
    let many = "        text(name)\n";
    // The row's `let` and the loop's binder have one name, as the checker writes them.
    let named = "      row:
        let n = 1
        text(n.toString())
      for n in [1, 2] key=n:
        Counter(start=n)
      Counter()
";
    // For its default, the checker inlines `Row`, and five calls pass the limit. Lowering
    // shares them.
    let large = "      Row()\n".repeat(5);
    for (rows, body, timers) in [
        (named, one.to_owned(), 2),
        (large.as_str(), one.to_owned(), 2),
        (
            large.as_str(),
            format!("      row:\n{}", many.repeat(100)).repeat(17),
            1,
        ),
    ] {
        let plan = contract::compile(&page(rows, "100 + 50", &body)).unwrap();
        assert_eq!(plan.timers.len(), timers);
        let zero = page(rows, "1 - 1", &body);
        for refused in [contract::compile(&zero), contract::compile_inline(&zero)] {
            assert_eq!(refused.unwrap_err().id, "lower-timer-interval");
        }
    }

    // `scrollIntoView` needs its target once for each place, so lowering inlines `Twice`,
    // which the checker shares when the rows are large.
    let row = format!("      row:\n{}", many.repeat(100)).repeat(17);
    for rows in [0, 8] {
        let rows = "      button(press=jump):\n        Row(name=\"row\")\n".repeat(rows);
        let src = |delay: &str| {
            format!(
                "component App:
  state beats = 0
  action beat:
    beats = beats + 1
  action jump:
    scrollIntoView(\"box\")
  view:
    column:
      button(\"jump\", press=jump)
{rows}      Twice():
        First(beat=beat)
      Twice():
        Second(beat=beat)
component Row(name: string):
  view:
    column:
{row}component Twice():
  slot
  view:
    column id=\"box\":
      children
      children
component First(beat: action()):
  action tick:
    beat()
  task refresh when true:
    after(100 + 50, tick)
  view:
    text(\"first\")
component Second(beat: action()):
  action tick:
    beat()
  task refresh when true:
    after({delay}, tick)
  view:
    text(\"second\")
"
            )
        };
        assert_eq!(contract::compile(&src("150 + 50")).unwrap().timers.len(), 4);
        let zero = src("1 - 1");
        let error = contract::compile(&zero).unwrap_err();
        assert_eq!(error.id, "lower-timer-interval");
        assert_eq!(error.span.line as usize, line_of(&zero, "1 - 1"));
    }

    // The plan leaves out the arm that is off, and its task.
    let off = "component App:
  state beats = 0
  action beat:
    beats = beats + 1
  view:
    column:
      Panel(show=false):
        First(beat=beat)
      Second(beat=beat)
component Panel(show: bool):
  slot
  view:
    column:
      if show:
        children
component First(beat: action()):
  action tick:
    beat()
  task refresh when true:
    after(100 + 50, tick)
  view:
    text(\"first\")
component Second(beat: action()):
  action tick:
    beat()
  task refresh when true:
    after(1 - 1, tick)
  view:
    text(\"second\")
";
    let error = contract::compile(off).unwrap_err();
    assert_eq!(error.span.line as usize, line_of(off, "1 - 1"));
}

fn line_of(src: &str, text: &str) -> usize {
    src.lines().position(|l| l.contains(text)).unwrap() + 1
}

/// Each wrapper shows its `children` in four arms, so inlining makes four times as many
/// requests for each one. Past the size limit, the wrappers stay shared.
#[test]
fn a_page_too_large_to_expand_stays_shared() {
    for (depth, shared, resources) in [(3, 0, 64), (6, 6, 1)] {
        let mut calls = String::new();
        let mut wrappers = String::new();
        for i in 0..depth {
            calls += &format!("{}Wrap{i}(k=k):\n", "  ".repeat(3 + i));
            wrappers += &format!("component Wrap{i}(k: number):\n  slot\n  view:\n    column:\n");
            for arm in 0..4 {
                wrappers += &format!("      if k == {arm}:\n        children\n");
            }
        }
        let ask = "  ".repeat(3 + depth);
        let src = format!(
            "type P = {{
  n: number,
}}
component App:
  state k = 0
  view:
    column:
{calls}{ask}Ask()
{wrappers}component Ask:
  resource rows = wait() as shape P[]
  view:
    text(rows.length.toString())
"
        );
        let plan = contract::compile(&src).unwrap();
        assert_eq!(plan.component_uses.len(), shared, "{depth} wrappers");
        assert_eq!(plan.resources.len(), resources, "{depth} wrappers");
    }
}

/// `Twice` shows its `children` two times. The `Fold` it holds expands for its own
/// child, so `Twice` expands too and each copy keeps its own state. In `Wrap`, that
/// expansion reaches a second component with state.
#[test]
fn a_component_that_shows_an_expanded_child_twice_keeps_two_states() {
    let src = r#"type P = {
  n: number,
}
component App:
  state beats = 0
  action beat:
    beats = beats + 1
  view:
    column:
      Twice():
        Fold(id="a"):
          Feed(beat=beat)
      Twice():
        Wrap(id="b"):
          Feed(beat=beat)
      text(beats.toString(), testId="beats")
component Twice():
  slot
  view:
    column:
      children
      children
component Wrap(id: string):
  slot
  view:
    column:
      Fold(id=id):
        Count():
          children
component Count():
  slot
  state n = 0
  action more:
    n = n + 1
  view:
    column:
      button("more", press=more, testId="more", appearance="none")
      text(n.toString(), testId="count")
      children
component Fold(id: string):
  slot
  state open = false
  action turn:
    open = !open
  view:
    column:
      button(id, press=turn, testId=id, appearance="none")
      if open:
        children
component Feed(beat: action()):
  resource rows = wait() as shape P[]
  action tick:
    beat()
  task refresh when true:
    after(100 + 50, tick)
  view:
    text(rows.length.toString(), testId="feed")
"#;
    for id in ["a", "b"] {
        let mut r = boot(src);
        assert!(r.take_requests().is_empty(), "every fold is closed");
        press(&mut r, id).unwrap();
        assert_eq!(texts(&r, "feed").len(), 1, "one copy of `{id}` opens");
        assert_eq!(r.take_requests().len(), 1);
        r.advance_timed(1_000.0);
        assert_eq!(text(&r, "beats"), "1");
    }
    let mut r = boot(src);
    for copy in 0..2 {
        let key = r.kernel().find_by_test_id("b")[copy];
        let view = r.kernel().node_by_key(key).unwrap().id;
        r.dispatch(view, Event::Press).unwrap();
    }
    press(&mut r, "more").unwrap();
    assert_eq!(
        texts(&r, "count"),
        ["1", "0"],
        "each copy counts for itself"
    );
}

#[test]
fn a_childs_task_needs_the_outer_arm_the_match_and_its_own_gate() {
    let src = r#"enum Mode =
  | Run(step: number)
  | Stop
component App:
  state mode: Mode = Mode.Stop
  state hide = false
  state enabled = true
  action start:
    mode = Mode.Run(4)
  action toggle:
    hide = !hide
  action pause:
    enabled = false
  view:
    column:
      if hide:
        text("hidden")
      else:
        match mode:
          Run(step):
            Clock(active=enabled, step=10)
          Stop:
            text("off")
component Clock(active: bool, step: number):
  state n = 0
  action tick:
    n = n + step
  task refresh when active:
    every(1000, tick)
  view:
    text(n.toString(), testId="n")
"#;
    let mut r = boot(src);
    assert_eq!(r.timer_due_ms(), None);
    r.act("start", vec![]).unwrap();
    r.advance_timed(1_000.0);
    assert_eq!(text(&r, "n"), "10");
    r.act("toggle", vec![]).unwrap();
    assert_eq!(r.timer_due_ms(), None);
    r.act("toggle", vec![]).unwrap();
    assert_eq!(r.timer_due_ms(), Some(2_000.0));
    r.act("pause", vec![]).unwrap();
    assert_eq!(r.timer_due_ms(), None);
    assert_eq!(text(&r, "n"), "10");

    let err = contract::compile(&src.replace("step=10", "step=step")).unwrap_err();
    assert_eq!(err.id, "syntax-child-request-state", "{err}");
    assert!(err.message.contains("reads `step`"), "{err}");
}

#[test]
fn a_childs_task_and_resource_share_its_root_state() {
    let src = r#"type P = {
  n: number,
}
component App:
  view:
    column:
      if true:
        Clock()
component Clock:
  state n = 0
  resource rows = items() when n > 0 as shape P[]
  action tick:
    n = n + 1
  task refresh mount:
    every(1000, tick)
  view:
    text(rows.length.toString(), testId="size")
"#;
    let mut r = boot(src);
    assert_eq!(text(&r, "size"), "0");
    r.advance_timed(1_000.0);
    assert_eq!(text(&r, "size"), "2");

    let ordinary = src.replace("  task refresh mount:\n    every(1000, tick)\n", "");
    let err = contract::compile(&ordinary).unwrap_err();
    assert_eq!(err.id, "syntax-child-request-state", "{err}");
}

#[test]
fn a_childs_task_cannot_use_an_enclosing_arms_state() {
    let src = r#"component App:
  view:
    column:
      if true:
        Outer()
component Outer:
  state s = 10
  view:
    Clock(step=s)
component Clock(step: number):
  state n = 0
  action tick:
    n = n + 1
  task refresh mount:
    every(1000, tick)
  view:
    text(n.toString())
"#;
    for (from, to) in [
        ("n + 1", "n + step"),
        ("mount", "when step > 0"),
        ("mount", "key=step"),
        ("mount:\n    every(1000", "when true:\n    after(step"),
        ("state n = 0", "state n = step"),
    ] {
        let err = contract::compile(&src.replace(from, to)).err().expect(to);
        assert_eq!(err.id, "syntax-child-request-state", "{to}: {err}");
        assert!(err.message.contains("`s`"), "{to}: {err}");
    }
}

#[test]
fn a_childs_task_checks_reads_and_writes_through_action_props() {
    let src = r#"component App:
  view:
    column:
      if true:
        Outer()
component Outer:
  state count = 0
  action bump:
    count = 1
  view:
    column:
      text(count.toString(), testId="count")
      Clock(onTick=bump)
component Clock(onTick: action):
  action tick:
    onTick()
  task refresh mount:
    every(1000, tick)
  view:
    text("clock")
"#;
    for body in ["count = 1", "let old = count"] {
        let err = contract::compile(&src.replace("count = 1", body))
            .err()
            .expect("the timer cannot reach count in the outer arm");
        assert_eq!(err.id, "syntax-child-request-state", "{err}");
        assert!(err.message.contains("`count`"), "{err}");
    }
    let valid = src
        .replace("if true:\n        Outer()", "Outer()")
        .replace("Clock(onTick=bump)", "if true:\n        Clock(onTick=bump)");
    let mut r = boot(&valid);
    r.advance_timed(1_000.0);
    assert_eq!(text(&r, "count"), "1");
}

#[test]
fn a_childs_task_keeps_its_schedule_literals() {
    let source = r#"component App:
  view:
    Clock(idle=5)
component Clock(idle: number):
  state n = 0
  action tick:
    n = n + 1
  task refresh mount:
    after(500, tick, wait=idle)
  view:
    text(n.toString())
"#;
    contract::compile(source).unwrap();
    for (schedule, id) in [
        ("after(500, tick, tolerance=idle)", "lower-timer-wait"),
        ("every(idle, tick)", "lower-timer-literal"),
        ("after(idle, tick)", "lower-timer-computed"),
    ] {
        let invalid = source.replace("after(500, tick, wait=idle)", schedule);
        let error = contract::compile(&invalid).expect_err(schedule);
        assert_eq!(error.id, id, "{error}");
    }
}

#[test]
fn a_childs_task_reads_the_gate_key_delay_and_live_props_of_its_use() {
    let mut r = boot(
        r#"component App:
  state amount = 3
  action tick:
    amount = 9
  view:
    Clock(step=amount)
component Clock(step: number):
  state delay = 100
  state n = 0
  action tick:
    n = n + step
  action restart:
    delay = delay + 100
  task refresh when n == 0 key=delay:
    after(delay, tick)
  view:
    text(n.toString(), testId="clock", press=restart, role="button")
"#,
    );
    r.advance_timed(50.0);
    press(&mut r, "clock").unwrap();
    r.act("tick", vec![]).unwrap();
    assert_eq!(r.timer_due_ms(), Some(250.0));
    r.advance_timed(250.0);
    assert_eq!(text(&r, "clock"), "9");
    press(&mut r, "clock").unwrap();
    assert_eq!(r.timer_due_ms(), None);
}

#[test]
fn a_childs_task_cannot_run_outside_its_owner() {
    for site in [
        "component App\n  view\n    for row in [1, 2] key=row\n      Clock()",
        "component App\n  view\n    match some(1)\n      case some(n)\n        Clock()\n      case none\n        text \"none\"",
        "component App\n  view\n    main navigationKey=\"tabs\"\n      column role=\"tabpanel\"\n        Clock()",
        "routes nav\n  home \"/\" Clock\ncomponent App\n  view\n    main\n      outlet",
    ] {
        let src = format!("{site}\ncomponent Clock\n  state n = 0\n  action tick\n    n = n + 1\n  task refresh mount\n    every(1000, tick)\n  view\n    text n.toString()\n");
        let err = contract::compile(&src).unwrap_err();
        assert_eq!(err.id, "syntax-child-request-place", "{site}: {err}");
    }
}
