//! LLP 1035.005.000 D3 / LLP 1249: records built in expressions,
//! `Shape(field=…)` and postfix `base with { field: … }`, lowered to the plan's
//! `Record` and proven on the runner over `contract/corpus/records.contract`.

use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Event, Runner};
use exact_kernel_style::PropId;
use exact_plan::{Opcode, Plan, Value};
use std::path::Path;

/// Answers `echo(x)` with `x`: a record passed as a source's argument
/// arrives as the record it was built as. `numbers()` is `[1, 2, 3]`.
struct Echo;

impl DataSource for Echo {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        match (source, args) {
            ("echo", [x]) => Ok(x.clone()),
            ("numbers", []) => Ok(Value::list(
                (1..=3).map(|n| Value::Number(n.into())).collect(),
            )),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
}

fn corpus(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn text(r: &Runner<Echo>, id: &str) -> String {
    let k = r.kernel();
    let key = k.find_by_test_id(id)[0];
    k.node_by_key(key)
        .unwrap()
        .props
        .str(PropId::Text)
        .unwrap()
        .to_string()
}

fn press(r: &mut Runner<Echo>, id: &str) {
    let key = r.kernel().find_by_test_id(id)[0];
    let view = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(view, Event::Press).unwrap();
}

/// How many of `op` the named action's body holds.
fn ops(plan: &Plan, action: &str, op: Opcode) -> usize {
    let a = plan
        .actions
        .iter()
        .find(|a| plan.str(a.name) == action)
        .unwrap();
    crate::exact_runner::vm::instructions(plan.code(a.body))
        .map(Result::unwrap)
        .filter(|i| i.op == op)
        .count()
}

#[test]
fn a_record_is_built_and_copied_wherever_an_expression_goes() {
    let plan = contract::compile(&corpus("records.contract")).unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    // A copy binds its base once and builds one record.
    assert_eq!(ops(&plan, "retitle", Opcode::Record), 1);
    assert_eq!(ops(&plan, "retitle", Opcode::BindLocal), 1);
    assert_eq!(ops(&plan, "retitle", Opcode::DropLocal), 1);
    let mut r = Runner::boot(
        plan,
        Echo,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // A state initializer, derives, the view, and a source's argument.
    assert_eq!(text(&r, "title"), "Groceries");
    assert_eq!(text(&r, "body"), "eggs");
    assert_eq!(text(&r, "pinned"), "loose");
    assert_eq!(text(&r, "dirty"), "clean");
    assert_eq!(text(&r, "note"), "n1 Groceries eggs.");
    assert_eq!(text(&r, "preview"), "preview");
    assert_eq!(text(&r, "echoed"), "Groceries pinned");
    // An action copies with one field replaced; equality is structural.
    press(&mut r, "retitle");
    assert_eq!(text(&r, "title"), "Errands");
    assert_eq!(text(&r, "body"), "eggs");
    assert_eq!(text(&r, "dirty"), "dirty");
    press(&mut r, "pin");
    assert_eq!(text(&r, "pinned"), "pinned");
    assert_eq!(text(&r, "title"), "Errands");
    // A `fn` body and a handler's argument build one.
    press(&mut r, "blank");
    assert_eq!(text(&r, "title"), "Fresh");
    assert_eq!(text(&r, "body"), "");
    assert_eq!(text(&r, "pinned"), "loose");
    press(&mut r, "inline");
    assert_eq!(text(&r, "title"), "Inline");
    assert_eq!(text(&r, "pinned"), "pinned");
    assert_eq!(
        r.derive("fields"),
        Some(&Value::record(vec![
            Value::str("Inline"),
            Value::str("b"),
            Value::Bool(true)
        ]))
    );
    // Saved, the draft equals what was loaded; the source asks again.
    press(&mut r, "save");
    assert_eq!(text(&r, "dirty"), "clean");
    assert_eq!(text(&r, "echoed"), "Inline pinned");
    press(&mut r, "retitle");
    press(&mut r, "retitle");
    assert_eq!(text(&r, "dirty"), "dirty");
    // The same fields, built again, compare equal.
    press(&mut r, "inline");
    assert_eq!(text(&r, "dirty"), "clean");
    press(&mut r, "discard");
    assert_eq!(text(&r, "title"), "Inline");
}

#[test]
fn record_defaults_reach_let_values_and_template_expressions() {
    let source = r#"type Note = { title: string, count: number = 3 }
fn count() -> number:
  let item = Note(title="first")
  item.count
component App:
  view:
    text `${count()} ${Note(title="next").count} ${Note(title="last", count=0).count}` testId="counts"
"#;
    assert_eq!(text(&boot(source), "counts"), "3 3 0");
}

const SHAPES: &str = "type F = {\n  a: string,\n  b: number,\n  c: bool,\n}\ncomponent App:\n  state f = F(a=\"q\", b=1, c=true)\n  state s = \"x\"\n";

fn refused(derive: &str) -> contract::CompileError {
    let src = format!("{SHAPES}  derive d = {derive}\n  view\n    text \"a\"\n");
    contract::compile(&src).unwrap_err()
}

#[test]
fn a_record_names_every_field_once_and_nothing_else() {
    let e = refused("F(a=\"x\")");
    assert_eq!(e.id, "type-record-missing", "{e}");
    assert!(e.message.contains("`b`, `c` are missing"), "{e}");
    assert!(e.message.contains("no declared default"), "{e}");
    assert_eq!((e.span.line, e.span.col), (9, 14));
    let e = refused("F(a=\"x\", b=1, c=true, d=2)");
    assert_eq!(e.id, "type-record-unknown-field", "{e}");
    assert!(
        e.message
            .contains("`F` has no field `d`; its fields are a, b, c"),
        "{e}"
    );
    assert_eq!((e.span.line, e.span.col), (9, 36));
    let e = refused("F(a=\"x\", b=1, a=\"y\", c=true)");
    assert_eq!(e.id, "type-record-duplicate", "{e}");
    assert_eq!((e.span.line, e.span.col), (9, 28));
    let e = refused("F(a=1, b=1, c=true)");
    assert_eq!(e.id, "type-argument", "{e}");
    assert!(
        e.message
            .contains("field `a` of `F` is `string`, given `number`"),
        "{e}"
    );
}

#[test]
fn a_copy_updates_a_record_with_postfix_with_and_retires_legacy_form() {
    for derive in ["F(a=\"x\", f)", "F(f, f, a=\"x\")"] {
        let e = refused(derive);
        assert!(
            matches!(
                e.id.as_str(),
                "type-record-base" | "type-legacy-record-copy"
            ),
            "{derive}: {e}"
        );
    }
    for derive in ["F(f)", "F(f, a=\"x\")"] {
        let e = refused(derive);
        assert_eq!(e.id, "type-legacy-record-copy", "{derive}: {e}");
        assert!(e.message.contains("base with { field: value"), "{e}");
    }
    let e = refused("s with { a: \"x\" }");
    assert_eq!(e.id, "type-record-base", "{e}");
    assert!(
        e.message.contains("updates a record value, given `string`"),
        "{e}"
    );
    // Updating every field in postfix `with { ... }` compiles cleanly.
    let derive = "f with { a: \"x\", b: 2, c: false }";
    let src = format!("{SHAPES}  derive d = {derive}\n  view\n    text d.a\n");
    contract::compile(&src).unwrap_or_else(|e| panic!("{derive}: {e}"));
}

#[test]
fn only_a_declared_shape_is_built_and_a_fn_may_not_take_its_name() {
    // The compiler's own shapes are not built by hand.
    let e = contract::compile(
        "component App\n  action go\n    let g = Geometry(x=0, y=0, width=0, height=0, provisional=false, unavailable=false)\n  view\n    text \"a\"\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-unknown-function", "{e}");
    let e = contract::compile(
        "type F = {\n  a: string,\n}\nfn F(a: string) -> string = a\ncomponent App:\n  view:\n    text \"a\"\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-fn-shape-name", "{e}");
}

fn boot(src: &str) -> Runner<Echo> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let plan = Plan::decode(&plan.encode()).unwrap();
    Runner::boot(
        plan,
        Echo,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn points(xs: &[f64]) -> Value {
    Value::list(
        xs.iter()
            .map(|&x| Value::record(vec![Value::Number(x)]))
            .collect(),
    )
}

/// A callback returns a value, and a record is one: built and copied in
/// `map` and `filter` callbacks, unlike a component's name (the JSX habit,
/// still refused).
#[test]
fn a_record_is_built_and_copied_inside_list_callbacks() {
    let src = "type F = {\n  x: number,\n}\ncomponent App:\n  resource nums = numbers() as shape number[]\n  state offset = 0\n  derive fs = nums.map(n => F(x=n + offset))\n  derive gs = fs.map(f => f with { x: f.x + 1 })\n  derive at = nums.map((n, i) => F(x=n * 10 + i))\n  derive kept = gs.filter(g => g != F(x=3))\n  derive copied = fs.filter(f => (f with { x: f.x * 2 }) == F(x=4))\n  action add:\n    offset = offset + 10\n  view:\n    column:\n      text gs.length.toString() testId=\"count\"\n      text kept.map(k => k.x.toString()).join(\",\") testId=\"kept\"\n      button press=add testId=\"add\":\n        text \"add\"\n";
    let mut r = boot(src);
    assert_eq!(r.derive("fs"), Some(&points(&[1.0, 2.0, 3.0])));
    assert_eq!(r.derive("gs"), Some(&points(&[2.0, 3.0, 4.0])));
    assert_eq!(r.derive("at"), Some(&points(&[10.0, 21.0, 32.0])));
    assert_eq!(r.derive("kept"), Some(&points(&[2.0, 4.0])));
    assert_eq!(r.derive("copied"), Some(&points(&[2.0])));
    assert_eq!(text(&r, "count"), "3");
    assert_eq!(text(&r, "kept"), "2,4");
    // The callbacks run again over what changed.
    press(&mut r, "add");
    assert_eq!(r.derive("gs"), Some(&points(&[12.0, 13.0, 14.0])));
    assert_eq!(r.derive("copied"), Some(&points(&[])));
    assert_eq!(text(&r, "kept"), "12,13,14");
    // A component's name in a callback is still the JSX habit.
    let e = contract::compile(
        "component App\n  resource nums = numbers() as shape number[]\n  derive rs = nums.map(n => Row(x=n))\n  view\n    text \"a\"\ncomponent Row\n  props\n    x: number\n  view\n    text \"r\"\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-callback-view", "{e}");
    // A `filter` callback that builds a record says it returns a bool.
    let e = contract::compile(
        "type F = {\n  x: number,\n}\ncomponent App:\n  resource nums = numbers() as shape number[]\n  derive fs = nums.map(n => F(x=n)).filter(f => f with { x: 2 })\n  view:\n    text \"a\"\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-argument", "{e}");
    assert!(e.message.contains("returns a bool, not `F`"), "{e}");
}

/// Expanding a use never renames a record constructor's head: a child's
/// state, a child's prop (passed a parent's variable), or a binder spelled
/// like a declared shape leaves `F(…)` building `F` (LLP 1035.005.000 D3).
#[test]
fn expansion_keeps_a_record_constructors_head() {
    const SHAPE: &str = "type F = {\n  x: number,\n}\n";
    // A child's `state F` beside a `state f = F(x=1)`.
    let src = format!(
        "{SHAPE}component App\n  view\n    Child()\ncomponent Child\n  state F = 7\n  state f = F(x=1)\n  action bump\n    f = f with {{ x: f.x + F }}\n  view\n    button press=bump testId=\"bump\"\n      text `${{f.x}} ${{F}}` testId=\"state\"\n"
    );
    let mut r = boot(&src);
    assert_eq!(text(&r, "state"), "1 7");
    press(&mut r, "bump");
    assert_eq!(text(&r, "state"), "8 7");
    // A child's prop `F`, passed the parent's `p`.
    let src = format!(
        "{SHAPE}component App\n  state p = 5\n  view\n    Child(F=p)\ncomponent Child\n  props\n    F: number\n  derive made = F(x=F + 1)\n  view\n    text `${{made.x}} ${{F(x=F * 2).x}}` testId=\"prop\"\n"
    );
    let r = boot(&src);
    assert_eq!(text(&r, "prop"), "6 10");
    // Binders spelled `F`: a view's `for`, a callback's parameter and a
    // `match` arm, in a child whose prop's value builds an `F` (so each
    // expression binder is renamed apart from it).
    let src = format!(
        "{SHAPE}component App\n  resource nums = numbers() as shape number[]\n  view\n    Child(v=F(x=2), vs=nums.map(n => F(x=n)))\ncomponent Child\n  props\n    v: F\n    vs: F[]\n  derive d = match some(v) {{ case some(F) => F with {{ x: F.x + 1 }}, case none => v }}\n  derive m = vs.map(F => F with {{ x: F.x * v.x }})\n  view\n    column\n      text `${{d.x}} ${{m.map(q => q.x.toString()).join(\",\")}}` testId=\"binders\"\n      for F in vs key=F.x\n        text (F with {{ x: F.x + 40 }}).x.toString() testId=`each-${{F.x}}`\n      text (match some(v) {{ case some(F) => (F with {{ x: F.x + 50 }}).x, case none => 0 }}).toString() testId=\"arm\"\n"
    );
    let r = boot(&src);
    assert_eq!(text(&r, "binders"), "3 2,4,6");
    assert_eq!(text(&r, "each-1"), "41");
    assert_eq!(text(&r, "each-3"), "43");
    assert_eq!(text(&r, "arm"), "52");
}

#[test]
fn field_defaults_leave_a_file_function_call_intact() {
    let source = r#"type Pick = { n: number = 7 }
fn Pick() -> number = 1
component App:
  derive value = Pick()
  view:
    text value.toString()
"#;
    let file = contract_syntax::parse(source).unwrap();
    let call = &file.components[0].derives[0].expr;
    assert!(
        matches!(call, contract_syntax::Expr::Call(name, args, _) if name == "Pick" && args.is_empty()),
        "{call:?}"
    );
    assert_eq!(
        contract::compile(source).unwrap_err().id,
        "type-fn-shape-name"
    );
}

#[test]
fn field_defaults_leave_a_local_action_call_intact() {
    let mut runner = boot(
        r#"type Pick = { n: number = 7 }
component App:
  state n = 0
  action Pick:
    n = n + 1
  view:
    button press=Pick() testId="pick":
      text n.toString() testId="result"
"#,
    );
    press(&mut runner, "pick");
    assert_eq!(text(&runner, "result"), "1");
}

#[test]
fn field_defaults_leave_an_action_prop_call_intact() {
    let mut runner = boot(
        r#"type Pick = { n: number = 7 }
component App:
  state n = Pick().n
  action bump:
    n = n + 1
  view:
    Child(Pick=bump, value=n)
component Child:
  props:
    Pick: action
    value: number
  view:
    button press=Pick() testId="pick":
      text value.toString() testId="result"
"#,
    );
    press(&mut runner, "pick");
    assert_eq!(text(&runner, "result"), "8");
}

#[test]
fn field_defaults_leave_a_let_bound_call_intact() {
    let source = r#"type Pick = { n: number = 7 }
fn read() -> number:
  let Pick = 1
  Pick().n
component App:
  view:
    text read().toString()
"#;
    assert_eq!(
        contract::compile(source).unwrap_err().id,
        "type-unknown-function"
    );
}

#[test]
fn field_defaults_settle_omitted_constructor_arguments() {
    let app = r#"type Row = { pin: bool = true, seen: bool? = false, title: string = "x", count: number? = -12.50 }
assert Row().pin
component App:
  derive row = Row()
  derive explicit = Row(pin=false, seen=none)
  view:
    text "row"
"#;
    let runner = boot(app);
    assert_eq!(
        runner.derive("explicit"),
        Some(&Value::record(vec![
            Value::Bool(false),
            Value::NONE,
            Value::str("x"),
            Value::some(Value::Number(-12.5)),
        ]))
    );
    assert_eq!(
        runner.derive("row"),
        Some(&Value::record(vec![
            Value::Bool(true),
            Value::some(Value::Bool(false)),
            Value::str("x"),
            Value::some(Value::Number(-12.5)),
        ]))
    );
}

#[test]
fn field_defaults_reach_nested_calls_sources_and_handlers() {
    let source = r#"type Row = { n: number = 7 }
type Box = { rows: Row[] }
fn start() -> Box = Box(rows=[Row()])
component App:
  state n = Row().n
  resource echoed = echo(Row()) as shape Row
  derive rows = start().rows.map(r => Row())
  action replace(next: Row):
    n = next.n + Row().n
  view:
    column:
      text `${n} ${echoed.n} ${rows.map(r => r.n.toString()).join(",")} ${(Row(n=0) with { n: Row().n }).n}` testId="result"
      button press=replace(Row()) testId="press":
        text "replace"
"#;
    let mut runner = boot(source);
    assert_eq!(text(&runner, "result"), "7 7 7 7");
    press(&mut runner, "press");
    assert_eq!(text(&runner, "result"), "14 7 7 7");
}

#[test]
fn field_defaults_are_checked_at_the_literal_even_on_unused_shapes() {
    for (ty, value, reason) in [
        ("bool", "true && false", "literal"),
        ("bool", "missing", "literal"),
        ("bool", "1", "bool"),
        ("number", "1 + 2", "literal"),
        ("number", "false", "number"),
        ("string", "`hi`", "literal"),
        ("string", "42", "string"),
        ("number?", "none", "later"),
        ("number[4]", "[]", "later"),
        ("bool?", "none", "later"),
        ("bool[]", "[]", "later"),
        ("bool[]?", "[]", "later"),
        ("bool[]", "[true]", "literal"),
        ("number", "1e400", "too large"),
    ] {
        let prefix = format!("type Row = {{ x: {ty} = ");
        let source = format!("{prefix}{value} }}\ncomponent App:\n  view:\n    text \"ok\"\n");
        let error = contract::compile(&source).unwrap_err();
        assert_eq!(
            (error.span.line, error.span.col),
            (1, prefix.len() as u32 + 1),
            "{error}"
        );
        assert!(error.message.contains(reason), "{source}: {error}");
    }
}

#[test]
fn field_defaults_check_unused_refinements() {
    for (ty, value) in [
        ("number where 0..10", "99"),
        ("string where !isEmpty", "\"\""),
    ] {
        let prefix = format!("type Row = {{ x: {ty} = ");
        let source = format!("{prefix}{value} }}\ncomponent App:\n  view:\n    text \"ok\"\n");
        let err = contract::compile(&source).err().expect("invalid default");
        assert_eq!(err.id, "type-refinement-violated", "{err}");
        assert_eq!(err.span.col, prefix.len() as u32 + 1);
    }
}

#[test]
fn field_defaults_reach_route_chrome_after_inlining() {
    let source = r#"type Row = { label: string = "Inbox" }
routes nav:
  home "/" Home
component App:
  view:
    column:
      outlet(nav)
component Home:
  chrome:
    title = Row().label
  view:
    column:
      text "Mail"
    text "More"
"#;
    let explicit = source.replace("Row()", "Row(label=\"Inbox\")");
    let expected = contract::compile(&explicit).unwrap();
    assert_eq!(
        contract::compile(source).unwrap().encode(),
        expected.encode()
    );
}
