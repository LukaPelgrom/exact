//! Proven O(1) scalar-leaf value-binding `kept()` elision.
//!
//! Structural rows rely on `kept()` for `node._row === row` object identity in `patch()`, so
//! structural rows keep exact-equality domination only. Scalar value bindings (text, attribute,
//! and style strings) never carry row identity; eliding `kept()` on proven O(1) scalar leaves
//! eliminates thousands of `bindingCache` / `cacheRefs` / `scopeRetire` entries on dynamic lists
//! while keeping derive calls, resource reads, and non-scalar (recursive list/record) equality
//! cached under `P1`.
use crate::{expr::Scope, plan::Plan};
use exact_plan::{Code, Opcode, Stdlib, TypeKind};

/// Maximum bytecode instruction count for a proven O(1) scalar leaf binding.
const MAX_LEAF_OPS: usize = 32;

pub(crate) struct RowPlan {
    pub(crate) deps: Vec<String>,
    pub(crate) fast: Vec<usize>,
    pub(crate) key: Option<String>,
    pub(crate) dominated: bool,
}

impl RowPlan {
    pub(crate) fn new(
        plan: &Plan,
        scope: &Scope,
        deps: Vec<String>,
        fast: Vec<usize>,
        development: bool,
    ) -> Self {
        let (key, dominated) = if (plan.facts.tx_split || plan.facts.release_single_session)
            && !development
            && fast.is_empty()
        {
            let key = crate::shapes::inputs(plan, scope, deps.clone());
            let dominated = scope.enclosing_kept.as_deref() == Some(key.as_str());
            (Some(key), dominated)
        } else {
            (None, false)
        };
        Self {
            deps,
            fast,
            key,
            dominated,
        }
    }
}

#[cfg(test)]
mod length_tests {
    use crate::plan::Plan;

    #[test]
    fn a_windowed_row_reaches_live_length_selection() {
        for virtualized in [false, true] {
            let compiled = contract::compile(&format!(
                r#"component Dimensions
  state wide = false
  action toggle
    wide = !wide
  view
    column
      button press=toggle
        text "Toggle"
      list virtualized={virtualized} height=64
        for row in [0] key=row
          box width=(wide ? "60px" : "30px") height=32
"#
            ))
            .expect("the length is the row's only live style");
            let plan = Plan::new(&compiled);
            assert!(
                crate::bindings::reachable_length(&plan),
                "virtualized={virtualized}: a mounted row's bound length must select live style"
            );
        }
    }
}

/// True when a dynamic scalar value binding in `bindings::wrap` should omit `kept()` wrapping.
pub(crate) fn elide_value_binding(
    plan: &Plan,
    code: Code,
    scope: &Scope,
    development: bool,
) -> Result<bool, String> {
    if !(plan.facts.tx_split || plan.facts.release_single_session) || development {
        return Ok(false);
    }
    if let Some(enclosing) = scope.enclosing_kept.as_deref() {
        let norm = crate::bindings::inputs(plan, vec![code], scope)?;
        let key = crate::shapes::inputs(plan, scope, norm);
        if key == enclosing {
            return Ok(true);
        }
    }
    Ok(is_proven_o1_scalar_leaf(plan, code))
}

/// Statically prove that `code` executes in bounded O(1) time with zero derive/resource calls
/// and zero recursive composite equality (`equal(listA, listB)`).
pub(crate) fn is_proven_o1_scalar_leaf(plan: &Plan, code: Code) -> bool {
    scalar_leaf(plan, code).is_some()
}

