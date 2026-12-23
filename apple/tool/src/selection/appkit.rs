//! Plan predicates for AppKit products, independent of host and archive configuration.
use super::{node_props, node_styles};
pub use exact_core_plan::native_tables::{
    node_has, plan_uses_menu_placement, plan_uses_window_links,
};
use exact_core_plan::BindingKey;
use exact_core_plan::{literal_value, presentation};
use exact_plan::{Plan, Value};
use exact_schema::{NodeType, PropId, StyleId};

pub fn single_list_reorder(plan: &Plan) -> bool {
    super::native_property(plan, &[PropId::ReorderFor])
        && plan.nodes.iter().any(|node| {
            exact_core_plan::handles(plan, &node, exact_plan::EventKind::Reorderdrop)
                && crate::admit::last_prop(plan, &node, PropId::ReorderGroup)
                    .and_then(|b| b.direct_text(plan))
                    .is_none_or(str::is_empty)
        })
}

pub fn plan_uses_form_controls(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.node_type == NodeType::Control as u8
            && !matches!(
                crate::admit::last_prop(plan, &n, PropId::Type)
                    .and_then(|b| super::literal_string(plan, b.expr)),
                Some("button" | "progress")
            )
    })
}

// The scene carries the role and selection, but no per-node appearance override.
// A custom face excludes only its own family, so custom radios can coexist with plain tabs.
pub fn plan_uses_segments(plan: &Plan, group: &str, item: &str, state: PropId) -> bool {
    return_if!(!super::native_property(plan, &[state]) => false);
    let mut has_group = false;
    for node in plan.nodes.iter() {
        for role in node_props(plan, &node).filter(|b| b.id == PropId::AccessibilityRole as u16) {
            let name = super::literal_string(plan, role.expr);
            if name.is_none_or(|r| r == group || r == item) {
                let custom = node_styles(plan, &node).any(|b| {
                    b.id == StyleId::Appearance as u16
                        && super::literal_string(plan, b.expr) != Some("auto")
                });
                return_if!(custom => false);
                has_group |= name != Some(item);
            }
        }
    }
    has_group
}

pub fn motion(plan: &Plan) -> (bool, bool, bool) {
    let uses_timing = |id: StyleId| {
        plan.bindings.iter().any(|b| {
            b.is_style(id)
                && !literal_value(plan, &b)
                    .is_some_and(|v| v.as_str().is_some_and(|s| s.trim() == "none"))
        })
    };
    let layout = uses_timing(StyleId::LayoutTransition);
    let transitions = layout || uses_timing(StyleId::Transition);
    let transform = transitions
        || exact_core_link::plan_uses_translate(plan)
        || plan.bindings.iter().any(|b| {
            presentation::planar_rotation(plan, &b).map_or_else(
                || presentation::rotates(&b) && literal_value(plan, &b).is_none(),
                |angle| angle % 360. != 0.,
            ) || (b.is_style(StyleId::Scale)
                && !matches!(literal_value(plan, &b), Some(Value::Number(n)) if n as f32 == 1.0))
        });
    (layout, transitions, transform)
}

// An empty set requests the full range for computed weights. For literals
// include body and heading defaults, and bound the amount of work at launch.
pub fn worker_font_weights(plan: &Plan) -> Vec<u32> {
    let mut weights = std::collections::BTreeSet::from([400, 700]);
    // Levels 4 to 6 take 600 from the headline style, which binds no weight.
    weights.extend(exact_core_link::plan_uses_family_headings(plan).then_some(600));
    for b in plan
        .bindings
        .iter()
        .filter(|b| b.is_style(StyleId::FontWeight))
    {
        let_or_return!(Some(choices) = exact_core_plan::literal_numbers(plan, &b) => Vec::new());
        weights.extend(choices.into_iter().map(|n| (n as u32).clamp(100, 900)));
        return_if!(weights.len() > 9 => Vec::new());
    }
    weights.into_iter().collect()
}

pub fn uses_shared_editor(plan: &Plan) -> bool {
    super::fields::inputs(plan).any(|node| {
        !node_props(plan, &node).any(|b| {
            let literal = || super::literal_string(plan, b.expr);
            match PropId::from_wire(b.id) {
                Some(PropId::SemanticTag) => literal() == Some("textarea"),
                Some(PropId::Type) => literal() == Some("password"),
                Some(PropId::Multiple) => true,
                _ => false,
            }
        })
    })
}
