use super::{parse_nm_symbol_line, HashSet, Result};
use exact_core_plan::{lists, needs_date_picker, open_url_required, wakelock_required};
use exact_plan::Plan;

pub(super) fn verify(plan: &Plan, calls: bool, dex: &HashSet<String>, symbols: &str) -> Result<()> {
    let placement = lists::places(plan);
    let settings = plan.root_settings_required();
    let wall_clock = exact_origin_state::time::reads_wall_clock(plan)
        || exact_core_plan::host_facts::reads_bundle_version(plan);
    let page = exact_core_plan::host_facts::reads_window_visibility(plan);
    // These bridges use the JNI short name. No identifier needs escaping.
    let classes: &[(&str, bool, &[&str])] = &[
        ("ExactPickerHost", needs_date_picker(plan), &[]),
        ("ExactPickerHostStubKt", false, &[]),
        ("PlacementNative", placement, &["scale", "answer", "scroll"]),
        ("SettingsNative", settings, &["createApp"]),
        ("LocalCalls", calls, &["take", "complete", "sample"]),
        ("app.GeneratedLocalCalls", calls, &[]),
        ("power.WakeNative", wakelock_required(plan), &["takeDelta"]),
        ("PageNative", page, &["set"]),
        ("ExactPageStubKt", false, &[]),
        ("WallClockNative", wall_clock, &["create", "refresh"]),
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