fn scalar_leaf(plan: &Plan, code: Code) -> Option<()> {
    let ops = crate::plan::decode(plan, code).ok()?;
    if ops.is_empty() || ops.len() > MAX_LEAF_OPS {
        return None;
    }

    // Abstract stack tracks whether each value is statically proven to be a primitive scalar
    // (number, bool, string, none, unit). `Eq`/`Ne` require at least one proven scalar operand
    // so composite list/record equality (which lowers to recursive `equal()`) stays cached.
    let mut stack: Vec<bool> = Vec::with_capacity(8);
    let mut locals: Vec<bool> = Vec::new();
    // Pending conditional branches: (saved_locals, saved_stack) for matching `Jump` / join.
    let mut branches: Vec<(Vec<bool>, Vec<bool>)> = Vec::new();
    // A join combines the result of the first branch with the top of the second.
    let mut joins: Vec<(usize, bool)> = Vec::new();

    for ins in &ops {
        while joins.last().is_some_and(|&(end, _)| end <= ins.pc) {
            let (_, yes) = joins.pop()?;
            let no = stack.last_mut()?;
            *no &= yes;
        }
        let id = ins.args[0] as usize;
        match ins.op {
            Opcode::Number
            | Opcode::Bool
            | Opcode::Str
            | Opcode::None
            | Opcode::Unit
            | Opcode::LoadIndex => stack.push(true),
            Opcode::LoadSlot => {
                let slot = plan.slots.get(id)?;
                stack.push(matches!(
                    plan.type_(slot.ty).kind,
                    TypeKind::Number | TypeKind::Bool | TypeKind::String
                ));
            }
            Opcode::LoadItem | Opcode::LoadParam | Opcode::LoadBound => stack.push(false),
            // A record field or an optional payload can be composite.
            Opcode::Field | Opcode::Some | Opcode::Unwrap => *stack.last_mut()? = false,
            Opcode::JumpIfFalse | Opcode::JumpIfNone => {
                if id <= ins.pc {
                    return None;
                }
                if ins.op == Opcode::JumpIfFalse {
                    stack.pop()?;
                } else {
                    stack.last()?;
                }
                branches.push((locals.clone(), stack.clone()));
            }
            Opcode::Jump => {
                let (saved_locals, saved_stack) = branches.pop()?;
                let yes = stack.pop()?;
                if id <= ins.pc || stack.len() != saved_stack.len() {
                    return None;
                }
                locals = saved_locals;
                stack = saved_stack;
                joins.push((id, yes));
            }
            Opcode::Pop => {
                stack.pop()?;
            }
            Opcode::BindLocal => locals.push(stack.pop()?),
            Opcode::LoadLocal => stack.push(*locals.get(id)?),
            Opcode::DropLocal => {
                locals.pop()?;
            }
            Opcode::Return if branches.is_empty() && joins.is_empty() => {}
            op => {
                let arity = if op == Opcode::Call {
                    let function = Stdlib::from_wire(id as u8)?;
                    match function {
                        Stdlib::ToString
                        | Stdlib::Floor
                        | Stdlib::Ceil
                        | Stdlib::Round
                        | Stdlib::Sin
                        | Stdlib::Cos
                        | Stdlib::Length
                        | Stdlib::IsEmpty
                        | Stdlib::Max
                        | Stdlib::Min
                        | Stdlib::ToFixed
                        | Stdlib::FormatDecimal => function.arity(),
                        _ => return None,
                    }
                } else {
                    crate::expr::primitive_arity(op)?
                };
                let base = stack.len().checked_sub(arity)?;
                if matches!(op, Opcode::Eq | Opcode::Ne) && !stack[base..].contains(&true) {
                    return None;
                }
                stack.truncate(base);
                stack.push(true);
            }
        }
    }
    (branches.is_empty() && joins.is_empty()).then_some(())
}

/// A list of scalar text has no per-item state to retire. The containing
/// row owns its one cached expansion. Other lists still need scoped keys.
pub(crate) fn passive_lists(plan: &Plan) -> bool {
    use exact_core_regions::template::delivered;
    use exact_kernel_style::NodeType;
    use exact_plan::RegionKind;
    if !plan.facts.release_single_session
        || plan.facts.derive_cache.get()
        || plan.mutations.is_empty()
        || plan.router.is_some()
    {
        return false;
    }
    *plan.facts.passive_lists.get_or_init(|| {
        if !plan.component_uses.is_empty()
            || !plan.resource_pages.is_empty()
            || plan.slots.iter().any(|s| s.owner.is_some())
            || crate::bindings::graph_controls(plan)
            || crate::mode::retained(plan)
        {
            return false;
        }
        let mut lists = plan
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Each)
            .peekable();
        lists.peek().is_some()
            && lists.all(|r| {
                let Some(id) = r.parent else { return false };
                let container = plan.node(id);
                if r.arm.is_some()
                    || container.arm.is_some()
                    || container.node_type != NodeType::View as u8
                    || plan.nodes_at(Some(id), None).next().is_some()
                    || plan.regions_at(Some(id), None).count() != 1
                    || delivered::resource(plan.code(r.subject)).is_none()
                    || !delivered::own(plan.code(r.key))
                {
                    return false;
                }
                scalar_text_arm(plan, r.arms.iter().next())
            })
    })
}

