use super::{parse_nm_symbol_line, HashSet, Result};
use exact_core_plan::{lists, needs_date_picker, open_url_required, wakelock_required};
use exact_plan::Plan;

pub(super) fn product(
    plan: &Plan,
    host_dev: bool,
    dex: &HashSet<String>,
    symbols: &str,
) -> Result<()> {
    use exact_core_plan::{
        node_bindings,
        vocab::{NodeType, PropId},
        BindingKey,
    };
    let required = host_dev || crate::needs_gestures(plan);
    let mut exports = symbols.lines().filter_map(parse_nm_symbol_line);
    // Both variants declare native methods. Only the full controller reads eight sample values.
    let fix = if required { "add" } else { "remove" };
    if dex.contains("exact.android.GestureController$StyleSlot") != required {
        return Err(format!("{fix} the DEX gesture controller for this plan"));
    }
    for name in [
        "Java_exact_android_Native_gestureCreate",
        "Java_exact_android_Native_gestureSetBoxStyle",
    ] {
        if exports.clone().any(super::exports(name)) != required {
            return Err(format!("{fix} JNI export {name}"));
        }
    }
    if !exports.any(|s| s == ('R', "EXACT_MARKDOWN"))
        && plan.nodes.iter().any(|node| {
            node.node_type == NodeType::Text as u8
                && node_bindings(plan, &node)
                    .any(|b| b.is_prop(PropId::Markup) && b.direct_text(plan) != Some("none"))
        })
    {
        return Err("Rebuild the Android library with Markdown for this plan.".into());
    }
    Ok(())
}

pub(super) fn verify(plan: &Plan, calls: bool, dex: &HashSet<String>, symbols: &str) -> Result<()> {
    let placement = lists::places(plan);
    let settings = plan.root_settings_required();
    let wall_clock = exact_origin_state::time::reads_wall_clock(plan)
        || exact_core_plan::host_facts::reads_bundle_version(plan);
    let page = exact_core_plan::host_facts::reads_window_visibility(plan);
    let motion = exact_core_link::plan_uses_reduced_motion(plan);
    // These bridges use the JNI short name. No identifier needs escaping.
    let classes: &[(&str, bool, &[&str])] = &[
        (
            "ProgressKt",
            exact_core_link::plan_uses_android_progress(plan),
            &[],
        ),
        ("ProgressStubKt", false, &[]),
        ("ExactPickerHost", needs_date_picker(plan), &[]),
        ("ExactPickerHostStubKt", false, &[]),
        ("PlacementNative", placement, &["scale", "answer", "scroll"]),
        ("SettingsNative", settings, &["createApp"]),
        ("LocalCalls", calls, &["take", "complete", "sample"]),
        ("app.GeneratedLocalCalls", calls, &[]),
        ("power.WakeNative", wakelock_required(plan), &["takeDelta"]),
        ("PageNative", page, &["set"]),
        ("ExactPageStubKt", false, &[]),
        ("MotionNative", motion, &["set"]),
        ("MotionPreferenceStubKt", false, &[]),
        ("WallClockNative", wall_clock, &["create", "refresh"]),
        (
            "HapticNative",
            exact_core_plan::haptic_commands_required(plan),
            &["take"],
        ),
        ("HapticsStubKt", false, &[]),
        ("OpenUrlNative", open_url_required(plan), &["take"]),
    ];
    let exports: HashSet<_> = symbols
        .lines()
        .filter_map(parse_nm_symbol_line)
        .filter_map(|(ty, name)| matches!(ty, 'T' | 'W').then_some(name))
        .collect();
    for &(class, required, methods) in classes {
        let name = format!("exact.android.{class}");
        let fix = if required { "add" } else { "remove" };
        if dex.contains(&name) != required {
            return Err(format!("{fix} DEX class {name}"));
        }
        for method in methods {
            let symbol = format!("Java_{}_{method}", name.replace('.', "_"));
            if exports.contains(symbol.as_str()) != required {
                return Err(format!("{fix} JNI export {symbol}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
