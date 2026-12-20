use super::recipe_runner::jobs_for;
use super::recipe_runner::run;
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
struct Activity {
    active: BTreeSet<String>,
    started: BTreeMap<String, usize>,
    jobs: usize,
    peak: usize,
    first_wave: bool,
}

fn check(groups: usize, bound: usize, running: usize) -> Result<()> {
    let entries = (0..groups)
        .flat_map(|group| {
            (0..2).map(move |within| Entry {
                args: strings(&["--target-dir", &format!("target/group-{group}")]),
                archive: PathBuf::new(),
                key: within.to_string(),
            })
        })
        .collect::<Vec<_>>();
    let (activity, wake) = (Mutex::new(Activity::default()), Condvar::new());
    let started = Instant::now();
    run(&entries, running, |entry, jobs| {
        let directory = flag(&entry.args, "--target-dir").unwrap().to_owned();
        let mut state = activity.lock().unwrap();
        assert!(
            state.active.insert(directory.clone()),
            "overlapping Cargo target"
        );
        let count = state.started.entry(directory.clone()).or_default();
        assert_eq!(
            entry.key,
            count.to_string(),
            "recipes in one target ran out of order"
        );
        *count += 1;
        state.jobs += jobs;
        state.peak = state.peak.max(state.jobs);
        if state.active.len() == running.min(groups) {
            state.first_wave = true;
            wake.notify_all();
        }
        let (mut state, _) = wake
            .wait_timeout_while(state, Duration::from_secs(2), |state| !state.first_wave)
            .unwrap();
        state.jobs -= jobs;
        state.active.remove(&directory);
        if !state.first_wave {
            return Err("independent recipes did not start concurrently".into());
        }
        Ok(())
    })?;
    let state = activity.into_inner().unwrap();
    eprintln!(
        "{groups} targets, {} recipes, {} peak Cargo jobs, {:?}",
        state.started.values().sum::<usize>(),
        state.peak,
        started.elapsed()
    );
    assert_eq!(state.started.len(), groups);
    assert!(state.started.values().all(|&count| count == 2));
    assert!(state.active.is_empty());
    if state.peak > bound {
        return Err("recipes exceeded the Cargo job bound".into());
    }
    Ok(())
}

#[test]
fn independent_recipe_targets_share_the_cargo_job_bound() {
    for groups in [4, 32] {
        check(groups, 6, 6).unwrap();
        assert_eq!(
            check(groups, 6, 7).unwrap_err().to_string(),
            "recipes exceeded the Cargo job bound"
        );
    }
}

#[test]
fn each_recipe_cargo_call_carries_its_share() {
    let jobs = |jobs| {
        let cargo = super::recipe_runner::cargo(jobs);
        let share = cargo
            .get_envs()
            .find(|(name, _)| *name == "CARGO_BUILD_JOBS")
            .map(|(_, value)| value.unwrap().to_str().unwrap().to_owned());
        share
    };
    assert_eq!(jobs(Some(3)).as_deref(), Some("3"));
    assert_eq!(jobs(None), None);
}

#[test]
fn cargo_jobs_respect_the_machine_and_cargo_limits() {
    for (value, result) in [
        ("default", 36),
        ("6", 6),
        ("100", 36),
        ("-4", 32),
        ("-100", 1),
    ] {
        assert_eq!(jobs_for(36, value).unwrap(), result);
    }
    for value in ["0", "", "2.5"] {
        assert!(jobs_for(36, value).is_err());
    }
}

#[test]
fn seeded_catalogue_refuses_inherited_rustflags() {
    const CHILD: &str = "EXACT_TEST_CATALOGUE_FLAGS";
    const DEVICE: &str = "CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS";
    const SIMULATOR: &str = "CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUSTFLAGS";
    if let Ok(name) = std::env::var(CHILD) {
        for (simulator, other) in [(false, SIMULATOR), (true, DEVICE)] {
            let error =
                Catalogue::load_with(simulator, |_| Err(std::io::Error::other("read inputs")))
                    .err()
                    .unwrap();
            if name == other {
                assert!(error.to_string().contains("read inputs"), "{error}");
            } else {
                assert!(
                    matches!(&error, Failure::Environment(message)
                    if message.contains(&format!("unset {name}"))),
                    "{error}"
                );
            }
        }
        return;
    }
    for name in ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", DEVICE, SIMULATOR] {
        let output = Command::new(std::env::current_exe().unwrap())
            .arg("seeded_catalogue_refuses_inherited_rustflags")
            .env_clear()
            .env(CHILD, name)
            .env(name, "-Cdebuginfo=0")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && log.contains("1 passed"),
            "{name} {log}"
        );
    }
}
