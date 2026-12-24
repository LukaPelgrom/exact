use exact_apple_tool::{
    build::{self, Options},
    simulator::simctl,
    Result,
};
use serde::Deserialize;
use std::fs;

#[derive(Debug, Deserialize)]
struct Reading {
    applied: bool,
    commands: usize,
    #[serde(default = "one_acknowledgement")]
    acknowledgements: usize,
    checks: usize,
    reports: Vec<usize>,
    micros: f64,
    duplicated: Option<bool>,
    back_deliveries: usize,
    guard_checks: usize,
    guard_updates: usize,
    guard_rows: usize,
    guard_stack: usize,
    guard_retained: usize,
    guard_micros: f64,
    pop_visits: usize,
    pop_attachments: usize,
    pop_removed_attachments: usize,
    pop_layer_reads: usize,
    pop_retire_micros: f64,
    guard_pop_ms: u32,
    pop_staged: usize,
}

fn one_acknowledgement() -> usize {
    1 // A reading written by the selected acknowledgement records one call.
}

fn within_bound(readings: &[Reading], retained: usize) -> Result<()> {
    for row in readings {
        eprintln!("dialog commands with {retained} retained rows: {row:?}");
        if !row.applied || row.checks != row.commands || !row.micros.is_finite() {
            return Err(
                format!("dialog command work exceeds the returned commands: {row:?}").into(),
            );
        }
    }
    let changed: Vec<_> = readings.iter().filter(|row| row.commands != 0).collect();
    if changed.len() != 2 || changed.iter().any(|row| row.commands != 1) {
        return Err(format!("expected one ShowModal and one Close: {changed:?}").into());
    }
    let quiet = readings
        .iter()
        .filter(|row| row.commands == 0)
        .collect::<Vec<_>>();
    if quiet.is_empty() || quiet.iter().any(|row| !row.reports.is_empty()) {
        return Err("expected zero stack publications on the quiet revisions".into());
    }
    if changed[0].reports != [1] || changed[1].reports != [0] {
        return Err("the open stack was never reported in presentation order".into());
    }
    Ok(())
}

fn within_guard_bound(readings: &[Reading], retained: usize) -> Result<()> {
    let largest = readings.iter().map(|r| r.guard_retained).max();
    if largest != Some(retained) {
        return Err(format!("expected {retained} retained visits, saw {largest:?}").into());
    }
    for row in readings {
        eprintln!(
            "Back guards at {retained} visits: {} checks, {} updates, {} changed rows, {:.3} µs",
            row.guard_checks, row.guard_updates, row.guard_rows, row.guard_micros
        );
        if row.guard_checks > row.guard_rows || row.guard_updates > row.guard_checks {
            return Err(format!("back guards inspected retained entries: {row:?}").into());
        }
        if row.pop_visits > 1
            || row.pop_attachments != row.pop_removed_attachments
            || row.pop_layer_reads > 16 * row.pop_removed_attachments
        {
            return Err(format!("Back pop repeated its retirement checks: {row:?}").into());
        }
    }
    let expected_updates = 4;
    let updates = readings.iter().map(|row| row.guard_updates).sum::<usize>();
    if updates != expected_updates
        || !readings
            .iter()
            .any(|row| row.guard_rows == 0 && row.guard_checks == 0)
    {
        return Err(format!(
            "expected {expected_updates} bit changes and a quiet revision: {readings:?}"
        )
        .into());
    }
    if !readings.iter().any(|row| {
        row.guard_retained == retained
            && row.guard_rows == 1
            && row.guard_checks == 1
            && row.guard_updates == 1
            && row.guard_stack == 0
    }) {
        return Err(format!("clearing a guard reconciled its retained stack: {readings:?}").into());
    }
    let animated: Vec<_> = readings
        .iter()
        .filter(|row| row.guard_pop_ms != 0)
        .collect();
    if animated.len() != 1 {
        return Err(format!("expected one animated UIKit pop, saw {animated:?}").into());
    }
    let pop = animated[0];
    if pop.pop_visits != 1 || pop.pop_attachments == 0 || pop.pop_layer_reads == 0 {
        return Err(format!("Back pop did not retire the outgoing content: {pop:?}").into());
    }
    eprintln!(
        "UIKit pop at {retained} visits: {} ms, {} retired visit, {} checks for {} removed attachments, {} layer reads, {:.3} µs",
        pop.guard_pop_ms, pop.pop_visits, pop.pop_attachments, pop.pop_removed_attachments, pop.pop_layer_reads, pop.pop_retire_micros
    );
    Ok(())
}

