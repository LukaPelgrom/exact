use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn recipe(
    directory: &str,
    target: &str,
    development: bool,
    catalogue: &str,
    piece: &str,
    images: bool,
    tier2: bool,
    links: Option<&str>,
) -> Vec<String> {
    recipe_with_options(
        directory,
        target,
        development,
        catalogue,
        piece,
        images,
        false,
        tier2,
        false,
        false,
        false,
        links,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn recipe_with_options(
    directory: &str,
    target: &str,
    development: bool,
    catalogue: &str,
    piece: &str,
    images: bool,
    worlds: bool,
    tier2: bool,
    gestures: bool,
    ibex_carrier: bool,
    tier2_stress_lab: bool,
    links: Option<&str>,
) -> Vec<String> {
    let mut selected = Selected::of(&BuildAction::LinkOwn(if tier2 {
        Own::Tier2
    } else {
        Own::Core
    }));
    selected.config.images = images;
    selected.config.worlds = worlds;
    selected.config.gestures = gestures;
    selected.config.ibex_carrier = ibex_carrier;
    selected.stress_lab = tier2_stress_lab;
    let plan = selected.ios_plan(development, (catalogue, target, piece), false);
    core_archive_recipe(directory, &plan, links).unwrap()
}

#[test]
fn only_computed_after_selects_the_delay_reader() {
    for simulator in [false, true] {
        assert!(archive_recipes(simulator)
            .iter()
            .all(|args| args.iter().any(|s| s.contains("exact_literal_timers"))));
    }
    for (delay, computed) in [("250", false), ("ms", true)] {
        let plan = contract::compile(&format!(
            r#"component App:
  state ms = 250
  action stop:
    ms = 0
  task retry when ms > 0:
    after({delay}, stop)
  view:
    text "Retry"
"#
        ))
        .unwrap();
        let mut selected = Selected::of(&BuildAction::Link);
        selected
            .select_app_providers(&plan, &serde_json::Value::Null, true)
            .unwrap();
        assert_eq!(selected.is_core(), computed);
        let product = selected.ios_plan(false, ("rust", "aarch64-apple-ios", "inputs"), false);
        let args = core_archive_recipe("out", &product, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|s| s.contains("exact_literal_timers")),
            !computed
        );
    }
}

#[test]
fn only_a_fixed_literal_uses_the_text_session() {
    use exact_plan::input::TEXT_ROOT_TABLES;
    use exact_plan::{table_id, Plan, PlanError};
    let literal = contract::compile("component App:\n  view:\n    text \"Other text\"\n").unwrap();
    assert!(Plan::decode_admitted::<TEXT_ROOT_TABLES>(&literal.encode()).is_ok());
    let mut extra = literal.clone();
    extra.add_hatch("badge", Plan::hatch_platform_bit("web"));
    assert!(matches!(
        Plan::decode_admitted::<TEXT_ROOT_TABLES>(&extra.encode()),
        Err(PlanError::UnadmittedTable {
            id: table_id::HATCHES,
            ..
        })
    ));
    let boxes = contract::compile("component App:\n  view:\n    box:\n      text \"Other text\"\n")
        .unwrap();
    for (plan, development, updates, expected) in [
        (&literal, false, false, "session"),
        (&extra, false, false, "transport"),
        (&literal, true, false, "transport"),
        (&literal, false, true, "transport"),
        (&boxes, false, false, "transport"),
    ] {
        let mut selected = Selected::for_build(&BuildAction::Link, development);
        selected.config.delivery_check = updates;
        let piece = selected.base_session(plan);
        let (_, registry) = register(
            &mut selected,
            plan,
            false,
            false,
            false,
            ("header", "registry"),
        );
        let archive = selected
            .archive(
                Path::new("/out"),
                Options {
                    development,
                    ..Options::release(false)
                },
                Path::new("/catalogue"),
                ("rust", "aarch64-apple-ios", piece),
                false,
            )
            .unwrap();
        assert!(archive.ends_with(format!("libexact_apple_{expected}.a")));
        assert_eq!(registry.contains(OPENS), expected == "session");
        assert_eq!(registry.contains("fixedTextRoot"), expected == "session");
    }
}

#[test]
fn only_macos_release_archives_merge_functions_and_tails() {
    let own = Selected::of(&BuildAction::LinkOwn(Own::Core));
    for (target, development, debug_info, merge, outline) in [
        ("aarch64-apple-darwin", false, true, true, true),
        ("aarch64-apple-darwin", false, false, true, true),
        ("x86_64-apple-darwin", false, true, true, false),
        ("aarch64-apple-darwin", true, false, false, false),
        ("aarch64-apple-ios", false, false, false, false),
        ("aarch64-apple-ios-sim", false, false, false, false),
    ] {
        let mut plan = own.ios_plan(development, ("rust-native", target, "inputs"), true);
        plan.appkit_host = target.ends_with("-darwin");
        plan.debug_info = debug_info;
        let args = core_archive_recipe("out", &plan, Some("links.rs")).unwrap();
        for (flag, expected) in [
            ("-Cpasses=mergefunc", merge),
            ("-Cllvm-args=-mergefunc-use-aliases", merge),
            ("-Cllvm-args=-tail-merge-size=2", merge),
            ("-Cllvm-args=-enable-machine-outliner=always", outline),
            ("-Cllvm-args=-machine-outliner-reruns=2", outline),
        ] {
            let count = args
                .iter()
                .filter(|arg| arg.starts_with("build.rustflags="))
                .map(|arg| arg.matches(&format!("'{flag}'")).count())
                .sum::<usize>();
            assert_eq!(count, usize::from(expected), "{flag} in {args:?}");
        }
    }
}
