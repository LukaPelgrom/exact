//! `x?.field` is an option once, whether the field is one or not (LLP 1218.000 D2):
//! an optional field is the read's result, and the next `?.` reads through it.

use crate::exact_runner::{DataError, DataSource, Kernel, Runner, Value};
use exact_kernel_style::PropId;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

const TYPES: &str = r#"
enum Kind = "plain" | "bold"
type Leaf = { v: string, tag: string?, kind: Kind? }
type Mid = { leaf: Leaf?, must: Leaf }
type Top = { id: string, mid: Mid?, t: string?, kind: Kind?, few: string[3]? }
fn leaf(v: string, tag: string?) -> Leaf = Leaf(v=v, tag=tag, kind=none)
"#;

fn run(source: &str) -> Runner<NoData> {
    let plan = contract::compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"));
    let plan = contract::bake(plan, NoData).unwrap();
    Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn text(r: &Runner<NoData>, id: &str) -> String {
    let k = r.kernel();
    let node = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
    node.props.str(PropId::Text).unwrap().to_string()
}

#[test]
fn a_chain_is_none_where_any_optional_read_is() {
    let source = format!(
        r#"{TYPES}
component App:
  state top: Top? = none
  derive rows = match top {{ case some(x) => [x], case none => [] }}
  action bare:
    top = some(Top(id="a", mid=none, t=none, kind=none, few=none))
  action hollow:
    top = some(Top(id="a", mid=some(Mid(leaf=none, must=leaf("m", none))), t=none, kind=none, few=none))
  action full:
    top = some(Top(id="a", mid=some(Mid(leaf=some(leaf("deep", some("tag"))), must=leaf("m", some("mt")))), t=some("x"), kind=none, few=none))
  view:
    column:
      text (top?.t ?? "n") testId="field"
      text (top?.mid?.leaf?.v ?? "n") testId="value"
      text (top?.mid?.leaf?.tag ?? "n") testId="last"
      text (top?.mid?.must?.v ?? "n") testId="required"
      text (top?.mid?.must?.tag ?? "n") testId="after-required"
      text (rows.find(r => r.id == "a")?.t ?? "n") testId="found"
      text `${{(top?.mid?.leaf).isSome()}}` testId="held"
      match top?.mid?.leaf:
        case some(l):
          text l.v testId="matched"
        case none:
          text "n" testId="matched"
"#
    );
    let mut r = run(&source);
    let ids = [
        "field",
        "value",
        "last",
        "required",
        "after-required",
        "found",
        "held",
        "matched",
    ];
    let shown = |r: &Runner<NoData>| ids.map(|id| text(r, id)).join(" ");
    assert_eq!(shown(&r), "n n n n n n false n");
    r.act("bare", vec![]).unwrap();
    assert_eq!(shown(&r), "n n n n n n false n");
    r.act("hollow", vec![]).unwrap();
    assert_eq!(shown(&r), "n n n m n n false n");
    r.act("full", vec![]).unwrap();
    assert_eq!(shown(&r), "x deep tag m mt x true deep");
}

/// Test each optional receiver once, including before a run of required fields.
#[test]
fn a_chain_compiles_to_its_match() {
    let plan = |read: &str| {
        let source = format!(
            r#"{TYPES}
component App:
  state top: Top? = none
  state mid: Mid? = none
  action set(t: Top, m: Mid):
    top = some(t)
    mid = some(m)
  derive read = {read}
  view:
    text `${{read.isSome()}}`
"#
        );
        contract::compile(&source)
            .unwrap_or_else(|e| panic!("{read}: {e}"))
            .encode()
    };
    for (chain, written) in [
        (
            "top?.t",
            "match top { case some(a) => a.t, case none => none }",
        ),
        (
            "top?.mid?.must",
            "match top { case some(a) => match a.mid { case some(b) => some(b.must), case none => none }, case none => none }",
        ),
        (
            "top?.mid?.leaf",
            "match top { case some(a) => match a.mid { case some(b) => b.leaf, case none => none }, case none => none }",
        ),
        (
            "top?.mid?.must?.v",
            "match top { case some(a) => match a.mid { case some(b) => some(b.must.v), case none => none }, case none => none }",
        ),
        (
            "top?.mid?.must?.tag",
            "match top { case some(a) => match a.mid { case some(b) => b.must.tag, case none => none }, case none => none }",
        ),
        (
            "top?.mid?.leaf?.v",
            "match top { case some(a) => match a.mid { case some(b) => match b.leaf { case some(c) => some(c.v), case none => none }, case none => none }, case none => none }",
        ),
        (
            "mid?.must?.v",
            "match mid { case some(a) => some(a.must.v), case none => none }",
        ),
    ] {
        assert_eq!(plan(chain), plan(written), "{chain}");
    }
}

/// A child's body, a `fn` and a derive read from two places are copied with
/// their binders renamed.
#[test]
fn a_chain_reads_the_same_where_it_is_inlined() {
    let source = format!(
        r#"{TYPES}
fn tagOf(m: Mid?) -> string = m?.leaf?.tag ?? "n"
component App:
  state top: Top? = some(Top(id="a", mid=some(Mid(leaf=some(leaf("deep", some("tag"))), must=leaf("m", none))), t=some("x"), kind=some("bold"), few=some(["f"])))
  state kind: Kind? = none
  derive mid = top?.mid
  state few: string[3]? = none
  action clear:
    kind = top?.kind
    few = top?.few
    top = none
  view:
    column:
      Row(top=top, other=mid?.leaf?.v)
      text tagOf(mid) testId="fn"
      text (kind ?? "plain") testId="kind"
      text ((few ?? []).join("")) testId="few"
component Row(top: Top?, other: string?):
  derive leaf = top?.mid?.leaf
  view:
    column:
      text (leaf?.v ?? "n") testId="one"
      text (leaf?.tag ?? (other ?? "n")) testId="two"
"#
    );
    let mut r = run(&source);
    let shown = |r: &Runner<NoData>| {
        ["one", "two", "fn", "kind", "few"]
            .map(|id| text(r, id))
            .join(" ")
    };
    assert_eq!(shown(&r), "deep tag tag plain ");
    r.act("clear", vec![]).unwrap();
    assert_eq!(shown(&r), "n n n bold f");
}

#[test]
fn the_lean_embedding_matches_an_optional_field() {
    let source = format!(
        r#"{TYPES}
component App:
  state top: Top? = none
  derive one = top?.t
  derive two = top?.mid?.must
  derive three = top?.mid?.must?.v
  view:
    text (one ?? "n")
"#
    );
    let lean = contract::lean::lean(&source, "OptionalChain").unwrap();
    for part in [
        r#"(.matchOpt (.var "top") "__opt$0" (.member (.var "__opt$0") "t") .none)"#,
        r#"(.matchOpt (.member (.var "__opt$1") "mid") "__opt$" (.some (.member (.var "__opt$") "must")) .none)"#,
        r#"(.matchOpt (.member (.var "__opt$2") "mid") "__opt$" (.some (.member (.member (.var "__opt$") "must") "v")) .none)"#,
    ] {
        assert!(lean.contains(part), "{part}\n{lean}");
    }
}

/// `?.` reads fields: what a method's name or `length` after it means is the
/// `match` that calls it, and following that text compiles.
#[test]
fn a_call_after_an_optional_read_names_the_match_to_write() {
    let check = |read: &str| {
        contract::compile(&format!(
            "component App:\n  state s: string? = some(\"a\")\n  state xs: string[3]? = some([\"a\"])\n  derive r = {read}\n  view:\n    text `${{r.isSome()}}`\n"
        ))
    };
    let (call, field) = ("syntax-refused-idiom", "type-not-a-record");
    let is_a = r#"x => x == "a""#;
    for (value, name, args, id, fix) in [
        ("s", "toUpperCase", Some(""), call, "some(v.toUpperCase(…))"),
        ("s", "length", None, field, "some(v.length)"),
        ("s", "toUpperCase", None, field, "some(v.toUpperCase(…))"),
        ("s", "contains", Some(r#""a""#), call, "some(v.includes(…))"),
        (
            "s",
            "replace",
            Some(r#""a", "b""#),
            call,
            "some(v.replaceAll(…))",
        ),
        ("s", "substring", Some("0, 1"), call, "some(v.slice(…))"),
        ("xs", "sortBy", Some("x => x"), call, "some(sortBy(v, …))"),
        ("xs", "at", Some("0"), call, "v.at(…)"),
        ("xs", "find", Some(is_a), call, "v.find(…)"),
        ("xs", "some", Some(is_a), call, "some(v.some(…))"),
        ("xs", "append", Some(r#""b""#), call, "some(v.append(…))"),
    ] {
        let read = match args {
            Some(args) => format!("{value}?.{name}({args})"),
            None => format!("{value}?.{name}"),
        };
        let e = check(&read).unwrap_err();
        assert_eq!(e.id, id, "{read}: {e}");
        let written = format!("match x {{ case some(v) => {fix}, case none => none }}");
        assert!(e.to_string().contains(&written), "{read}: {e}");
        let followed = written
            .replace("match x", &format!("match {value}"))
            .replace('…', args.unwrap_or_default());
        check(&followed).unwrap_or_else(|e| panic!("{followed}: {e}"));
    }
    let e = check("s?.isSome()").unwrap_err();
    assert!(e.to_string().ends_with("write `x.isSome()`"), "{e}");
    let e = check("s?.zork").unwrap_err();
    assert!(!e.to_string().contains("match x"), "{e}");
}

#[test]
fn a_method_rename_cannot_repair_an_optional_call() {
    for read in [
        r#"s?.contains("a")"#,
        r#"s?.replace("a", "b")"#,
        "s?.substring(0, 1)",
        r#"".replace(" + (s?.replace("a", "b") ?? "")"#,
        "s?.substring(Math.floor(0), 1)",
    ] {
        let source = format!(
            "component App:\n  state s: string? = none\n  derive r = {read}\n  view:\n    text \"a\"\n"
        );
        let error = contract::compile(&source).unwrap_err();
        assert_eq!(error.id, "syntax-refused-idiom", "{read}: {error}");
        let fixes = contract::edits::fixes_for_error(&error, "app.contract", &source);
        assert!(fixes.is_empty(), "{read}: {fixes:?}");
    }
}

/// Rename and find-references follow each step to the shape it reads.
#[test]
fn each_read_of_a_chain_names_its_shapes_field() {
    let dir = std::env::temp_dir().join(format!("exact-optional-chain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("app.contract");
    let source = "type Leaf = { v: string }\ntype Top = { leaf: Leaf? }\ncomponent App:\n  state top: Top? = none\n  view:\n    text (top?.leaf?.v ?? \"n\")\n";
    std::fs::write(&path, source).unwrap();
    let json = contract::symbols_json(&path, None).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let graph: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(
        graph["definitions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["kind"] != "local"),
        "{graph}"
    );
    for (name, owner) in [("leaf", "Top"), ("v", "Leaf")] {
        let read = graph["references"].as_array().unwrap().iter();
        let read: Vec<_> = read
            .filter(|r| r["name"] == name && r["line"] == 6)
            .collect();
        assert_eq!(read.len(), 1, "{name}: {graph}");
        let field = &graph["definitions"][read[0]["to"].as_u64().unwrap() as usize];
        assert_eq!(field["owner"], owner);
    }
}

#[test]
fn an_authored_name_cannot_turn_some_or_dot_into_an_optional_read() {
    for (read, id) in [
        ("__opt_0.t", "type-not-a-record"),
        ("some(__opt_0)", "type-option-option"),
        ("some(__opt_0?.t)", "type-option-option"),
        (
            "match __opt_0 { case some(__opt_1) => some(__opt_1.t), case none => none }",
            "type-option-option",
        ),
    ] {
        let source = format!(
            "{TYPES}component App:\n  state __opt_0: Top? = none\n  derive copy = {read}\n  view:\n    text `${{copy.isSome()}}`\n"
        );
        let error = contract::compile(&source)
            .err()
            .unwrap_or_else(|| panic!("{read} compiled"));
        assert_eq!(error.id, id, "{read} gave {error}");
    }
}

#[test]
fn a_fragment_cannot_mix_required_and_optional_reads_at_one_site() {
    for (ty, read) in [("string", "x?.a"), ("Mid", "x?.a?.t")] {
        for (first, second) in [("opt", "req"), ("req", "opt")] {
            let source = format!(
                r#"type Mid = {{ t: string }}
type Optional = {{ a: {ty}? }}
type Required = {{ a: {ty} }}
component App:
  state opt: Optional? = none
  state req: Required? = none
  fragment show(x):
    text ({read} ?? "n")
  view:
    column:
      show(x={first})
      show(x={second})
"#
            );
            let error = contract::compile(&source)
                .err()
                .unwrap_or_else(|| panic!("compiled {source}"));
            assert_eq!(error.id, "type-argument", "{source}\n{error}");
            assert!(error.message.contains("`?.a`"), "{error}");
        }
    }
}

#[test]
fn only_a_standalone_math_receiver_can_be_removed() {
    for read in [
        "myMath.floor(3)",
        "my-Math.round(3)",
        "obj.Math.ceil(3)",
        "obj. Math.floor(3)",
    ] {
        let source = format!("component App:\n  derive r = {read}\n  view:\n    text \"a\"\n");
        let error = contract::compile(&source).unwrap_err();
        assert_eq!(error.id, "syntax-method-call", "{read}: {error}");
        let fixes = contract::edits::fixes_for_error(&error, "app.contract", &source);
        assert!(fixes.is_empty(), "{read}: {fixes:?}");
    }
}