#[test]
#[ignore = "runs ordinary dialog products on a dedicated simulator"]
fn ordinary_dialog_commands_follow_the_applied_publication() -> Result<()> {
    check_dialog_commands(false, false)
}

#[test]
#[ignore = "runs image dialog products on a dedicated simulator"]
fn image_dialog_commands_follow_the_applied_publication() -> Result<()> {
    check_dialog_commands(true, false)
}

#[test]
#[ignore = "runs image dialog products with optional inputs on a dedicated simulator"]
fn image_dialog_commands_with_a_clock_and_scroller() -> Result<()> {
    check_dialog_commands(true, true)
}

pub(super) fn guard_only_sources() -> Result<(&'static str, String, String)> {
    let source = include_str!("guard_only.contract");
    let image = super::products::replace_once(
        source,
        "            text (allow ? \"Allowed\" : \"Held\")",
        "            text (allow ? \"Allowed\" : \"Held\")\n            image \"symbol:sf/star.fill\" width=8 height=8",
    )?;
    let stock = super::products::replace_once(source, " navigationBack=\"back\"", "")?;
    Ok((source, image, stock))
}

#[test]
#[ignore = "compares guard-only Back and UIKit's stock slide on an owned simulator"]
fn guard_only_back_and_swipe_match_both_publications() -> Result<()> {
    let started = std::time::Instant::now();
    let scratch = super::Scratch::create()?;
    let (source, image, stock) = guard_only_sources()?;
    build::prebuild(true)?;
    // The hidden route selects native navigation chrome even in the stock copy.
    let check_archive = |map: &str, name: &str, piece: &str| -> Result<()> {
        let archive =
            format!("/rust-native/aarch64-apple-ios-sim/release/libexact_apple_{piece}.a(");
        if !map.contains(&archive) {
            return Err(format!("{name} must link the native {piece} catalogue").into());
        }
        Ok(())
    };
    let mut profiles = Vec::new();
    let mut products = Vec::new();
    for (carrier, fixture) in [("ordinary", source), ("image", image.as_str())] {
        let source = scratch.0.join(format!("{carrier}.contract"));
        fs::write(&source, fixture).map_err(|error| error.to_string())?;
        for development in [true, false] {
            let mode = if development {
                "development"
            } else {
                "release"
            };
            let name = format!("guard-only-{carrier}-{mode}");
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                &name,
                &source,
            )?;
            let map = product.bundle.parent().unwrap().join("link.map");
            let map = fs::read(map).map_err(|error| error.to_string())?;
            let map = String::from_utf8_lossy(&map);
            if !map.contains("GuardedNavigationController") {
                return Err(format!("{name} must link its guarded navigation controller").into());
            }
            let piece = if carrier == "image" {
                "images_shown"
            } else {
                "shown"
            };
            check_archive(&map, &name, piece)?;
            if carrier == "ordinary" && development {
                for seed in ["premature-pop", "swipe", "no-animation", "stale-action"] {
                    profiles.push((format!("guard-only-{seed}"), product.identifier.clone()));
                }
            }
            profiles.push((name, product.identifier.clone()));
            products.push(product);
        }
    }
    let stock_source = scratch.0.join("stock.contract");
    fs::write(&stock_source, stock).map_err(|error| error.to_string())?;
    let stock = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "stock-back",
        &stock_source,
    )?;
    let map = stock.bundle.parent().unwrap().join("link.map");
    let map = fs::read(map).map_err(|error| error.to_string())?;
    let map = String::from_utf8_lossy(&map);
    check_archive(&map, "stock-back", "shown")?;
    if map.contains("GuardedNavigationController") {
        return Err("stock Back must link a plain UINavigationController".into());
    }
    profiles.push(("stock-back".into(), stock.identifier.clone()));
    products.push(stock);
    let device = exact_session_ios::IsolatedSimulator::create(
        &scratch.0,
        "guard-only-back",
        &scratch.0,
        &products[0].identifier,
    )?;
    for product in products {
        super::journey::install(device.id(), &product.bundle)?;
    }
    let profiles: Vec<_> = profiles
        .iter()
        .map(|(name, id)| (name.as_str(), id.as_str()))
        .collect();
    let result = super::journey::check(device.id(), &profiles, &scratch.0);
    drop(device);
    eprintln!(
        "NAVIGATION FORMS GUARD DURATION: {:.3} s",
        started.elapsed().as_secs_f64()
    );
    result
}

