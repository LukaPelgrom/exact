use exact_static_web::{build_with_cold_entries, Build, ColdEntries};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
};

const DRIVER: &str = "tests/cold-entries/compare.mjs";

fn fixture(app: &Path, source: &str) {
    fs::create_dir(app).unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Cold entries","app":{"id":"dev.exact.coldentries","name":"Cold entries"}}"#,
    )
    .unwrap();
}

fn bun(args: &[&str]) -> std::process::Output {
    Command::new("bun")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("Run the cold-entry comparison with Bun")
}

fn publish(app: &Path, out: &Path, development: bool, cold_entries: ColdEntries) -> Value {
    let result = build_with_cold_entries(
        &Build {
            app: app.into(),
            out: out.into(),
            development,
            fragment: None,
        },
        cold_entries,
    );
    if matches!(cold_entries, ColdEntries::Full) {
        assert!(
            result.result["regions"].is_null(),
            "The full publication of {} must include every route at startup",
            app.display()
        );
    }
    let mut files = result.result["files"].clone();
    if std::env::var_os("EXACT_COLD_ENTRY_EVIDENCE").is_some() {
        if let Some(files) = files.as_array_mut() {
            for file in files.iter_mut() {
                let path = file["file"].as_str().unwrap();
                if path.ends_with(".html") {
                    let html = fs::read_to_string(out.join(path)).unwrap();
                    file["cold"] = json!(html.contains("const regionDoor="));
                    file["routed"] = json!(html.contains("function stamp("));
                }
            }
        }
    }
    json!({
        "site": out,
        "ok": result.exit_code == 0,
        "errors": result.findings.iter().filter(|finding| finding.severity == exact_diag::Severity::Error)
            .map(|finding| &finding.message).collect::<Vec<_>>(),
        "files": files,
        "regions": result.result["regions"],
        "artifacts": result.artifacts
    })
}

#[test]
fn cold_entries_match_full_publications_in_chromium() {
    compare(false);
}

#[test]
fn cold_entry_browser_subset() {
    compare(true);
}

