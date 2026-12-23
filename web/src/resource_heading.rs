//! Heading tag validation for resource-backed static-web projection.

use exact_kernel_style::PropId;
use exact_plan::{ArmsId, BindingKind, Code, NodesId};

use crate::active;
use crate::expr::Scope;
use crate::plan::Plan;

type Checked<T> = Result<T, String>;

pub(crate) fn heading_tag(
    plan: &Plan,
    node: &exact_plan::NodesRow,
    scope: &Scope,
) -> Checked<Option<String>> {
    let mut props = exact_kernel_style::PropList::default();
    let mut live_level = false;
    for b in crate::plan::bindings(plan, node) {
        if b.kind != BindingKind::Prop
            || !matches!(
                PropId::from_wire(b.id),
                Some(PropId::AccessibilityRole | PropId::AccessibilityHeadingLevel)
            )
        {
            continue;
        }
        let value = match crate::lowering::lower(plan, b.expr).map(|body| body.value) {
            Ok(crate::lowering::Expr::Number(n)) => exact_plan::Value::Number(n),
            Ok(crate::lowering::Expr::Text(s)) => exact_plan::Value::str(&s),
            _ if b.id == PropId::AccessibilityRole as u16 => {
                let mut scope = scope.clone();
                scope.finite_items = true;
                crate::expr::finite(plan, b.expr, &scope, &mut |role| match role.as_str() {
                    Some(_) => Ok(String::new()),
                    None => Err("A live role needs text".into()),
                })?;
                return Ok(None);
            }
            // A live level prevents tag promotion, but a later role still needs validation.
            _ => {
                live_level = true;
                continue;
            }
        };
        let (id, value) = exact_plan_kernel_helpers::bridge::prop_value(b.id, &value)
            .map_err(|e| format!("{e:?}"))?;
        props.set(id, value);
    }
    if live_level {
        return Ok(None);
    }
    crate::projection::heading_tag(&props)
}

// A container made solely of visit rows shares their collective inertness.
pub(crate) fn navigation_shell(plan: &Plan, id: NodesId) -> bool {
    fn visits(plan: &Plan, parent: Option<NodesId>, arm: Option<ArmsId>) -> Option<bool> {
        let mut found = false;
        if !plan.route_splits.is_empty() {
            for (_, site) in plan.uses_at(parent, arm) {
                crate::routes::split::visit_depth(plan, site)?;
                found = true;
            }
        }
        let (child_nodes, child_regions) = plan.children(parent, arm);
        for &ni in child_nodes {
            let node = plan.node(NodesId(ni as u32));
            crate::plan::first_prop(plan, &node, PropId::NavigationKey)?;
            found = true;
        }
        for &ri in child_regions {
            let region = &plan.regions[ri];
            let selected = plan.route_arm(ri as u32);
            for (n, arm) in region.arms.iter().enumerate() {
                if plan.baked_arm(arm) && selected.is_none_or(|selected| selected == n) {
                    found |= visits(plan, None, Some(arm))?;
                }
            }
        }
        Some(found)
    }
    let node = plan.node(id);
    node.handlers.is_empty()
        && crate::plan::first_prop(plan, &node, PropId::NavigationKey).is_none()
        && visits(plan, Some(id), node.arm) == Some(true)
}

pub(crate) fn outlet_key(plan: &Plan) -> Option<Code> {
    // A covered entry is inert, as the scene reads it: its navigation key is not its outlet's.
    *plan.facts.outlet_key.get_or_init(|| {
        plan.nodes
            .iter()
            .find(|n| crate::plan::first_prop(plan, n, PropId::NavigationBack).is_some())
            .and_then(|n| crate::plan::first_prop(plan, &n, PropId::NavigationKey))
            .map(|binding| binding.expr)
    })
}

// Pane properties can read expressions declared outside the pane. Their
// resource inputs belong to the pane even when none of its arms read them.
pub(crate) fn pane_inputs(plan: &Plan, site: usize) -> Option<Code> {
    (!plan.resources.is_empty() && crate::routes::split::pane(plan, site)).then_some(())?;
    outlet_key(plan).filter(|&code| {
        active::walk(plan, vec![code]).iter().any(|i| {
            i.op.operands()
                .contains(&exact_plan::Operand::Idx("resources"))
        })
    })
}