#[test]
#[ignore = "compares guarded Back pixels on a dedicated simulator"]
fn guarded_back_matches_stock_frames() -> Result<()> {
    let scratch = super::Scratch::create()?;
    build::prebuild(true)?;
    let source = super::products::guarded_source(&scratch.0, 8)?;
    let device = exact_session_ios::IsolatedSimulator::create(
        &scratch.0,
        "guarded-back-frames",
        &scratch.0,
        "org.exact.skeleton.back-guards-8",
    )?;
    let release = super::products::guard_product(&source, 8, false)?;
    let development = super::products::guard_product(&source, 8, true)?;
    for product in [&release, &development] {
        super::journey::install(device.id(), &product.bundle)?;
    }
    super::journey::check(
        device.id(),
        &[
            ("back-8-release", &release.identifier),
            ("back-8-guard-control", &development.identifier),
            ("pop-photo-seed", &development.identifier),
            ("pop-backing-seed", &development.identifier),
        ],
        &scratch.0,
    )
}

#[test]
#[ignore = "moves a retained guarded visit on an owned simulator"]
fn guarded_visits_move_between_outlets() -> Result<()> {
    let scratch = super::Scratch::create()?;
    build::prebuild(true)?;
    let source = scratch.0.join("moved-guard.contract");
    fs::write(&source, include_str!("moved_guard.contract")).map_err(|error| error.to_string())?;
    let device = exact_session_ios::IsolatedSimulator::create(
        &scratch.0,
        "guarded-outlets",
        &scratch.0,
        "org.exact.skeleton.moved-guard",
    )?;
    let product = |development| {
        build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "moved-guard",
            &source,
        )
    };
    let release = product(false)?;
    let development = product(true)?;
    for product in [&release, &development] {
        super::journey::install(device.id(), &product.bundle)?;
    }
    let profiles = [
        ("moved-release", release.identifier.as_str()),
        ("moved-development", development.identifier.as_str()),
        ("moved-seed", development.identifier.as_str()),
    ];
    let directory = simctl(&[
        "get_app_container",
        device.id(),
        &development.identifier,
        "data",
    ])?;
    let journey = super::journey::check(device.id(), &profiles, &scratch.0);
    let mut failures = Vec::new();
    if let Err(error) = journey {
        failures.push(error.to_string());
    }
    for (name, _) in profiles.iter().skip(1) {
        let witness = std::path::Path::new(&directory)
            .join("Documents")
            .join(name);
        let result = (|| -> Result<()> {
            let contents = fs::read(&witness).map_err(|e| format!("read {witness:?}: {e}"))?;
            let rows: Vec<Reading> =
                serde_json::from_slice(&contents).map_err(|e| e.to_string())?;
            let guarded = rows.iter().map(|row| row.guard_updates).sum::<usize>();
            let staged = rows.iter().map(|row| row.pop_staged).sum::<usize>();
            eprintln!("Guarded visit moves: {guarded} guard updates, {staged} staged pops");
            if guarded == 0 || staged != usize::from(*name == "moved-seed") {
                return Err(
                    format!("{name}: a retained visit must move without an animated pop").into(),
                );
            }
            Ok(())
        })();
        if let Err(error) = result {
            failures.push(error.to_string());
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[test]
#[ignore = "counts removal work and refuses duplicate checks on an owned simulator"]
fn guarded_pop_retirement_checks_use_removed_attachments() -> Result<()> {
    let scratch = super::Scratch::create()?;
    build::prebuild(true)?;
    let device = exact_session_ios::IsolatedSimulator::create(
        &scratch.0,
        "guarded-retirement",
        &scratch.0,
        "org.exact.skeleton.back-guards",
    )?;
    let mut profiles = Vec::new();
    let mut witnesses = Vec::new();
    for retained in [8, 64] {
        let source = super::products::guarded_source(&scratch.0, retained)?;
        let product = super::products::guard_product(&source, retained, true)?;
        super::journey::install(device.id(), &product.bundle)?;
        let directory = simctl(&[
            "get_app_container",
            device.id(),
            &product.identifier,
            "data",
        ])?;
        let documents = std::path::Path::new(&directory).join("Documents");
        for (profile, mode) in [
            ("work-control", "guard-control"),
            (
                "duplicates-pop-attachment-check",
                "duplicates-pop-attachment-check",
            ),
        ] {
            let name = format!("back-{retained}-{profile}");
            witnesses.push((retained, mode, documents.join(&name)));
            profiles.push((name, product.identifier.clone()));
        }
    }
    let profiles: Vec<_> = profiles
        .iter()
        .map(|(name, id)| (name.as_str(), id.as_str()))
        .collect();
    super::journey::check(device.id(), &profiles, &scratch.0)?;
    let failures: Vec<_> = witnesses
        .into_iter()
        .filter_map(|(retained, mode, path)| {
            check_witness(retained, mode, &path)
                .err()
                .map(|error| format!("{mode}, {retained} retained: {error}"))
        })
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

pub(super) fn unselected_source(retained: usize) -> Result<String> {
    super::products::replace_once(
        include_str!("unselected_dialog_features.contract"),
        "range(8)",
        &format!("range({retained})"),
    )
}

pub(super) fn dialog_source(companion: bool, clock: bool, retained: usize) -> Result<String> {
    use super::products::replace_once;
    let mut source = replace_once(
        include_str!("dialog_commands.contract"),
        "range(8)",
        &format!("range({retained})"),
    )?;
    if companion {
        source = replace_once(
            &source,
            "      text `Quiet ${quiet}`",
            "      image \"symbol:sf/star.fill\" width=8 height=8\n      text `Quiet ${quiet}`",
        )?;
    }
    if clock {
        source = replace_once(
            &source,
            "  view:\n",
            "  task later when quiet == 999:\n    after(1000, idleClose)\n  view:\n",
        )?;
        source = replace_once(
            &source,
            "      column height=20 overflow=\"hidden\"",
            "      scroll height=20 width=\"100%\" overflow=\"hidden\"",
        )?;
    }
    if retained == 64 {
        source = replace_once(
            &source,
            "closedby=\"any\" role=\"alertdialog\" aria-label=\"Discard changes?\":\n",
            "closedby=\"closerequest\" role=\"alertdialog\" aria-label=\"Discard changes?\":\n        text \"Your draft will be cleared.\"\n",
        )?;
    }
    Ok(source)
}

fn check_dialog_commands(companion: bool, clock: bool) -> Result<()> {
    let scratch = super::Scratch::create()?;
    build::prebuild(true)?;
    let mut profiles = Vec::new();
    let mut witnesses = Vec::new();
    let device = exact_session_ios::IsolatedSimulator::create(
        &scratch.0,
        "dialog-commands",
        &scratch.0,
        "org.exact.skeleton.dialog-commands",
    )?;
    let install = |product: &build::Product| super::journey::install(device.id(), &product.bundle);
    let documents = |product: &build::Product| {
        simctl(&[
            "get_app_container",
            device.id(),
            &product.identifier,
            "data",
        ])
        .map(|path| std::path::PathBuf::from(path).join("Documents"))
    };
    for retained in [8, 64] {
        let source = scratch.0.join(format!("retained-{retained}.contract"));
        fs::write(&source, dialog_source(companion, clock, retained)?)
            .map_err(|error| error.to_string())?;
        for development in [false, true] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                &format!("dialog-commands-{retained}"),
                &source,
            )?;
            install(&product)?;
            let modes: &[&str] = if development && clock {
                &["control", "walks-retained-dialog-nodes"]
            } else if development {
                &[
                    "control",
                    "presents-dialog-twice",
                    "drops-dialog-command",
                    "ignores-dialog-close",
                    "keeps-dialog-stack-private",
                    "presents-dialog-before-apply",
                    "walks-retained-dialog-nodes",
                    "wrong-base",
                ]
            } else {
                &["release"]
            };
            if development && !clock && retained == 8 {
                profiles.push(("input-holds-dialog-ack".into(), product.identifier.clone()));
                profiles.push((
                    "input-dispatches-before-dialog-ack".into(),
                    product.identifier.clone(),
                ));
                profiles.push((
                    "stack-empties-dialog-stack-at-bridge".into(),
                    product.identifier.clone(),
                ));
                let sort = "stack-sorts-dialog-stack";
                profiles.push((sort.into(), product.identifier.clone()));
                profiles.push((
                    "stack-dismisses-covered-dialog-directly".into(),
                    product.identifier.clone(),
                ));
                for mode in ["stack-control", sort] {
                    witnesses.push((retained, mode, documents(&product)?.join(mode)));
                }
            }
            for mode in modes {
                let name = format!("dialogs-{retained}-{mode}");
                if development {
                    witnesses.push((retained, *mode, documents(&product)?.join(&name)));
                }
                profiles.push((name, product.identifier.clone()));
            }
        }
    }
    if companion && !clock {
        for retained in [8, 64] {
            let source = super::products::guarded_source(&scratch.0, retained)?;
            for development in [false, true] {
                let product = super::products::guard_product(&source, retained, development)?;
                install(&product)?;
                let modes: &[&str] = if development {
                    &[
                        "guard-control",
                        "walks-retained-back-guards",
                        "skips-guarded-pop-animation",
                        "rechecks-pop-content",
                        "duplicates-pop-attachment-check",
                        "pops-before-back-guard",
                    ]
                } else {
                    &["release"]
                };
                for mode in modes {
                    let name = format!("back-{retained}-{mode}");
                    if development && *mode != "pops-before-back-guard" {
                        witnesses.push((retained, *mode, documents(&product)?.join(&name)));
                    }
                    if retained == 8 && *mode == "guard-control" {
                        profiles.push(("pop-photo-seed".into(), product.identifier.clone()));
                        profiles.push(("pop-backing-seed".into(), product.identifier.clone()));
                        let duplicate = format!("back-{retained}-replays-completed-back");
                        for profile in [&name, &duplicate] {
                            witnesses.push((
                                retained,
                                "back-deliveries",
                                documents(&product)?.join(format!("deliveries-{profile}")),
                            ));
                        }
                        profiles.push((duplicate, product.identifier.clone()));
                    }
                    profiles.push((name, product.identifier.clone()));
                }
            }
        }
    }
    if companion && !clock {
        for retained in [8, 64] {
            let name = format!("unselected-{retained}-development");
            let variant = scratch.0.join(&name);
            fs::create_dir(&variant).map_err(|error| error.to_string())?;
            fs::write(
                variant.join("app.json"),
                r#"{"app":{"id":"org.exact.unselected-dialog-features","name":"Unselected dialog features"}}"#,
            )
            .map_err(|error| error.to_string())?;
            let source = variant.join("app.contract");
            fs::write(&source, unselected_source(retained)?).map_err(|error| error.to_string())?;
            let product = build::build_resident_from(&name, &variant.join("stamp"), &source)?;
            super::journey::install(device.id(), &product.bundle)?;
            let directory = simctl(&[
                "get_app_container",
                device.id(),
                &product.identifier,
                "data",
            ])?;
            let documents = std::path::Path::new(&directory).join("Documents");
            let seed = format!("unselected-{retained}-seed-development");
            for (profile, mode) in [(seed, "unselected-seed"), (name, "unselected")] {
                witnesses.push((retained, mode, documents.join(&profile)));
                profiles.push((profile, product.identifier.clone()));
            }
        }
    }
    let profiles: Vec<_> = profiles
        .iter()
        .map(|(name, id)| (name.as_str(), id.as_str()))
        .collect();
    let mut failures = Vec::new();
    if let Err(error) = super::journey::check(device.id(), &profiles, &scratch.0) {
        failures.push(error.to_string());
    }
    for (retained, mode, witness) in witnesses {
        if let Err(error) = check_witness(retained, mode, &witness) {
            failures.push(format!("{mode}, {retained} retained: {error}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn check_witness(retained: usize, mode: &str, witness: &std::path::Path) -> Result<()> {
    macro_rules! require {
        ($ok:expr, $($message:tt)+) => {
            if !$ok { return Err(format!($($message)+).into()); }
        };
    }
    let contents =
        fs::read(witness).map_err(|error| format!("read UIKit dialog witness: {error}"))?;
    if mode.starts_with("stack-") {
        let stack: Vec<[f64; 3]> =
            serde_json::from_slice(&contents).map_err(|error| error.to_string())?;
        for depth in [1.0, 3.0] {
            require!(
                stack.iter().any(|row| row[0] == depth),
                "missing stack depth {depth}"
            );
        }
        let mut excess = false;
        for [depth, work, micros] in stack {
            eprintln!("Dialog stack {mode} at {depth} entries: {work} visits in {micros:.3} µs");
            excess |= work > depth;
        }
        require!(
            excess == (mode == "stack-sorts-dialog-stack"),
            "stack reporting must transfer each open dialog once, and refuse the sorting seed"
        );
        return Ok(());
    }
    let readings: Vec<_> = serde_json::from_slice(&contents).map_err(|error| error.to_string())?;
    match mode {
        "guard-control" => within_guard_bound(&readings, retained)?,
        "back-deliveries" => {
            let delivered = readings.iter().map(|row| row.back_deliveries).max();
            eprintln!("Completed Back delivery count from {witness:?}: {delivered:?}");
            require!(
                delivered == Some(1),
                "one Back interaction must deliver once"
            );
        }
        "unselected-seed" => {
            let refused = readings
                .iter()
                .any(|row| row.acknowledgements != 0 && row.guard_checks != 0);
            require!(
                refused,
                "the unselected feature work seed escaped: {readings:?}"
            );
            eprintln!("Unselected resident work refused at {retained} rows: {readings:?}");
        }
        "unselected" => {
            require!(
                readings.len() >= 2,
                "cold and changed revisions need readings"
            );
            for row in readings {
                eprintln!("Unselected resident at {retained} rows: {row:?}");
                require!(
                    (row.acknowledgements, row.guard_checks) == (0, 0),
                    "unselected dialog and guard work: {row:?}"
                );
            }
        }
        "walks-retained-back-guards"
        | "skips-guarded-pop-animation"
        | "rechecks-pop-content"
        | "duplicates-pop-attachment-check" => {
            let expected = match mode {
                "walks-retained-back-guards" => "back guards inspected retained entries",
                "rechecks-pop-content" | "duplicates-pop-attachment-check" => {
                    "Back pop repeated its retirement checks"
                }
                _ => "expected one animated UIKit pop",
            };
            if mode == "duplicates-pop-attachment-check" {
                require!(
                    readings.iter().all(|row| row.pop_visits <= 1
                        && row.pop_layer_reads <= 16 * row.pop_attachments),
                    "the caller seed must still satisfy the previous bound"
                );
            }
            let error = within_guard_bound(&readings, retained)
                .err()
                .ok_or("Back guard seed escaped")?;
            require!(error.to_string().contains(expected), "{error}");
            eprintln!("{mode} refused: {error}");
        }
        "control" => within_bound(&readings, retained)?,
        "presents-dialog-twice" => {
            require!(
                readings
                    .iter()
                    .any(|row| row.commands == 1 && row.duplicated == Some(true)),
                "the duplicate seed did not present twice: {readings:?}"
            );
        }
        "presents-dialog-before-apply" => {
            require!(
                readings.iter().any(|row| !row.applied
                    && row.commands == 1
                    && row.checks == 1
                    && row.reports.is_empty()),
                "the early seed missed the unapplied target: {readings:?}"
            );
        }
        "wrong-base" => {
            require!(
                readings
                    .iter()
                    .all(|row| row.applied && row.commands == 0 && row.reports.is_empty()),
                "a refused delta leaked dialog state: {readings:?}"
            );
        }
        "keeps-dialog-stack-private" | "walks-retained-dialog-nodes" => {
            let expected = if mode == "keeps-dialog-stack-private" {
                "the open stack was never reported"
            } else {
                "dialog command work exceeds"
            };
            let error = within_bound(&readings, retained)
                .err()
                .ok_or("dialog seed escaped")?;
            require!(error.to_string().contains(expected), "{mode}: {error}");
            eprintln!("{mode} refused: {error}");
        }
        _ => {}
    }
    Ok(())
}