fn compare(subset: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = Command::new("bun")
        .arg(DRIVER)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("Start the cold-entry comparison with Bun");
    let mut readings = BufReader::new(driver.stdout.take().unwrap());
    let mut ready = String::new();
    readings.read_line(&mut ready).unwrap();
    let origin = ready
        .trim_end()
        .strip_prefix("COLD_ENTRY_RESOURCE_ORIGIN=")
        .expect("The comparison must start its resource server before building");
    let output = bun(&["tests/cold-entries/generate.mjs", origin]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut cases: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    if subset {
        cases.retain(|case| {
            case["findings"].as_array().unwrap().iter().any(|finding| {
                finding == "A5" || finding == "A3" && case["axes"]["read"] == "action-top"
            }) || case["axes"]["shallow"] == true && case["axes"]["home"] == "counter"
        });
        assert_eq!(cases.len(), 4, "The gate keeps all four witnesses");
    } else {
        assert_eq!(cases.len(), 52, "The comparison keeps the generated corpus");
    }
    let mut accepted = [0; 2];
    let mut builds = Vec::new();
    let default = if std::env::var_os("EXACT_COLD_ENTRY_BASELINE").is_some() {
        ColdEntries::CompareDeferred
    } else {
        ColdEntries::Automatic
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for stock in ["hello", "notes", "web-fixture", "forma-starter"]
        .into_iter()
        .filter(|_| !subset)
    {
        let app = root.join("apps").join(stock);
        for mode in ["release", "development"] {
            for (label, cold_entries) in [(true, default), (false, ColdEntries::Full)] {
                let key = format!("{stock}-{mode}-{label}");
                let result = publish(
                    &app,
                    &dir.path().join(&key),
                    mode == "development",
                    cold_entries,
                );
                builds.push(json!({"key":key,"result":result}));
            }
        }
    }
    for (i, case) in cases.iter_mut().enumerate() {
        let app = dir.path().join(format!("app-{i}"));
        fixture(&app, case["source"].as_str().unwrap());
        let pairs: Vec<_> = ["release", "development"]
            .into_iter()
            .enumerate()
            .map(|(mode_index, mode)| {
                let out = dir.path().join(format!("{i}-{mode}"));
                let cold = publish(&app, &out.join("default"), mode == "development", default);
                let full = publish(
                    &app,
                    &out.join("full"),
                    mode == "development",
                    ColdEntries::Full,
                );
                accepted[mode_index] += usize::from(full["ok"] == true);
                json!({"mode":mode,"cold":cold,"full":full})
            })
            .collect();
        case["publications"] = json!(pairs);
    }
    let original = cases[0]["source"].as_str().unwrap();
    let press = "    count = 2\n";
    assert_eq!(original.matches(press).count(), 1, "One seeded press write");
    let seed = dir.path().join("seed");
    fixture(&seed, &original.replace(press, "    count = 3\n"));
    let seed = publish(
        &seed,
        &dir.path().join("seed-site"),
        false,
        ColdEntries::Full,
    );
    let shallow = cases
        .iter()
        .position(|case| case["axes"]["shallow"] == true)
        .unwrap();
    let deferred = publish(
        &dir.path().join(format!("app-{shallow}")),
        &dir.path().join("seed-deferred"),
        false,
        ColdEntries::CompareDeferred,
    );
    let mut evidence = json!({"cases":cases,"stock":builds,"accepted":accepted,"seed":seed,"deferred":deferred,"shallow":shallow,"subset":subset});
    serde_json::to_writer(driver.stdin.take().unwrap(), &evidence).unwrap();
    if let Some(path) = std::env::var_os("EXACT_COLD_ENTRY_EVIDENCE").filter(|_| !subset) {
        evidence["route_fixtures"] = json!(route_fixtures(root, dir.path(), default));
        fs::write(path, serde_json::to_vec_pretty(&evidence).unwrap()).unwrap();
    }
    let mut output = String::new();
    readings.read_to_string(&mut output).unwrap();
    println!("{output}");
    let status = driver.wait().unwrap();
    assert!(
        status.success(),
        "Cold-entry browser check failed ({status})"
    );
}

fn route_fixtures(root: &Path, temporary: &Path, cold_entries: ColdEntries) -> Vec<Value> {
    let routes = std::env::var_os("EXACT_COLD_ENTRY_FIXTURES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("web/tests/routes"));
    let mut paths: Vec<_> = fs::read_dir(routes)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "contract"))
        .collect();
    paths.sort();
    let mut readings = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let app = temporary.join(format!("fixture-{index}"));
        fixture(&app, &fs::read_to_string(path).unwrap());
        let site = temporary.join(format!("fixture-{index}-site"));
        let result = publish(&app, &site, false, cold_entries);
        readings
            .push(json!({"fixture":path.file_name().unwrap().to_str().unwrap(), "result":result}));
    }
    readings
}

#[test]
#[ignore = "publishes fixtures for the route-loading browser tests"]
fn route_loading_publication() {
    let (app, out, development, deferred): (_, _, _, Option<bool>) =
        serde_json::from_str(&std::env::var("EXACT_ROUTE_LOADING_BUILD").unwrap()).unwrap();
    let policy = match deferred {
        None => ColdEntries::Automatic,
        Some(true) => ColdEntries::CompareDeferred,
        Some(false) => ColdEntries::Full,
    };
    let result = build_with_cold_entries(
        &Build {
            app,
            out,
            development,
            fragment: None,
        },
        policy,
    );
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    println!("ROUTE_LOADING_JSON={}", result.result);
    if std::env::var_os("EXACT_ROUTE_LOADING_ENVELOPE").is_some() {
        println!(
            "ROUTE_LOADING_ENVELOPE={}",
            serde_json::to_string(&result).unwrap()
        );
    }
}
