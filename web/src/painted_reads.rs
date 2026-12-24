//! What a painted page reads, and whether its mounted nodes keep a live style choice.
use super::*;

pub(super) fn painted_viewport_reads(plan: &crate::plan::Plan, runner: &DevStyleSnapshot) -> Reads {
    use std::collections::BTreeSet;

    let mut sites = BTreeSet::new();
    let mut arms = BTreeSet::new();
    for (_, site, path) in runner.view_sites_all() {
        sites.insert(site);
        arms.extend(path.into_iter().filter_map(|step| match step {
            SsrInstanceStep::Row { region, .. } => plan.region(region).arms.iter().next(),
            SsrInstanceStep::Arm { region, arm } => {
                arm.and_then(|index| plan.region(region).arms.iter().nth(index))
            }
        }));
    }
    for &(region, idx, _) in runner.active_regions() {
        if let Some(arm) = plan.region(region).arms.iter().nth(idx) {
            arms.insert(arm);
        }
    }
    let mut codes = Vec::new();
    // Handler bodies and arguments run at dispatch. The live subscription still uses the full plan.
    for site in &sites {
        let node = plan.node(*site);
        codes.extend(crate::plan::bindings(plan, &node).map(|b| b.expr));
    }
    // The subject still decides membership for an empty list at a mounted site.
    for region in &plan.regions {
        if region.parent.is_none_or(|site| sites.contains(&site))
            && region.arm.is_none_or(|arm| arms.contains(&arm))
        {
            codes.push(region.subject);
            if region.arms.iter().any(|arm| arms.contains(&arm)) {
                codes.push(region.key);
            }
        }
    }
    let mut slots = BTreeSet::new();
    let mut resources = BTreeSet::new();
    crate::active::visit(plan, codes.clone(), |ops, pending| {
        for i in ops {
            if i.op == exact_plan::Opcode::LoadSlot && slots.insert(i.args[0]) {
                let init = plan.slots[i.args[0] as usize].init;
                pending.push(init);
                codes.push(init);
            }
            // The walk already follows gates. Count them as independent reads too.
            if crate::active::uses_resource(i.op) && resources.insert(i.args[0]) {
                let gate = plan.resources[i.args[0] as usize].gate;
                codes.extend(gate.iter().map(|a| plan.arg(a).expr));
            }
        }
    });
    Reads::of_codes(plan, &codes, &[])
}

pub(super) fn mounted_live_style_choice(
    node: SsrNode<'_>,
    runner: &DevStyleSnapshot,
    plan: &crate::plan::Plan,
) -> bool {
    if node.node_type == NodeType::Head
        || node.node_type == NodeType::List && node.props.bool(PropId::Virtualized) == Some(true)
    {
        // The live projection omits head nodes and substitutes a window mount for the list.
        return false;
    }
    runner.view_site(node.id).is_some_and(|site| {
        plan.node(site)
            .bindings
            .iter()
            .any(|id| crate::bindings::styles::live_choice(plan, &plan.binding(id)))
    }) || node
        .child_nodes()
        .any(|child| mounted_live_style_choice(child, runner, plan))
}
