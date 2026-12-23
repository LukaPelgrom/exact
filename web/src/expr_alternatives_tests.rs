use super::*;
use crate::expr::constant;
use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, SlotsId};
use std::cell::Cell;

#[test]
fn alternative_expansion_stops_before_building_the_next_leaf() {
    for (width, expected, exceeded) in [(2, 4, false), (6, 64, false), (18, 64, true)] {
        let args: Vec<_> = (0..width)
            .map(|index| {
                let condition = Condition {
                    js: format!("flag{index}"),
                    ..Condition::default()
                };
                let arms = (condition, Entry::default(), Entry::default());
                choice(Entry::default(), arms, true)
            })
            .collect();
        let args: Vec<_> = args.iter().collect();
        let leaves = Cell::new(0);
        let result = lift(&args, false, |_| {
            leaves.set(leaves.get() + 1);
            Some(Entry::default())
        });
        assert_eq!(leaves.get(), expected);
        assert_eq!(result.credential.exceeded(), exceeded);
        eprintln!("{width} choices built {} alternatives", leaves.get());
    }
}

#[test]
fn nested_choices_exhaust_credential_budget_and_stay_conservative() {
    // Each join prints its predecessor in both arms.
    let compiled = contract::compile(
        r#"component App:
  state flag = false
  state seed = "a"
  action toggle:
    flag = !flag
    seed = "b"
  view:
    button press=toggle:
      text (flag ? seed : "a")
"#,
    )
    .unwrap();
    let mut builder = PlanBuilder::from_plan(compiled);
    let mut body = Asm::new();
    let a = builder.str("a");
    let b = builder.str("b");
    body.load_slot(SlotsId(1)).bind_local();
    for level in 0u16..24 {
        let other = body.label();
        let done = body.label();
        body.load_slot(SlotsId(0)).jump_if_false(other);
        body.load_local(level).str(a).simple(Opcode::Concat);
        body.jump(done).place(other);
        body.load_local(level).str(b).simple(Opcode::Concat);
        body.place(done).bind_local();
    }
    body.load_local(24);
    let code = builder.code(body);
    let plan_raw = builder.finish().unwrap();
    let plan = Plan::new(&plan_raw);
    let scope = Scope::default();
    let probe = scope.clone().probe();
    let error = lower_checked(&plan, code, &probe, None, &mut false, None).err();
    assert_eq!(error.as_deref(), Some(EXHAUSTED));
    assert!(matches(&plan, code, &scope, |s| s == "current-password"));

    // Only a child of the outer scope can spend its remaining allowance.
    let outer = scope.clone().probe();
    let spent = outer.budget.as_ref().unwrap();
    outer.spend(7).unwrap();
    assert!(constant(&plan, code, &scope).is_none());
    assert_eq!(spent.get(), 7);
    assert!(constant(&plan, code, &outer).is_none());
    assert!(spent.get() > BUDGET);
}

/// When analysis runs out of work, keep the router instead of assuming a plain link.
#[test]
fn navigation_proves_forwarding_only_within_its_budget() {
    use crate::expr::navigation_hints;
    let source = "routes nav\n  home \"/\"\ncomponent App\n  view\n    text top(nav).url\n";
    let raw = contract::compile(source).unwrap();
    let nav = raw.router.unwrap();
    let mut plan = PlanBuilder::from_plan(raw);
    let chunk = 64 * 1024;
    let text = plan.str(&"x".repeat(chunk));
    let cases = [1, BUDGET / chunk + 1].map(|n| {
        let mut body = Asm::new();
        for _ in 0..n {
            body.str(text).simple(Opcode::Pop);
        }
        body.load_slot(nav).load_param(0);
        body.call(Stdlib::Go).store_slot(nav);
        plan.code(body)
    });
    let raw = plan.finish().unwrap();
    let accepts =
        cases.map(|code| navigation_hints(&Plan::new(&raw), code, 0, &mut Default::default()));
    assert_eq!(accepts, [true, false]);
}

#[test]
fn id_probes_bound_work_before_accepting_a_literal() {
    let raw = contract::compile("component App\n  view\n    text \"Title\"\n").unwrap();
    let mut builder = PlanBuilder::from_plan(raw);
    let chunk = 64 * 1024;
    let text = builder.str(&"x".repeat(chunk));
    let mut body = Asm::new();
    body.str(text).bind_local();
    for _ in 0..BUDGET / chunk {
        body.load_local(0).simple(Opcode::Pop);
    }
    body.str(builder.str("title"));
    let code = builder.code(body);
    let raw = builder.finish().unwrap();
    let plan = Plan::new(&raw);
    let scope = Scope::default();
    let id = crate::expr::id_text(&plan, code, &scope);
    let finite = crate::expr::finite(&plan, code, &scope, &mut |v| Ok(v.text().into()));
    assert!(id.is_none());
    assert_eq!(finite.unwrap_err(), EXHAUSTED);
}