fn scalar_text_arm(plan: &Plan, arm: Option<exact_plan::ArmsId>) -> bool {
    use exact_core_regions::template::delivered;
    let ([index], []) = plan.children(None, arm) else {
        return false;
    };
    let child = exact_plan::NodesId(*index as u32);
    let row = plan.node(child);
    row.node_type == exact_kernel_style::NodeType::Text as u8
        && row.handlers.len == 0
        && matches!(plan.children(Some(child), arm), ([], []))
        && row.bindings.iter().all(|b| {
            let code = plan.binding(b).expr;
            delivered::own(plan.code(code)) && is_proven_o1_scalar_leaf(plan, code)
        })
}

// The outer item already owns the entire expansion. Keep the qualified DOM
// key on every child, but no separate cache for text computed from that child.
fn nested_text(plan: &Plan, site: exact_plan::NodesId) -> bool {
    use exact_core_regions::template::delivered;
    use exact_plan::RegionKind;
    let row = plan.node(site);
    let Some(arm) = row.arm else { return false };
    let list = plan.region(plan.arm(arm).region);
    let (Some(outer), Some(parent)) = (list.arm, list.parent) else {
        return false;
    };
    list.kind == RegionKind::Each
        && plan.region(plan.arm(outer).region).kind == RegionKind::Each
        && row.parent.is_none()
        && plan.node(parent).arm == Some(outer)
        && plan.node(parent).node_type == exact_kernel_style::NodeType::View as u8
        && matches!(plan.children(Some(parent), Some(outer)), ([], [_]))
        && !plan.facts.tx_split
        && plan.component_uses.is_empty()
        && plan.slots.iter().all(|s| s.owner.is_none())
        && plan.derives.iter().all(|d| d.owner.is_none())
        && !crate::mode::retained(plan)
        && !crate::list_window::enabled(plan)
        && delivered::own(plan.code(list.subject))
        && delivered::own(plan.code(list.key))
        && scalar_text_arm(plan, Some(arm))
}

pub(crate) fn enter_row(
    plan: &Plan,
    id: usize,
    shaped: bool,
    scope: &Scope,
    development: bool,
) -> Result<(Option<RowPlan>, Option<Scope>), String> {
    if shaped
        || scope.direct_rows
        || !plan.facts.binding_graph.get()
        || (passive_lists(plan)
            && !plan
                .regions_at(Some(exact_plan::NodesId(id as u32)), None)
                .any(|(_, r)| r.kind == exact_plan::RegionKind::Each))
    {
        return Ok((None, None));
    }
    if !development && nested_text(plan, exact_plan::NodesId(id as u32)) {
        let mut inner = scope.clone();
        inner.direct_rows = true;
        return Ok((None, Some(inner)));
    }
    let rp = crate::bindings::row_plan(plan, id, scope, development)?;
    let node_scope = rp.key.as_ref().map(|key| {
        let mut s = scope.clone();
        s.enclosing_kept = Some(key.clone());
        s
    });
    Ok((Some(rp), node_scope))
}

