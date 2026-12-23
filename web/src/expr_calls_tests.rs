use super::*;
use crate::expr::Scope;
use crate::plan::Plan;
use exact_core_eval::{Step, Trap};
use exact_plan::Value;

#[test]
fn runner_refusals_are_ordered_standard_calls() {
    use exact_core_eval::{lower, run};
    use exact_plan::{asm::Asm, builder::PlanBuilder};

    let mut builder = PlanBuilder::new(exact_kernel_style::SCHEMA_DIGEST, 1);
    let programs = Stdlib::ALL.map(|function| {
        let mut code = Asm::new();
        for i in 0..function.arity() {
            code.load_param(i as u16);
        }
        code.call(function);
        (function, builder.code(code))
    });
    let plan = builder.finish().unwrap();
    const MAX_LIST_STEPS: usize = 65_536;
    let large = MAX_LIST_STEPS + 1;
    let number = Value::Number(1.);
    let numbers = Value::list(vec![number.clone(); large]);
    let words = Value::list(vec![Value::str("a"); large]);
    let nested = Value::list(vec![numbers.clone()]);
    let text = Value::str(&"a".repeat(large));
    let variants = [&numbers, &words, &nested];
    let mut refuses = Vec::new();
    for (function, code) in programs {
        let Ok(steps) = lower(plan.code(code)) else {
            continue;
        };
        for (variant, list) in variants.into_iter().enumerate() {
            let mut args = function
                .params()
                .iter()
                .enumerate()
                .map(|(i, ty)| match *ty {
                    "any" | "list<number>" if i == 0 => list.clone(),
                    "any" if variant == 0 => Value::list(Vec::new()),
                    "any" => Value::str("missing"),
                    "number" => Value::Number(if i == 1 { 0. } else { large as f64 }),
                    "string" if i == 0 && variant == 0 => Value::str(""),
                    "string" if i == 0 => text.clone(),
                    _ => Value::str(""),
                })
                .collect::<Vec<_>>();
            if function.localized() {
                args.push(Value::str(""));
            }
            let mut scope = crate::bindings::ConstantScope {
                params: &args,
                ..Default::default()
            };
            if matches!(run(&steps, &plan, &mut scope), Err(error) if !matches!(error, Trap::TypeMismatch { .. } | Trap::MissingCapability { .. }))
            {
                refuses.push(function);
                break;
            }
        }
    }
    let unordered = |classified: fn(Stdlib) -> bool| {
        refuses
            .iter()
            .copied()
            .filter(|f| !classified(*f))
            .collect::<Vec<_>>()
    };
    println!(
        "{} standard calls, {} observed runner refusals: {refuses:?}",
        Stdlib::ALL.len(),
        refuses.len()
    );
    assert!(refuses.len() >= 8);
    assert_eq!(unordered(can_refuse), []);
    assert_eq!(
        unordered(|f| f != Stdlib::EncodeRouteSegment && can_refuse(f)),
        [Stdlib::EncodeRouteSegment],
    );
}

#[test]
fn seeded_bounded_path_segment_elides_runtime_string_and_segment_checks() {
    let source = include_str!("../tests/workloads/routes.contract");
    let page = crate::expr_tests::build(source).unwrap();
    assert!(
        !page.contains("$fits"),
        "bounded numeric path segment should not emit $fits"
    );
    assert!(
        !page.contains("$concat"),
        "bounded numeric path segment should not emit $concat"
    );
    assert!(
        !page.contains("$checkedText"),
        "bounded numeric path segment should not emit $checkedText"
    );
    assert!(
        !page.contains("PathParameter:"),
        "numeric path segment should not emit PathParameter runtime guard"
    );
    assert!(
        !page.contains("const $stores=[]"),
        "straight-line action without branches should not allocate $stores"
    );
    assert!(
        page.contains("\"/items/\""),
        "adjacent literal path parts should fold at compile time"
    );
    assert!(
        page.contains("checkVisibility({visibilityProperty:true})"),
        "routeVisible should use checkVisibility instead of getClientRects + getComputedStyle"
    );
    assert!(!page.contains("getClientRects()"));

    // Seeded: an arbitrary string parameter must still emit PathParameter and $fits.
    let dynamic = source
        .replace("action open", "action open(seg: string)")
        .replace("`${next}`", "seg")
        .replace("press=open", "press=open(\"a\")");
    let dynamic_page = crate::expr_tests::build(&dynamic).unwrap();
    assert!(dynamic_page.contains("PathParameter:"));
    assert!(dynamic_page.contains("$fits"));
}