#[test]
fn cached_derives_charge_expanded_ids_and_alternatives() {
    let mut source = String::from("component App:\n  state flag = false\n");
    source.push_str("  derive a0 = \"abcdefgh\"\n  derive b0 = \"id\"\n");
    for i in 0..10 {
        let next = i + 1;
        source.push_str(&format!("  derive a{next} = `${{a{i}}}${{a{i}}}`\n"));
        source.push_str(&format!("  derive b{next} = flag ? b{i} : b{i}\n"));
    }
    source.push_str("  view:\n    column id=a10:\n      text \"Title\" id=b10\n");
    let raw = contract::compile(&source).unwrap();
    let plan = Plan::new(&raw);
    plan.facts.derive_cache.set(true);
    let mut ids = plan
        .bindings
        .iter()
        .filter(|b| b.id == exact_kernel_style::PropId::Id as u16);
    let a = ids.next().unwrap().expr;
    let b = ids.next().unwrap().expr;
    let ids = Scope::proof_scan();
    assert!(crate::expr::id_text(&plan, a, &ids).is_some());
    let short = ids.probe();
    short.spend(BUDGET - 4096).unwrap();
    let id = crate::expr::id_text(&plan, a, &short);
    let short = Scope::default().probe();
    short.spend(BUDGET - 4096).unwrap();
    let finite = crate::expr::finite(&plan, b, &short, &mut |v| Ok(v.text().into()));
    assert!(id.is_none());
    assert_eq!(finite.unwrap_err(), EXHAUSTED);
}

#[test]
fn guards_reuse_fixed_and_unknown_row_subjects() {
    let raw = contract::compile(
        r#"component App:
  state flag = false
  view:
    column:
      for outer in [true] key=1:
        for inner in [outer ? outer : outer] key=1:
          if inner:
            text "Fixed"
        for other in [flag ? outer : false] key=1:
          if other:
            text "Dynamic"
"#,
    )
    .unwrap();
    let plan = Plan::new(&raw);
    assert_eq!(crate::expr::constant_guards(&plan), [(2, 0)]);
    let guards = Scope::proof_scan();
    for (id, expected) in [(2, Some(Value::Bool(true))), (4, None)] {
        let region = &plan.regions[id];
        let exhausted = guards.clone().in_arms(&plan, region.arm).probe();
        exhausted.spend(BUDGET).unwrap();
        assert_eq!(constant(&plan, region.subject, &exhausted), None);
        let scope = guards.clone().in_arms(&plan, region.arm).probe();
        let read = || constant(&plan, region.subject, &scope);
        assert_eq!(read(), expected);
        let spent = scope.budget.as_ref().unwrap();
        let first = spent.get();
        assert_eq!(read(), expected);
        assert!(spent.get() - first < first, "repeated row subject {id}");
    }
}

