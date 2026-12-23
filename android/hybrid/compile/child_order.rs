//! Select the Android child-list format from the compiled plan.
use exact_core_plan::{
    binding_closed_values, closed_string_words, node_bindings,
    paint::PaintValue,
    vocab::{button_policy, material, outside_paint_order, NodeType, PropId, StyleId},
    BindingKey, Declaration, Mounts, StyleValue,
};
use exact_plan::{BindingsRow, NodesRow, Plan, Value};

/// The root never receives a rank. Follow component calls and slot fills to
/// find the sites that can be children, including compiler-positioned lists.
pub fn needs_child_order(plan: &Plan) -> bool {
    let mut selected = false;
    Mounts::new(plan, &mut Default::default()).visit_child_sites(|child, parent, _| {
        if !selected {
            selected = can_rank(plan, &plan.node(child), &plan.node(parent));
        }
    });
    selected
}

// An open binding can produce an active value on a later turn.
pub(super) fn possible(
    plan: &Plan,
    binding: &BindingsRow,
    active: impl Fn(&Value) -> bool,
) -> bool {
    binding_closed_values(plan, binding, |v| (!active(&v)).then_some(())).is_none()
}

fn can_rank(plan: &Plan, node: &NodesRow, parent: &NodesRow) -> bool {
    let Some(kind) = NodeType::from_wire(node.node_type) else {
        return false;
    };
    let bindings = || node_bindings(plan, node);
    if outside_paint_order!(
        Some(kind),
        bindings()
            .find(|b| b.is_prop(PropId::SemanticTag))
            .and_then(|b| b.direct_text(plan)),
        false,
    ) {
        return false;
    }
    if kind == NodeType::Canvas {
        return true;
    }
    // Full stacking excludes permanent popovers. Lightweight publication still
    // ranks them by position and host policy, including image symbols and tint.
    let always_popover =
        bindings().any(|b| b.is_prop(PropId::Popover) && closed_string_words(plan, &b, |_| {}));
    bindings().any(|b| {
        if b.is_prop(PropId::ImageSource) {
            return possible(plan, &b, |v| {
                v.as_str().is_some_and(|s| s.starts_with("symbol:"))
            });
        }
        if b.is_prop(PropId::BackgroundMaterial) {
            return possible(plan, &b, |v| v.as_str().and_then(material).is_some());
        }
        if kind == NodeType::Control && b.is_prop(PropId::ButtonStyle) {
            let disabled = bindings().any(|d| {
                d.is_prop(PropId::Disabled)
                    && possible(plan, &d, |v| matches!(v, Value::Bool(true)))
            });
            return possible(plan, &b, |v| {
                v.as_str().is_some_and(|s| button_policy(s, disabled))
            });
        }
        use StyleId::*;
        match b.style_id() {
            Some(TintColor) if kind == NodeType::Image => {}
            Some(PositionType) if always_popover => return b.direct_text(plan) != Some("static"),
            _ if always_popover => return false,
            Some(ZIndex) => {
                // A positioned child already qualifies through PositionType.
                if !node_bindings(plan, parent).any(|d| {
                    d.is_style(Display)
                        && possible(plan, &d, |v| matches!(v.as_str(), Some("flex" | "grid")))
                }) {
                    return false;
                }
            }
            Some(PositionType | Opacity | Translate | Scale | Rotate) => {}
            _ => return false,
        }
        possible(plan, &b, |v| {
            match exact_core_link::parse_style(plan, &b, v) {
                Some(Declaration::Clear | Declaration::Set(StyleValue::Keyword(0))) => false,
                Some(Declaration::Paint(op)) => match op.value {
                    PaintValue::Opacity(bits) => f32::from_bits(bits) < 1.,
                    PaintValue::None | PaintValue::Index(None) => false,
                    _ => true,
                },
                _ => true,
            }
        })
    })
}