#[test]
fn seeded_straight_line_deferred_stores_keep_evaluation_and_write_order() {
    let source = r#"routes nav
  home "/"
    item "/items/:id"
  notfound

component App
  state count = 0
  state seen = 0
  action step
    let next = count + 1
    count = next
    seen = next
    nav = push(nav, path("item", `${next}`))
  action sameSlot
    let next = count + 1
    count = next
    count = next + 1
    nav = push(nav, path("item", `${next}`))
  action branch
    let was = count
    let next = count + 1
    count = next
    if was == 0
      count = 2
    nav = push(nav, path("item", `${next}`))
  view
    main
      button press=step
        text `${count}:${seen}`
      button press=sameSlot
        text "Same"
      button press=branch
        text "Branch"
"#;
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let mut scope = Scope::default();
    scope.turns = true;
    let straight = crate::expr::lower(&plan, plan.actions[0].body, &scope).unwrap();
    let same_slot = crate::expr::lower(&plan, plan.actions[1].body, &scope).unwrap();
    let branch = crate::expr::lower(&plan, plan.actions[2].body, &scope).unwrap();
    assert!(
        !straight.contains("const $stores=[];") && !same_slot.contains("const $stores=[];"),
        "straight-line actions should emit deferred stores directly without $stores: {straight} / {same_slot}"
    );
    assert!(
        branch.contains("const $stores=[];"),
        "a branching action with deferred stores must keep the $stores list: {branch}"
    );
    let probe = format!(
        r#"
let s0 = 0, s1 = 0, nav = null;
const log = [];
const finite = v => v;
const write = (slot, v) => {{ log.push(['w', slot, v]); if (slot === 0) s0 = v; if (slot === 1) s1 = v; }};
const routeMove = (op, _live, url) => (log.push(['nav', op, url]), url);
{straight}
if (s0 !== 1 || s1 !== 1 || nav !== '/items/1')
  throw Error('wrong straight-line result: ' + JSON.stringify({{ s0, s1, nav, log }}));
const expected = [['nav', 'push', '/items/1'], ['w', 0, 1], ['w', 1, 1]];
if (JSON.stringify(log) !== JSON.stringify(expected))
  throw Error('wrong straight-line order: ' + JSON.stringify(log));
s0 = 0; s1 = 0; nav = null; log.length = 0;
{same_slot}
if (s0 !== 2 || nav !== '/items/1')
  throw Error('wrong same-slot deferred order: ' + JSON.stringify({{ s0, nav, log }}));
const expectedSame = [['nav', 'push', '/items/1'], ['w', 0, 1], ['w', 0, 2]];
if (JSON.stringify(log) !== JSON.stringify(expectedSame))
  throw Error('wrong same-slot write sequence: ' + JSON.stringify(log));
s0 = 0; s1 = 0; nav = null; log.length = 0;
{branch}
if (s0 !== 2 || nav !== '/items/1')
  throw Error('wrong branching result: ' + JSON.stringify({{ s0, nav, log }}));
"#
    );
    let out = crate::tests::bun::run(&probe);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn seeded_numeric_path_segment_encodes_every_js_number_including_1e21() {
    use exact_core_eval::{lower as eval_lower, run as eval_run};

    let source = r#"routes nav
  home "/"
    item "/items/:id"
  notfound

component App
  state n = 1e21
  state flag = true
  action openNum
    nav = push(nav, path("item", `${n}`))
  action openBool
    nav = push(nav, path("item", `${flag}`))
  action openNested
    nav = push(nav, path("item", encodeRouteSegment(`${n}`)))
  view
    main
      button press=openNum
        text "Num"
      button press=openBool
        text "Bool"
      button press=openNested
        text "Nested"
"#;
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let mut scope = Scope::default();
    scope.turns = true;
    let open_num = crate::expr::lower(&plan, plan.actions[0].body, &scope).unwrap();
    let open_bool = crate::expr::lower(&plan, plan.actions[1].body, &scope).unwrap();
    let open_nested = crate::expr::lower(&plan, plan.actions[2].body, &scope).unwrap();
    assert!(
        !open_num.contains("PathParameter:") && !open_num.contains("urlEncode("),
        "numeric segment should avoid the general PathParameter/urlEncode path: {open_num}"
    );
    assert!(
        open_num.contains(".replace('+','%2B')"),
        "numeric segment must percent-encode scientific-notation '+': {open_num}"
    );
    assert!(
        !open_bool.contains("urlEncode(") && !open_bool.contains(".replace("),
        "boolean segment needs neither urlEncode nor replace: {open_bool}"
    );
    assert!(
        open_nested.contains("urlEncode("),
        "a second EncodeRouteSegment must use the general encoder, not reuse number_text: {open_nested}"
    );

    // Compare against the runner on every numeric case (including 1e21) for both single
    // and nested `encodeRouteSegment`, plus booleans.
    let mut builder = exact_plan::builder::PlanBuilder::new(exact_kernel_style::SCHEMA_DIGEST, 1);
    let mut single_asm = exact_plan::asm::Asm::new();
    single_asm
        .load_param(0)
        .call(Stdlib::ToString)
        .call(Stdlib::EncodeRouteSegment);
    let single_code = builder.code(single_asm);
    let mut nested_asm = exact_plan::asm::Asm::new();
    nested_asm
        .load_param(0)
        .call(Stdlib::ToString)
        .call(Stdlib::EncodeRouteSegment)
        .call(Stdlib::EncodeRouteSegment);
    let nested_code = builder.code(nested_asm);
    let eval_plan = builder.finish().unwrap();
    let single_steps = eval_lower(eval_plan.code(single_code)).unwrap();
    let nested_steps = eval_lower(eval_plan.code(nested_code)).unwrap();
    let run_eval = |steps: &[Step], arg: Value| -> String {
        let params = [arg];
        let mut s = crate::bindings::ConstantScope {
            params: &params,
            ..Default::default()
        };
        eval_run(steps, &eval_plan, &mut s)
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    };
    let numbers = [
        ("0", 0.0_f64),
        ("-0", -0.0),
        ("1", 1.0),
        ("-42", -42.0),
        ("0.5", 0.5),
        ("1e-7", 1e-7),
        ("1e20", 1e20),
        ("1e21", 1e21),
        ("1.7976931348623157e+308", f64::MAX),
        ("NaN", f64::NAN),
        ("Infinity", f64::INFINITY),
        ("-Infinity", f64::NEG_INFINITY),
    ];
    let num_cases: String = numbers
        .iter()
        .map(|(js, n)| {
            let single = format!("/items/{}", run_eval(&single_steps, Value::Number(*n)));
            let nested = format!("/items/{}", run_eval(&nested_steps, Value::Number(*n)));
            format!(
                "[{js},{},{}],",
                serde_json::to_string(&single).unwrap(),
                serde_json::to_string(&nested).unwrap()
            )
        })
        .collect();
    assert!(
        num_cases.contains("\"/items/1e%2B21\",\"/items/1e%252B21\""),
        "runner must encode 1e21 once as 1e%2B21 and twice as 1e%252B21: {num_cases}"
    );
    let bool_cases: String = [true, false]
        .iter()
        .map(|&b| {
            let single = format!("/items/{}", run_eval(&single_steps, Value::Bool(b)));
            format!("[{b},{}],", serde_json::to_string(&single).unwrap())
        })
        .collect();
    let encoder = include_str!("route-url-encode.js");
    let helpers = crate::expr::Helpers::default()
        .with(crate::expr::Helper::CheckedText)
        .with(crate::expr::Helper::CheckedConcat)
        .definitions(false, false)
        .unwrap();
    let probe = format!(
        r#"{encoder}{helpers}
for (const [n, expectedSingle, expectedNested] of [{num_cases}]) {{
  let s0 = n, s1 = true, nav = null, got = null;
  const routeMove = (_op, _live, url) => (got = url, null);
  {open_num}
  if (got !== expectedSingle) throw Error('single mismatch for ' + String(n) + ': got ' + got + ' expected ' + expectedSingle);
  got = null;
  {open_nested}
  if (got !== expectedNested) throw Error('nested mismatch for ' + String(n) + ': got ' + got + ' expected ' + expectedNested);
}}
for (const [b, expected] of [{bool_cases}]) {{
  let s0 = 0, s1 = b, nav = null, got = null;
  const routeMove = (_op, _live, url) => (got = url, null);
  {open_bool}
  if (got !== expected) throw Error('bool mismatch for ' + String(b) + ': got ' + got + ' expected ' + expected);
}}
"#
    );
    let out = crate::tests::bun::run(&probe);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn seeded_kept_restoration_refuses_wrong_scalar_types_before_path_interpolation() {
    let source = r#"type Boxed = {
  n: number,
}

routes nav
  tab home "/"
    item "/items/:id"
  tab other "/other"
  notfound

component App
  action go(url: string)
    nav = push(nav, url)
  view
    main
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          if e.name == "home"
            Visit(open=go)

component Visit
  props
    open: action(string)
  state visit = 1
  state active = true
  state boxed: Boxed = Boxed(n=1)
  action jump
    open(path("item", `${visit + 1}`))
  action toggle
    open(path("item", `${active}`))
  action jumpBoxed
    open(path("item", `${boxed.n + 1}`))
  view
    column
      button press=jump
        text `${visit}`
      button press=toggle
        text `${active}`
      button press=jumpBoxed
        text `${boxed.n}`
"#;
    let page = crate::expr_tests::build(source).unwrap();
    assert!(
        page.contains("function keptBounds(row)"),
        "owned numeric/boolean kept slots must emit keptBounds type validation"
    );
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let mut scope = Scope::default();
    scope.turns = true;
    // Checked scalar slot (`visit`) takes the short encoder; unchecked record field (`boxed.n + 1`)
    // must keep the general encoder.
    let action_body = |prefix: &str| {
        plan.actions
            .iter()
            .find(|a| plan.str(a.name).split('#').next() == Some(prefix))
            .unwrap()
            .body
    };
    let jump_js = crate::expr::lower(&plan, action_body("jump"), &scope).unwrap();
    let boxed_js = crate::expr::lower(&plan, action_body("jumpBoxed"), &scope).unwrap();
    assert!(
        !jump_js.contains("urlEncode(") && jump_js.contains(".replace('+','%2B')"),
        "checked scalar slot arithmetic should take the short path: {jump_js}"
    );
    assert!(
        boxed_js.contains("PathParameter:") && boxed_js.contains("urlEncode("),
        "arithmetic over an unchecked record field must keep the general encoder: {boxed_js}"
    );

    let start = page.find("function keptBounds(row)").unwrap();
    let end = page[start..].find("return row;}").unwrap() + "return row;}".len();
    let helper = &page[start..start + end];
    // Eligible own slots are sorted by name: active (0, bool), boxed (1, record), visit (2, number).
    let probe = format!(
        r#"{helper}
const bad = keptBounds(["not-bool", [1], "a/b"]);
if (0 in bad || 2 in bad) throw Error('wrong-typed scalar survived keptBounds: ' + JSON.stringify(bad));
const nonFinite = keptBounds([false, [1], NaN]);
if (nonFinite[0] !== false || 2 in nonFinite) throw Error('NaN survived or valid bool dropped: ' + JSON.stringify(nonFinite));
const inf = keptBounds([true, [1], Infinity]);
if (inf[0] !== true || 2 in inf) throw Error('Infinity survived or valid bool dropped: ' + JSON.stringify(inf));
const ok = keptBounds([true, [1], 42]);
if (ok[0] !== true || ok[2] !== 42) throw Error('valid scalars were dropped: ' + JSON.stringify(ok));
"#
    );
    let out = crate::tests::bun::run(&probe);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn seeded_literal_concat_folding_stops_when_short_limit_is_exceeded() {
    let mut source =
        String::from("component App\n  state n = 0\n  action double\n    let x0 = \"x\"\n");
    for i in 1..=20 {
        source.push_str(&format!("    let x{i} = x{} + x{}\n", i - 1, i - 1));
    }
    source.push_str("    n = x20.length\n  view\n    button press=double\n      text `${n}`\n");
    let compiled = contract::compile(&source).unwrap();
    let plan = Plan::new(&compiled);
    let mut scope = Scope::default();
    scope.turns = true;
    let body = crate::expr::lower(&plan, plan.actions[0].body, &scope).unwrap();
    assert!(
        body.len() < 4096,
        "20 literal doublings must stay compact instead of materializing a megabyte literal (got {} bytes)",
        body.len()
    );
    let chunk256 = format!("\"{}\"", "x".repeat(256));
    assert!(
        body.contains(&chunk256),
        "short literal concatenations up to 256 bytes should still fold: {body}"
    );
    assert!(
        body.contains("var l"),
        "once folding stops, reused bindings should stay as compact locals: {body}"
    );
    // Verify the folded + runtime action still produces 2^20.
    let probe = format!(
        r#"
let s0 = 0;
const write = (_slot, v) => (s0 = v);
const finite = v => v;
{body}
if (s0 !== 1048576) throw Error('expected 2^20, got ' + s0);
"#
    );
    let out = crate::tests::bun::run(&probe);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn seeded_unused_runtime_names_are_absent_where_unused_and_present_where_used() {
    // 1. `routes` workload: local routed page with no resources, no mutations, no scopes,
    // and view functions that do not reference `items` or `indices` (for example the outer
    // "Open" button and root container) while the repeated detail row does reference `items`.
    let routes_src = include_str!("../tests/workloads/routes.contract");
    let routes_page = crate::expr_tests::build(routes_src).unwrap();
    assert!(
        !routes_page.contains("forced=new Set()"),
        "local release page without resources or mutations should omit `forced`"
    );
    assert!(
        !routes_page.contains("regionCache"),
        "unscoped release page without covered regions should omit `regionCache`"
    );
    assert!(
        !routes_page.contains("const indices=env.at("),
        "joined view function that never references `indices` should omit it"
    );
    assert!(
        routes_page.contains("const items=env.at("),
        "joined view function that references `items` must still bind it"
    );
    assert!(
        routes_page.contains("(_,k){return {tag:'div',key:'n4'+k,attrs:{},text:\"Open\"}}"),
        "joined view function that never references `items` should omit `const items=env.at(`"
    );

    // 2. When `indices` IS referenced in a joined view function, `const indices=env.at(` is
    // present there and absent from sibling view functions that do not reference `indices`.
    let indexed_src = routes_src.replace(
        "for i in range(32) key=i\n            text `Item ${top(nav).params.id}, row ${i}`",
        "for i, idx in range(32) key=i\n            text `Item ${top(nav).params.id}, row ${i} (${idx})`",
    );
    assert_ne!(indexed_src, routes_src);
    let label = indexed_src.replace("text \"Open\"", "text \"Show items and indices\"");
    let indexed_page = crate::expr_tests::build(&label).unwrap();
    assert!(
        indexed_page.contains("const indices=env.at("),
        "joined view function that references `indices` must emit it"
    );
    assert!(
        indexed_page.contains(
            "(_,k){return {tag:'div',key:'n4'+k,attrs:{},text:\"Show items and indices\"}}"
        ),
        "a label that mentions row variables does not read them"
    );

    // 3. A page with a resource + mutation keeps `forced=new Set()`, and a routed page with
    // visit-owned slots (scopes) keeps `regionCache`.
    let save_src = include_str!("../tests/workloads/save.contract");
    let save_page = crate::expr_tests::build(save_src).unwrap();
    assert!(
        save_page.contains("forced=new Set()"),
        "page with a resource and mutation must keep `forced=new Set()`"
    );

    let scoped_src = r#"routes nav
  tab home "/"
    item "/items/:id"
  tab other "/other"
  notfound

component App
  action go(url: string)
    nav = push(nav, url)
  view
    main
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          if e.name == "home"
            Panel(open=go)

component Panel
  props
    open: action(string)
  state n = 1
  action bump
    n = n + 1
  view
    button press=bump
      text `${n}`
"#;
    let scoped_page = crate::expr_tests::build(scoped_src).unwrap();
    assert!(
        scoped_page.contains("regionCache"),
        "scoped release page must keep `regionCache`"
    );
}