pub(crate) fn row_with(
    plan: &Plan,
    id: usize,
    scope: &Scope,
    rp: RowPlan,
    row: String,
    census: &mut crate::census::Census,
) -> Result<String, String> {
    if !plan.facts.binding_graph.get() || rp.dominated {
        return Ok(row);
    }
    let RowPlan { deps, fast, .. } = rp;
    let id = format!("'n{id}'");
    if fast.is_empty() {
        let body = if scope.flat { row } else { format!("({row})") };
        return Ok(crate::bindings::keep(plan, scope, &id, deps, &body, census));
    }
    let slots = fast
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let deps = crate::shapes::inputs(plan, scope, deps);
    Ok(if scope.flat {
        let version = census.view_functions.read(plan, scope, &deps);
        let compute = census.view_functions.callback(plan, scope, &row);
        let env = crate::shapes::capture(plan, scope);
        format!("leaf({id},k,{version},{compute},[{slots}]{env})")
    } else {
        format!("leaf({id},k,()=>{deps},()=>({row}),[{slots}])")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Plan;

    #[test]
    fn seeded_tx_scalar_leaf_elision_and_cost_soundness() {
        let pad: String = (0..45).map(|i| format!("      text \"P{i}\"\n")).collect();
        let src = format!(
            concat!(
                "type Item = {{\n",
                "  id: string,\n",
                "  title: string,\n",
                "  done: bool,\n",
                "  count: number,\n",
                "  tags: string[],\n}}\n\n",
                "component App\n",
                "  state selected: string = \"a\"\n",
                "  state filterText: string = \"\"\n",
                "  state activeTags: string[] = [\"x\"]\n",
                "  derive expensive = selected == \"a\" ? \"Primary\" : \"Other\"\n",
                "  state items: Item[] = [Item(id=\"a\", title=\"Alpha\", done=false, count=1, tags=[\"x\"])]\n",
                "  action pick(id: string)\n",
                "    selected = id\n",
                "  action setFilter(v: string)\n",
                "    filterText = v\n",
                "  action addItem\n",
                "    items = items.concat([Item(id=\"b\", title=\"Beta\", done=true, count=2, tags=[\"y\"])])\n",
                "  view\n",
                "    column\n",
                "{pad}",
                "      input type=\"text\" value=filterText input=setFilter aria-label=\"Filter\"\n",
                "      button press=addItem\n",
                "        text \"Add\"\n",
                "      for item in items key=item.id\n",
                "        column\n",
                "          text item.title\n",
                "          text (item.id == selected ? \"Selected\" : \"Idle\")\n",
                "          text (item.done ? \"Done\" : \"Open\")\n",
                "          text `${{item.count + 1}}`\n",
                "          text expensive\n",
                "          text (item.tags == activeTags ? \"SameTags\" : \"DiffTags\")\n",
                "          if item.done\n",
                "            text \"StructuralDone\"\n",
                "          button press=pick(item.id)\n",
                "            text \"Pick\"\n",
            ),
            pad = pad,
        );
        let compiled = contract::compile(&src).unwrap();
        let plan = Plan::new(&compiled);
        let mut scalar_elided = 0usize;
        let mut derive_refused = 0usize;
        let mut list_eq_refused = 0usize;
        for b in plan.bindings.iter() {
            if b.kind != exact_plan::BindingKind::Prop
                || b.id != exact_kernel_style::PropId::Text as u16
            {
                continue;
            }
            let ops = crate::active::walk(&plan, vec![b.expr]);
            let has_derive = ops.iter().any(|op| op.op == Opcode::LoadDerive);
            let has_eq = ops.iter().any(|op| op.op == Opcode::Eq);
            let is_o1 = is_proven_o1_scalar_leaf(&plan, b.expr);
            if has_derive {
                assert!(
                    !is_o1,
                    "LoadDerive binding must NOT be elided as O(1) scalar leaf"
                );
                derive_refused += 1;
            } else if has_eq && ops.iter().any(|op| op.op == Opcode::LoadSlot) {
                let is_tags_eq = ops.iter().any(|op| {
                    op.op == Opcode::Str
                        && plan
                            .strings
                            .get(op.args[0] as usize)
                            .is_some_and(|s| s == "SameTags")
                });
                if is_tags_eq {
                    assert!(
                        !is_o1,
                        "composite list equality (`item.tags == activeTags`) must NOT be elided"
                    );
                    list_eq_refused += 1;
                } else {
                    assert!(
                        is_o1,
                        "scalar equality leaf (`item.id == selected`) must elide"
                    );
                    scalar_elided += 1;
                }
            } else if !ops.is_empty() {
                if is_o1 {
                    scalar_elided += 1;
                }
            }
        }
        assert!(
            scalar_elided >= 4,
            "expected >= 4 O(1) scalar leaves elided, got {scalar_elided}"
        );
        assert_eq!(derive_refused, 1, "expected LoadDerive leaf refused");
        assert_eq!(list_eq_refused, 1, "expected list-equality leaf refused");

        // End-to-end release check: O(1) scalar leaves inside `for` omit `kept(` while LoadDerive
        // and list-equality keep `kept(` in the emitted script.
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        std::fs::write(
            dir.path().join("app.json"),
            r#"{"name":"Elide","app":{"id":"test.elide","name":"Elide"}}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("app.contract"), src).unwrap();
        let html = crate::tests::publish(dir.path(), &out);
        assert!(
            !html.contains("kept('p") || !html.contains("=>item[1]"),
            "direct scalar field reads inside `for` must not wrap in kept()"
        );
        assert!(
            html.contains("kept("),
            "LoadDerive / list-equality / structural region must still retain kept()"
        );
    }
}