#[test]
fn finite_reports_exhaustion_in_an_enclosing_list() {
    // Printing the successive choices for the outer item exceeds the budget.
    let items = (0..1600)
        .map(|i| format!(r#""row-{i}""#))
        .collect::<Vec<_>>()
        .join(", ");
    let raw = contract::compile(&format!(
        r#"component App:
  view:
    column:
      for outer in [{items}] key=outer:
        for inner in [outer] key=inner:
          text inner
"#
    ))
    .unwrap();
    let plan = Plan::new(&raw);
    let mut scope = Scope::at_arm(&plan, plan.regions[1].arms.iter().next().unwrap());
    scope.finite_items = true;
    let code = plan
        .bindings
        .iter()
        .find(|b| b.id == exact_kernel_style::PropId::Text as u16)
        .unwrap()
        .expr;
    let result = crate::expr::finite(&plan, code, &scope, &mut |_| Ok(String::new()));
    assert_eq!(result.unwrap_err(), EXHAUSTED);
}

#[test]
fn finite_rows_charge_intermediate_choices_to_the_probe() {
    let items = (0..32)
        .map(|i| format!(r#""item-{i}""#))
        .collect::<Vec<_>>()
        .join(", ");
    let compiled = contract::compile(&format!(
        "component App\n  view\n    column\n      for item in [{items}] key=item\n        text item\n"
    ))
    .unwrap();
    let plan = Plan::new(&compiled);
    let mut scope = Scope::at_arm(&plan, plan.regions[0].arms.iter().next().unwrap());
    scope.finite_items = true;
    scope.budget = Some(Default::default());
    let code = plan
        .bindings
        .iter()
        .find(|b| b.id == exact_kernel_style::PropId::Text as u16)
        .unwrap()
        .expr;
    let rows = Cell::new(0);
    let run = |scope: &Scope| {
        crate::expr::finite(&plan, code, scope, &mut |_| {
            rows.set(rows.get() + 1);
            Ok(String::new())
        })
    };
    run(&scope).unwrap();
    assert_eq!(rows.replace(0), 32);
    // The final expression fits in 4 KiB. Reprinting every prefix costs more.
    scope.budget = Some(Default::default());
    scope.spend(BUDGET - 4096).unwrap();
    assert_eq!(run(&scope).unwrap_err(), EXHAUSTED);
    assert_eq!(rows.get(), 0);
}

#[test]
fn match_scope_binds_the_failure_only_in_the_first_arm() {
    let compiled = contract::compile(include_str!(
        "../../apps/web-fixture/requests/scalar.contract"
    ))
    .unwrap();
    let plan = Plan::new(&compiled);
    let region = plan
        .regions
        .iter()
        .find(|r| r.kind == exact_plan::RegionKind::Match)
        .unwrap();
    let arms: Vec<_> = region
        .arms
        .iter()
        .map(|arm| Scope::at_arm(&plan, arm).frames[0].2)
        .collect();
    assert_eq!(arms, [true, false]);
}

#[test]
fn match_scope_does_not_print_the_subject() {
    let compiled = contract::compile(
        r#"component App:
  state amount = 1
  derive tax = amount + 1
  derive price = tax + tax
  view:
    column id=price.toString():
      match some(price):
        some(value):
          if value > 0:
            text value.toString()
        none:
          text "Unavailable"
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    let region = plan
        .regions
        .iter()
        .find(|r| r.kind == exact_plan::RegionKind::Match)
        .unwrap();
    let scope = Scope::at_arm(&plan, region.arms.iter().next().unwrap());
    assert!(!scope.frames[0].2);
    assert!(!plan.facts.expr_finite.get());
    assert!(crate::projection::props::literal(&plan, 0, exact_kernel_style::PropId::Id).is_none());
    assert!(!plan.facts.expr_finite.get());
}

#[test]
fn guard_probes_fold_shared_derives_and_keep_dynamic_arms() {
    let mut source = String::from("component App:\n  state flag = false\n  derive d0 = true\n");
    for i in 0..8 {
        let reads = vec![format!("d{i}"); 8].join(" && ");
        source.push_str(&format!("  derive d{} = {reads}\n", i + 1));
    }
    source.push_str(
        r#"  derive label = d8 ? "yes" : "no"
  view:
    column id=`panel-${label}-title`:
      if d8:
        text "Known"
      if flag:
        text "Unknown"
"#,
    );
    let compiled = contract::compile(&source).unwrap();
    let plan = Plan::new(&compiled);
    assert_eq!(crate::expr::constant_guards(&plan), [(0, 0)]);
    let scope = Scope::default().probe();
    scope.spend(BUDGET - 64 * 1024).unwrap();
    assert_eq!(
        constant(&plan, plan.regions[0].subject, &scope),
        Some(Value::Bool(true))
    );
    let code = plan
        .nodes
        .iter()
        .find_map(|n| crate::plan::first_prop(&plan, &n, exact_kernel_style::PropId::Id))
        .unwrap()
        .expr;
    let scope = Scope::proof_scan().probe();
    let id = crate::expr::id_text(&plan, code, &scope);
    assert!(
        matches!(id, Some(crate::expr::IdText::Edges { prefix, suffix })
        if prefix == "panel-" && suffix == "-title")
    );
    let spent = scope.budget.as_ref().unwrap();
    let first = spent.get();
    assert!(crate::expr::id_text(&plan, code, &scope).is_some());
    assert!(spent.get() - first < first);
}

#[test]
fn id_calls_charge_nested_copies_and_cached_props_to_one_probe() {
    let source = r#"component App:
  view:
    column:
      Panel()
      Panel()
component Panel:
  view:
    column:
      Label(target="first-label")
      Label(target="other-label")
component Label(target: string):
  view:
    text "Label" id=target
"#;
    let compiled = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    let plan = Plan::new(&compiled);
    let arm = |name: &str| {
        plan.component_defs
            .iter()
            .find(|d| plan.str(d.name) == name)
            .unwrap()
            .arm
    };
    let code = plan
        .bindings
        .iter()
        .find(|b| b.id == exact_kernel_style::PropId::Id as u16)
        .unwrap()
        .expr;
    let calls = Scope::id_calls(&plan);
    let copies = calls(arm("Label")).unwrap();
    assert_eq!(copies.len(), 4);
    let read = || crate::expr::id_text(&plan, code, &copies[3]);
    assert!(read().is_some());
    // A derive name fits, but the cached label text does not.
    let spent = copies[0].budget.as_ref().unwrap();
    copies[0].spend(BUDGET - spent.get() - 8).unwrap();
    assert!(read().is_none());

    // The two panel scopes alone fit. Scanning the calls must also cost work.
    let calls = Scope::id_calls(&plan);
    let panels = calls(arm("Panel")).unwrap();
    let spent = panels[0].budget.as_ref().unwrap();
    panels[0]
        .spend(BUDGET - spent.get() - 2 * size_of::<Scope>())
        .unwrap();
    assert!(calls(arm("Panel")).is_none());
}
