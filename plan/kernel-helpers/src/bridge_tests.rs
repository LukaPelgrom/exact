use super::{hold_theme_tables, pinned, theme_table_at, window_with};
use exact_plan::builder::PlanBuilder;
use std::sync::Arc;

fn reference_window_with(
    plan: &exact_plan::Plan,
    window: u32,
    pins: &[(&str, &str)],
) -> Option<u32> {
    let axes: Vec<(&str, Vec<&str>)> = plan
        .axes
        .iter()
        .map(|a| (plan.str(a.name), plan.str(a.values).split('|').collect()))
        .collect();
    let mut digits = vec![0u32; axes.len()];
    let mut rest = window;
    for (i, (_, values)) in axes.iter().enumerate().rev() {
        digits[i] = rest % values.len() as u32;
        rest /= values.len() as u32;
    }
    let mut seen = vec![false; axes.len()];
    for (axis, value) in pins {
        let i = axes.iter().position(|(name, _)| name == axis)?;
        if std::mem::replace(&mut seen[i], true) {
            return None;
        }
        digits[i] = axes[i].1.iter().position(|v| v == value)? as u32;
    }
    Some(
        axes.iter()
            .zip(&digits)
            .fold(0, |tuple, ((_, values), d)| tuple * values.len() as u32 + d),
    )
}

#[test]
fn window_with_and_pinned_match_reference_across_small_and_large_axis_tables() {
    let mut b = PlanBuilder::new(0, 0);
    b.axis("scheme", &["light", "dark"]);
    b.axis("contrast", &["standard", "high"]);
    b.axis("density", &["compact", "comfortable", "spacious"]);
    b.axis("accent", &["blue", "green", "orange", "purple"]);
    let plan = b.plan();

    for base in 0..48u32 {
        for &(pins, text) in &[
            (
                &[("scheme", "dark"), ("accent", "purple")][..],
                "scheme=dark, accent=purple",
            ),
            (
                &[("density", "spacious"), ("contrast", "high")][..],
                "density=spacious contrast=high",
            ),
            (&[("scheme", "light")][..], "scheme=light"),
        ] {
            let expected = reference_window_with(plan, base, pins);
            assert_eq!(window_with(plan, base, pins), expected);
            assert_eq!(pinned(plan, text, base), expected);
        }
    }
    // Duplicate axis, unknown axis, unknown value, and empty text are refused.
    assert_eq!(
        window_with(plan, 0, &[("scheme", "dark"), ("scheme", "light")]),
        None
    );
    assert_eq!(pinned(plan, "scheme=dark scheme=light", 0), None);
    assert_eq!(pinned(plan, "missing=dark", 0), None);
    assert_eq!(pinned(plan, "scheme=neon", 0), None);
    assert_eq!(pinned(plan, " , ", 0), None);

    assert_eq!(window_with(plan, 7, &[]), Some(7));
    assert_eq!(pinned(plan, "scheme=dark, broken", 0), None);

    // Exercise the >64-axis heap fallback path in window_with and pinned.
    let mut many = PlanBuilder::new(0, 0);
    for i in 0..68 {
        let name = format!("a{i}");
        many.axis(&name, &["x", "y"]);
    }
    let many_plan = many.plan();
    assert_eq!(
        window_with(many_plan, 0, &[("a67", "y"), ("a66", "y")]),
        Some(3)
    );
    assert_eq!(window_with(many_plan, 3, &[("a67", "x")]), Some(2));
    assert_eq!(
        window_with(many_plan, 3, &[("a67", "x"), ("a67", "y")]),
        None
    );
    assert_eq!(pinned(many_plan, "a64=y", 0), None);
    assert_eq!(pinned(many_plan, "a63=y", 0), Some(1 << 4));
}

#[test]
fn a_plan_changed_in_place_reads_its_new_theme() {
    let mut b = PlanBuilder::new(0, 0);
    b.theme_entry("ink", "", "#123456");
    let mut plan = b.finish().unwrap();
    assert_eq!(*theme_table_at(&plan, 0)[0].value, *"#123456");

    // Keep the buffers at the same addresses without relying on allocator reuse.
    let value = plan.theme[0].value.0 as usize;
    plan.strings.set(value, "#654321");
    assert_eq!(*theme_table_at(&plan, 0)[0].value, *"#654321");
}

#[test]
fn a_plan_without_a_theme_needs_no_cache() {
    let plan = exact_plan::Plan::default();
    let _held = hold_theme_tables(&plan);
    super::THEME_TABLES.with_borrow(|held| assert!(held.is_empty()));
}

#[test]
fn held_theme_tables_are_built_once_until_the_last_holder_ends() {
    let mut b = PlanBuilder::new(0, 0);
    b.theme_entry("ink", "", "#123456");
    b.axis("mode", &["normal", "compact"]);
    b.theme_token("accent", "", "#112233", 0, &["#112233", "#334455"]);
    let mut plan = b.finish().unwrap();
    let other = plan.clone();

    let first = hold_theme_tables(&plan);
    let table = theme_table_at(&plan, 0);
    let compact = theme_table_at(&plan, 1);
    assert_eq!(*compact[1].value, *"#334455");
    let second = hold_theme_tables(&plan);
    let beside = hold_theme_tables(&other);
    assert!(!Arc::ptr_eq(&table, &theme_table_at(&other, 0)));
    // Holders may end in any order.
    drop(first);
    assert!(Arc::ptr_eq(&table, &theme_table_at(&plan, 0)));
    assert!(Arc::ptr_eq(&compact, &theme_table_at(&plan, 1)));
    drop(second);
    drop(beside);

    let value = plan.theme[0].value.0 as usize;
    plan.strings.set(value, "#654321");
    let _held = hold_theme_tables(&plan);
    assert_eq!(*theme_table_at(&plan, 0)[0].value, *"#654321");
}
