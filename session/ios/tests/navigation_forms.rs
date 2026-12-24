use exact_apple_tool::{root, Result};
use std::path::{Path, PathBuf};
#[path = "../../../apple/tool/tests/navigation_forms/commands.rs"]
mod commands;
#[path = "../../../apple/tool/tests/navigation_forms/journey.rs"]
mod journey;
#[path = "../../../apple/tool/tests/navigation_forms/products.rs"]
mod products;

#[test]
#[ignore = "stamps and links both simulator publications"]
fn navigation_forms_publications() -> Result<()> {
    let source = root().join("apps/navigation-forms");
    let out = root().join("target/skelios/navigation-forms-publications");
    let products::Products {
        development,
        release,
    } = products::build_both(&source, &out);
    let failures: Vec<_> = [
        ("development", development.map(|p| p.bundle.clone())),
        ("release", release.map(|p| p.bundle)),
    ]
    .into_iter()
    .filter_map(|(name, result)| match result {
        Ok(bundle) => {
            eprintln!("{name} built {}", bundle.display());
            None
        }
        Err(error) => Some(format!("{name}: {error}")),
    })
    .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[path = "support/navigation_forms.rs"]
mod conformance;
#[path = "support/witness.rs"]
mod witnesses;

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn create() -> Result<Self> {
        Self::named("exact-forms")
    }

    fn named(name: &str) -> Result<Self> {
        let path = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir(&path).map_err(|error| format!("create test directory: {error}"))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

mod dialogs {
    #[test]
    #[ignore = "drives the UIKit journey on an owned iOS simulator"]
    fn uikit_presents_an_acknowledged_action_dialog() -> exact_apple_tool::Result<()> {
        super::navigation_forms_host_conforms()
    }
}

fn navigation_forms_host_conforms() -> Result<()> {
    const OVERRIDE: &str = "EXACT_TEST_BOOTED_SIMULATOR";
    const ABSENT_DEVICE: &str = "00000000-0000-0000-0000-000000000000";
    if std::env::var(OVERRIDE).as_deref() != Ok(ABSENT_DEVICE) {
        let child = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .args([
                "--ignored",
                "--exact",
                "dialogs::uikit_presents_an_acknowledged_action_dialog",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(OVERRIDE, ABSENT_DEVICE)
            .output()
            .map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&child.stdout);
        print!("{stdout}");
        eprint!("{}", String::from_utf8_lossy(&child.stderr));
        if child.status.success() && stdout.contains("1 passed; 0 failed;") {
            return Ok(());
        }
        return Err(format!(
            "isolated journey with a missing override exited {}",
            child.status
        )
        .into());
    }

    use exact_session_host::{Answered, Host, Record};
    use exact_session_ios::IsolatedSimulator;

    let scratch = Scratch::create()?;
    let source = scratch.0.join("counted-source");
    products::counted_source(&root().join("apps/navigation-forms"), &source)?;
    let session = "navigation-forms";
    let development_id =
        "org.exact.skeleton.com.exact.navigation-forms.development.navigation-forms";
    let device = IsolatedSimulator::create(&scratch.0, session, &source, development_id)?;
    check_publications(
        device,
        &source,
        &scratch.0,
        |device, fixtures| {
            let product = products::build_release(&source)?;
            journey::install(device.id(), &product.bundle)?;
            let seed = fixture_path(&fixtures.seeded)
                .and_then(products::seeded_release)
                .map(|product| (product.identifier, product.bundle));
            let plain = fixture_path(&fixtures.without_submit)
                .and_then(products::without_submit_release)
                .map(|product| (product.identifier, product.bundle));
            observe(
                device.id(),
                "release",
                &product.identifier,
                seed,
                plain,
                &scratch.0,
            )
        },
        |device, fixtures| {
            let start = std::time::Instant::now();
            let mut host = device.launch(session, &source, &scratch.0)?;
            let conformance = conformance::check(
                &mut host,
                &source,
                &scratch.0.join("reference"),
                &scratch.0.join(session),
            );
            let duration = start.elapsed().as_secs_f64();
            eprintln!("Navigation and Forms conformance: {duration:.3} s, {conformance:?}");
            let device = host.device_id().ok_or("resident has no simulator")?;
            let seed = fixture_path(&fixtures.seeded)
                .and_then(|path| {
                    products::seeded_development(path, &scratch.0.join("seed-stamped"))
                })
                .map(|product| (product.identifier.clone(), product.bundle.clone()));
            let plain = fixture_path(&fixtures.without_submit)
                .and_then(|path| {
                    products::build_development(
                        "navigation-forms-without-submit",
                        path,
                        &scratch.0.join("plain-stamped"),
                    )
                })
                .map(|product| (product.identifier.clone(), product.bundle.clone()));
            let journey = observe(
                device,
                "development",
                development_id,
                seed,
                plain,
                &scratch.0,
            );
            let close = host
                .send(Record::Close)
                .result
                .map_err(|e| e.message.clone())
                .and_then(|answer| match answer {
                    Answered::Closed => Ok(()),
                    other => Err(format!("close: {other:?}")),
                });
            report([
                ("conformance", conformance.map_err(Into::into)),
                ("outside journey", journey),
                ("close", close.map_err(Into::into)),
            ])
        },
    )
}

fn observe(
    device: &str,
    name: &str,
    identifier: &str,
    seed: Result<(String, std::path::PathBuf)>,
    plain: Result<(String, std::path::PathBuf)>,
    out: &std::path::Path,
) -> Result<()> {
    let install = |(identifier, bundle): (String, std::path::PathBuf)| {
        journey::install(device, &bundle)?;
        Ok(identifier)
    };
    let seed = seed.and_then(install);
    let plain = plain.and_then(install);
    let seed_name = format!("seed-{name}");
    let plain_name = format!("without-submit-{name}");
    let mut profiles = vec![(name, identifier)];
    if let Ok(identifier) = &seed {
        profiles.push((&seed_name, identifier));
    }
    if let Ok(identifier) = &plain {
        profiles.push((&plain_name, identifier));
    }
    let frames = (|| -> Result<_> {
        let source = products::guarded_source(out, 8)?;
        let product = products::guard_product(&source, 8, name == "development")?;
        install((product.identifier, product.bundle))
    })();
    if let Ok(identifier) = &frames {
        let profile = if name == "development" {
            "frames-development"
        } else {
            "frames-release"
        };
        profiles.push((profile, identifier));
    }
    let journey = journey::check(device, &profiles, &out.join(format!("observer-{name}")));
    report([
        ("guarded Back publication", frames.map(drop)),
        ("outside journey", journey),
        ("seed publication", seed.map(drop)),
        ("publication without submit", plain.map(drop)),
    ])
}

struct Fixtures {
    seeded: Result<PathBuf>,
    without_submit: Result<PathBuf>,
}

fn fixture_path(generated: &Result<PathBuf>) -> Result<&Path> {
    generated
        .as_deref()
        .map_err(|error| error.to_string().into())
}

fn check_publications<D>(
    device: D,
    source: &Path,
    out: &Path,
    release: impl FnOnce(&D, &Fixtures) -> Result<()>,
    development: impl FnOnce(D, &Fixtures) -> Result<()>,
) -> Result<()> {
    let seed = out.join("seed-source");
    let without_submit = out.join("without-submit");
    let fixtures = Fixtures {
        seeded: products::seeded_source(source, &seed).map(|()| seed),
        without_submit: products::without_submit_source(source, &without_submit)
            .map(|()| without_submit),
    };
    let release = release(&device, &fixtures);
    let development = development(device, &fixtures);
    report([("release", release), ("development", development)])
}

fn report<const N: usize>(checks: [(&str, Result<()>); N]) -> Result<()> {
    let mut failures = Vec::new();
    for (name, result) in checks {
        match result {
            Ok(()) => eprintln!("{name}: passed"),
            Err(error) => {
                let failure = format!("{name}: {error}");
                eprintln!("{failure}");
                failures.push(failure);
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

#[test]
fn app_and_dialog_seeds_match_and_compile() -> Result<()> {
    let scratch = Scratch::named("exact-forms-seeds")?;
    let [counted, seeded, without_submit] =
        ["counted", "seeded", "without-submit"].map(|name| scratch.0.join(name));
    products::counted_source(&root().join("apps/navigation-forms"), &counted)?;
    products::seeded_source(&counted, &seeded)?;
    products::without_submit_source(&counted, &without_submit)?;
    for app in [counted, seeded, without_submit] {
        contract::compile_path(&app.join("app.contract")).map_err(|error| error.to_string())?;
    }

    let compile = |name: &str, source: &str| {
        contract::compile_path_source(&scratch.0.join(name), source)
            .map(drop)
            .map_err(|error| error.to_string())
    };
    let (ordinary, image, stock) = commands::guard_only_sources()?;
    compile("ordinary.contract", ordinary)?;
    compile("image.contract", &image)?;
    compile("stock.contract", &stock)?;
    for retained in [8, 64] {
        let guarded = products::guarded_source(&scratch.0, retained)?;
        contract::compile_path(&guarded).map_err(|error| error.to_string())?;
        compile(
            &format!("unselected-{retained}.contract"),
            &commands::unselected_source(retained)?,
        )?;
        for (companion, clock) in [(false, false), (true, false), (true, true)] {
            let dialogs = commands::dialog_source(companion, clock, retained)?;
            compile(
                &format!("dialogs-{companion}-{clock}-{retained}.contract"),
                &dialogs,
            )?;
        }
    }
    Ok(())
}

#[test]
fn a_refused_publication_or_fixture_leaves_both_journeys_observable() -> Result<()> {
    use std::cell::Cell;

    let scratch = Scratch::create()?;
    let source = root().join("apps/navigation-forms");
    let counted = scratch.0.join("counted");
    products::counted_source(&source, &counted)?;
    for refused in ["development", "release"] {
        let attempts = [Cell::new(0), Cell::new(0)];
        let observe = |name, attempt: &Cell<usize>| {
            attempt.set(attempt.get() + 1);
            if name == refused {
                Err(format!("{name} launch refused").into())
            } else {
                Ok(())
            }
        };
        let result = check_publications(
            (),
            &counted,
            &scratch.0,
            |_, _| observe("release", &attempts[1]),
            |_, _| observe("development", &attempts[0]),
        );
        assert_eq!(attempts.map(Cell::into_inner), [1, 1], "{refused}");
        assert!(result.unwrap_err().to_string().contains(refused));
    }

    let attempts = [Cell::new(0), Cell::new(0)];
    let observe = |attempt: &Cell<usize>, fixtures: &Fixtures| {
        attempt.set(attempt.get() + 1);
        assert!(fixtures.seeded.is_ok());
        fixture_path(&fixtures.without_submit).map(drop)
    };
    let report = check_publications(
        (),
        &source,
        &scratch.0,
        |_, fixtures| observe(&attempts[1], fixtures),
        |_, fixtures| observe(&attempts[0], fixtures),
    )
    .unwrap_err()
    .to_string();
    assert_eq!(attempts.map(Cell::into_inner), [1, 1], "{report}");
    assert!(report.contains("release: seed anchor"), "{report}");
    assert!(report.contains("development: seed anchor"), "{report}");
    assert_eq!(report.matches("matched 0 times").count(), 2, "{report}");
    Ok(())
}
