//! The check, the build and the runner agree on every app (LLP 1271.000 D3).
#![cfg(feature = "standard")]
use exact_windows_api::{admit, describe, encode, scrolling, Art, Runner};
use exact_windows_app::{check, request, Request};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

fn apps(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() && name != "fixtures" && name != "target" && name != "node_modules" {
            if path.join("app.contract").is_file() {
                found.push(path.clone());
            }
            apps(&path, found);
        }
    }
}

/// What the runner performs today. Add an app with the change that completes it.
const ACCEPTED: &[(&str, Runner)] = &[
    ("apple-alerts", Runner::Standard),
    ("apple-appearance", Runner::Standard),
    ("apple-fields", Runner::Standard),
    ("apple-images", Runner::Standard),
    ("apple-list", Runner::Standard),
    ("apple-navigation", Runner::Standard),
    ("apple-tabs", Runner::Standard),
    ("apple-text", Runner::Plain),
    ("apple-vectors", Runner::Standard),
    ("forma-starter", Runner::Standard),
    ("hello", Runner::Plain),
    ("navigation-forms", Runner::Standard),
    ("notes", Runner::Standard),
    ("product-tabs", Runner::Standard),
    ("studio", Runner::Standard),
    ("tier2-text", Runner::Plain),
];

/// The app's name and program, if Windows accepts it. A fixture has neither.
fn accepted(root: &Path, dir: &Path) -> Option<(String, Runner)> {
    let compiled = contract::CompileSession::new()
        .compile_path_ported_for_target(&dir.join("app.contract"), "windows");
    let Ok(contract::PortCompiled::Ordinary(mut plan, map)) = compiled else {
        return None;
    };
    let name = dir.strip_prefix(root).unwrap().to_str().unwrap();
    let name = name.replace('\\', "/");
    let fixture = name.starts_with("web-fixture");
    let app = describe(dir, false).unwrap_or_default();
    map.select_scroll_views(&mut plan, |plan| scrolling(plan, &app));
    let packed = admit(&plan, &app).and_then(|runner| Ok((runner, Art::collect(dir, &plan)?)));
    match packed {
        Ok((runner, art)) => {
            // Only the CLI compiles app.ts. tests/script.rs runs one.
            if runner != Runner::Script {
                let bytes = encode(&app, &plan, &art).unwrap();
                check(&bytes, runner).unwrap_or_else(|e| panic!("{name}: {e}"));
            }
            (!fixture).then_some((name, runner))
        }
        Err(refusals) => {
            if !fixture && std::env::var_os("CENSUS").is_some() {
                for refusal in refusals {
                    println!("{name}\t{}", refusal.message);
                }
            }
            None
        }
    }
}

#[test]
fn seeded_every_accepted_app_also_passes_the_runner() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps");
    let mut found = Vec::new();
    apps(&root, &mut found);
    assert!(found.len() > 30, "found {} apps", found.len());
    let next = AtomicUsize::new(0);
    let work = || {
        let dirs = std::iter::from_fn(|| found.get(next.fetch_add(1, Ordering::Relaxed)));
        dirs.filter_map(|dir| accepted(&root, dir))
            .collect::<Vec<_>>()
    };
    let mut names: Vec<_> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        let done = workers.into_iter().map(|worker| worker.join().unwrap());
        done.flatten().collect()
    });
    names.sort();
    let expected: Vec<_> = ACCEPTED.iter().map(|&(n, r)| (n.to_owned(), r)).collect();
    assert_eq!(names, expected);
}

#[test]
fn the_command_line_takes_one_known_request() {
    let ask = |args: &[&str]| request(args.iter().map(Into::into));
    let named = |name: &str| Some(name.into());
    assert_eq!(ask(&[]), Ok((Request::Open, None)));
    assert_eq!(ask(&["--dev"]), Ok((Request::Dev, None)));
    assert_eq!(ask(&["--dev", "a b"]), Ok((Request::Dev, named("a b"))));
    assert_eq!(ask(&["--verify", "x"]), Ok((Request::Verify, named("x"))));
    assert!(ask(&["--protocol", "x"]).is_err());
    assert!(ask(&["--verify", "x", "y"]).is_err());
    assert!(ask(&["app.plan"]).unwrap_err().contains("--verify"));
}
