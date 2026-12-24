//! Select the Android presenters and their wire formats from the compiled plan.
use exact_core_plan::{
    node_bindings,
    paint::{PaintOp, PaintValue},
    presentation,
    vocab::{PropId, StyleId},
    BindingKey, Declaration,
};
use exact_plan::Plan;
use std::path::Path;

mod child_order;
pub use child_order::needs_child_order;
use child_order::possible;

pub fn needs_material_backdrop(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        let bindings = || node_bindings(plan, &node);
        bindings().any(|b| {
            b.is_style(StyleId::GlassTint)
                && possible(plan, &b, |v| {
                    match exact_core_link::parse_style(plan, &b, v) {
                        Some(Declaration::Clear) => false,
                        Some(Declaration::Paint(PaintOp {
                            value: PaintValue::Pair(colors),
                            ..
                        })) => colors.iter().any(|c| (1..255).contains(&(c & 255))),
                        _ => true,
                    }
                })
        }) && bindings().any(|b| {
            b.is_prop(PropId::BackgroundMaterial)
                && possible(plan, &b, |v| {
                    matches!(v.as_str(), Some("glass" | "glass-clear"))
                })
        })
    })
}

/// The scene supplies translation and rotation without a live controller.
pub fn needs_gestures(plan: &Plan) -> bool {
    plan.nodes
        .iter()
        .any(|node| presentation::may_have_gesture(plan, &node))
        || plan
            .handlers
            .iter()
            .any(|h| h.event == exact_plan::EventKind::Reorderdrop)
        || plan.bindings.iter().any(|b| {
            b.is_prop(PropId::ReorderFor)
                || b.is_prop(PropId::ReorderGroup)
                || b.is_prop(PropId::TransformDragFor)
                || b.is_prop(PropId::HeightDragFor)
                || matches!(b.style_id(), Some(StyleId::Scale | StyleId::Transition))
        })
}

/// Whether the app has a field that can raise the software keyboard.
pub fn uses_ime(plan: &Plan) -> bool {
    use exact_core_plan::vocab::NodeType::TextInput;
    plan.nodes.iter().any(|n| n.node_type == TextInput as u8)
}

pub fn reads_viewport_scheme(plan: &Plan) -> bool {
    plan.resources.iter().any(|row| {
        plan.str(row.source) == "exactViewport"
            && plan.field_index(row.ty, "prefersColorScheme").is_some()
    })
}

pub fn read_plan(path: &Path) -> crate::Result<Plan> {
    let bytes = std::fs::read(path).map_err(|e| format!("read plan {}: {e}", path.display()))?;
    Plan::decode(&bytes).map_err(|e| format!("decode plan {}: {e}", path.display()))
}

/// The compiled halves of a host pack can come from separate builds.
pub(crate) fn check_scene_wire(
    plan: &Plan,
    dex: &std::collections::HashSet<String>,
    exports: &str,
) -> crate::Result<()> {
    let has = |name: &str| crate::verify::export_names(exports).any(|s| s == name);
    if has("EXACT_CHILD_ORDER") != dex.contains("exact.android.ChildOrder") {
        return Err(
            "Android library and DEX disagree on child order. Rebuild both together.".into(),
        );
    }
    let scheme = reads_viewport_scheme(plan) || has("EXACT_RELOADABLE");
    if scheme != has("Java_exact_android_WindowScheme_setDark")
        || scheme != dex.contains("exact.android.WindowScheme")
        || dex.contains("exact.android.WindowSchemeStubKt")
    {
        return Err(
            "Rebuild the Android library and DEX together for this plan's colour scheme.".into(),
        );
    }
    let glass = needs_material_backdrop(plan);
    if glass != has("EXACT_MATERIAL_BACKDROP")
        || glass != dex.contains("exact.android.MaterialBackdrop")
    {
        return Err("Android plan, library and DEX disagree on the material backdrop. Rebuild the host for this plan.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_motion_or_gesture_channel_needs_the_controller() {
        for (binding, expected) in [
            ("", false),
            ("opacity=0.5", false),
            (r#"gesture="swipe(both, knee=64, commit=110)""#, true),
            ("scale=0.8", true),
            (r#"rotate="30deg""#, false),
            (r#"translate="0px 10px""#, false),
            (r#"transition="scale 200ms ease""#, true),
        ] {
            let src =
                format!("component App:\n  view:\n    column {binding}:\n      text \"Row\"\n");
            let plan = contract::compile(&src).unwrap();
            assert_eq!(needs_gestures(&plan), expected, "{binding}");
        }
    }

    #[test]
    fn only_ranks_on_mounted_children_select_two_orders() {
        let cases = [
            ("column opacity=0.9", "button \"Count\"", false),
            ("column", "view position=\"static\" opacity=1", false),
            ("column", "view position=\"absolute\"", true),
            ("column", "view position=\"relative\"", true),
            ("view display=\"block\"", "view z-index=2", false),
            ("column", "view z-index=2", true),
            ("column", "view z-index=\"auto\"", false),
            ("column", "view opacity=0.9", true),
            ("column", r#"view popover="auto" position="relative""#, true),
            ("column", r#"view popover="auto" position="absolute""#, true),
            (
                "column",
                r#"view popover="auto" position="sticky" top=0"#,
                true,
            ),
            (
                "column",
                r#"view popover="auto" position=(raised ? "relative" : "static")"#,
                true,
            ),
            ("column", r#"view popover="auto" position="static""#, false),
            (
                "column",
                r#"view popover="auto" position=(raised ? "static" : "static")"#,
                true,
            ),
            ("column", r#"view popover="auto" opacity=0.9"#, false),
            ("column", r#"view popover="auto" z-index=3"#, false),
            ("column", r#"view popover="auto" rotate="0deg""#, false),
            (
                "column",
                r##"image "assets/photo.png" popover="auto" -exact-tint-color="#ff0000""##,
                true,
            ),
            (
                "column",
                r#"view popover=(raised ? some("auto") : none) z-index=3"#,
                true,
            ),
            ("column", "view opacity=(raised ? 1 : 0.9)", true),
            ("column", "button \"OK\" buttonStyle=\"filled\"", false),
            (
                "column",
                "button \"OK\" buttonStyle=\"filled\" disabled=true",
                true,
            ),
            ("column", "view scale=1", true),
            ("column", "view rotate=\"0deg\"", true),
            ("column", "image \"symbol:star\"", true),
            ("column", "image \"assets/photo.png\"", false),
        ];
        for (root, child, selected) in cases {
            let src = format!(
                "component App:\n  state raised = true\n  view:\n    {root}:\n      {child}\n      text \"Next\"\n"
            );
            let plan = contract::compile(&src).unwrap();
            assert_eq!(needs_child_order(&plan), selected, "{root} / {child}");
        }
    }

    #[test]
    fn a_mounted_component_can_supply_a_positioned_child() {
        let plan = contract::compile(
            r#"component App:
  view:
    column:
      Badge()
      text "Next"

component Badge:
  view:
    view position="absolute"
"#,
        )
        .unwrap();
        assert!(needs_child_order(&plan));
    }
}
