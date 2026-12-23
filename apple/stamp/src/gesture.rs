pub use exact_core_plan::presentation::has_gesture;
use exact_core_plan::{presentation, BindingKey};
use exact_plan::{EventKind, Plan};
use exact_schema::PropId::{HeightDragFor, ReorderFor, ReorderGroup, TransformDragFor};

pub fn needs_reorder(plan: &Plan) -> bool {
    plan.handlers
        .iter()
        .any(|h| h.event == EventKind::Reorderdrop)
        || plan
            .bindings
            .iter()
            .any(|b| b.is_prop(ReorderFor) || b.is_prop(ReorderGroup))
}

/// A named drag handle needs the bridge even when it has no gesture program of its own.
pub fn needs_gesture_bridge(plan: &Plan) -> bool {
    plan.nodes
        .iter()
        .any(|node| presentation::may_have_gesture(plan, &node))
        || needs_reorder(plan)
        || plan
            .bindings
            .iter()
            .any(|b| b.is_prop(TransformDragFor) || b.is_prop(HeightDragFor))
}
