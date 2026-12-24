//! Collect the rules a document's animation shorthands can name (LLP 1055 D5).
use crate::{lowering, plan::Plan};
use exact_kernel_style::StyleId;
use exact_motion::animation::Animations;
use exact_plan::BindingKind;
use std::collections::BTreeSet;

fn names(value: &lowering::Expr, used: &mut BTreeSet<String>) -> Option<()> {
    match value {
        lowering::Expr::Text(text) => {
            used.extend(Animations::parse(text).ok()?.0.into_iter().map(|a| a.name));
            Some(())
        }
        lowering::Expr::Choose(_, yes, no) => {
            names(yes, used)?;
            names(no, used)
        }
        _ => None,
    }
}

pub(crate) fn stylesheet(plan: &Plan) -> String {
    if plan.keyframes.is_empty() {
        return String::new();
    }
    let looks = plan
        .looks
        .iter()
        .filter(|look| plan.baked_site(&plan.node(look.node)))
        .flat_map(|look| look.bindings.iter().map(|id| plan.binding(id)));
    let mut used = plan.facts.motion.exit_names.clone();
    let dynamic = plan
        .view_bindings()
        .chain(looks)
        .filter(|b| b.kind == BindingKind::Style && b.id == StyleId::Animation as u16)
        .any(|b| {
            lowering::lower(plan, b.expr)
                .ok()
                .and_then(|body| names(&body.value, &mut used))
                .is_none()
        });
    let mut css = String::new();
    for rule in &plan.keyframes {
        let name = plan.str(rule.name);
        if dynamic || used.contains(name) {
            css.push_str("@keyframes ");
            cssparser::serialize_identifier(name, &mut css).expect("write to string");
            css.push('{');
            css.push_str(plan.str(rule.css));
            css.push('}');
        }
    }
    css
}

// Copying a live surface could start a second player, frame or module.
// A plain box can leave a passive copy. Report whether it needs field scroll offsets.
pub(crate) fn check_exit(plan: &Plan, site: usize, list: &Animations) -> Result<bool, String> {
    use exact_kernel_style::NodeType;
    use exact_motion::Property;
    use exact_plan::{NodesId, RegionKind};
    let root = NodesId(site as u32);
    let node = plan.node(root);
    let branch = node.arm.map(|arm| plan.region(plan.arm(arm).region));
    let Some(region) = branch.filter(|r| {
        r.kind == RegionKind::When
            && r.arm.is_none()
            && node.parent.is_none()
            && plan.router.is_none()
            && crate::resource::transactional(plan)
    }) else {
        return Err("For a two-factor `scale` exit, put the box directly under an outer `if` that changes with local state on a standalone page without a router. Use `animation` for a mounted box.".into());
    };
    if !list
        .properties()
        .iter()
        .all(|p| matches!(p, Property::Scale | Property::Opacity))
    {
        return Err("Use only `scale` and `opacity` in a two-factor web exit.".into());
    }
    // A viewport copy would apply a transform twice or escape an ancestor’s clip.
    let mut next = Some(root);
    while let Some(id) = next {
        let n = plan.node(id);
        next = if id == root { region.parent } else { n.parent };
        if id != root && NodeType::from_wire(n.node_type).is_some_and(NodeType::scrolls_by_default)
        {
            return Err("Move the box with the two-factor `scale` exit outside `scroll` and `list`. Its copy would escape the scroll area.".into());
        }
        if crate::plan::bindings(plan, &n).any(|b| {
            use StyleId::*;
            if crate::grouped::is_prop(&b, exact_kernel_style::PropId::BackgroundMaterial) {
                return id != root && crate::plan::literal_string(plan, b.expr) != Some("none");
            }
            b.kind == BindingKind::Style
                && match StyleId::from_bit(b.id.into()) {
                    Some(Scale | Rotate | Translate | Animation) => true,
                    Some(
                        OverflowX | OverflowY | ClipPath | Opacity | MaskImage | Filter
                        | BackdropFilter,
                    ) => id != root,
                    _ => false,
                }
        }) {
            return Err("Use a two-factor `scale` exit on an untransformed box outside animated, translucent, clipped, masked or filtered containers, including parents with `backgroundMaterial`.".into());
        }
    }
    let mut fields = false;
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        let n = plan.node(id);
        let (tag, _) = crate::projection::nodes::plan_element(plan, &n)?;
        let parent = Some(id);
        use NodeType::*;
        let plain = match (NodeType::from_wire(n.node_type), tag.as_str()) {
            (Some(View), "div") => true,
            (Some(Text), "div" | "span") | (Some(Pressable | Control), "button") => id != root,
            (Some(TextInput), "input" | "textarea") => {
                fields = true;
                id != root
            }
            _ => false,
        };
        if !plain
            || plan.regions_at(parent, n.arm).next().is_some()
            || plan.uses_at(parent, n.arm).next().is_some()
            || plan.slots_at(parent, n.arm).next().is_some()
        {
            return Err("Put a two-factor `scale` exit on a plain box containing text, buttons or text fields. Use `animation` for other content.".into());
        }
        pending.extend(plan.nodes_at(parent, n.arm).map(|(i, _)| NodesId(i as u32)));
    }
    Ok(fields)
}
