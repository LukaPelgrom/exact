//! The CLI's diagnostic ids, run from their fixtures: each failing command
//! produces exactly the fixture's record, from a verb whose row lists it, in
//! an envelope its schema accepts; each repaired command passes. Run with
//! `EXACT_BLESS=1` to write the records the CLI now produces.

#[path = "support/android.rs"]
mod android;

mod support;

use std::collections::BTreeSet;

use exact_diag::catalog::{Entry, ENTRIES};
use exact_op::{Envelope, Verdict};
use serde_json::Value;
use support::{validate, Scratch};

fn run(line: &str, files: &[(&str, &[u8])]) -> Envelope {
    let scratch = Scratch::new(files);
    let args: Vec<String> = line.split_whitespace().skip(1).map(String::from).collect();
    exact_cli::run(&args, &scratch.0)
}

fn files(entry: &[exact_diag::catalog::FixtureFile]) -> Vec<(&'static str, &'static [u8])> {
    entry.iter().map(|f| (f.path, f.bytes)).collect()
}

fn input(entry: &Entry, path: &str) -> Option<&'static [u8]> {
    entry.input.iter().find(|f| f.path == path).map(|f| f.bytes)
}

/// A fixture's `argv`: raw bytes, one argument per line, which only a Unix
/// argument can carry. A Windows argument is UTF-16, refused the same way
/// when it holds an unpaired surrogate; this fixture is not run there.
#[cfg(unix)]
fn os_args(argv: &[u8]) -> Option<Vec<std::ffi::OsString>> {
    use std::os::unix::ffi::OsStringExt;
    let args = argv.split(|&b| b == b'\n').filter(|a| !a.is_empty());
    Some(
        args.map(|a| std::ffi::OsString::from_vec(a.to_vec()))
            .collect(),
    )
}

#[cfg(not(unix))]
fn os_args(_: &[u8]) -> Option<Vec<std::ffi::OsString>> {
    None
}

fn command(entry: &[exact_diag::catalog::FixtureFile]) -> Option<String> {
    entry
        .iter()
        .find(|f| f.path == "command")
        .map(|f| String::from_utf8_lossy(f.bytes).trim().to_string())
}

/// The schema an envelope answers to: its verb's, or for a command with no
/// verb, any verb's with its `verb` and `result` loosened.
fn schema_for(envelope: &Envelope) -> Value {
    match envelope.verb.as_deref().and_then(exact_cli::operation) {
        Some(op) => exact_cli::schema::output(op),
        None => {
            let mut schema = exact_cli::schema::output(exact_cli::operation("help").unwrap());
            schema["properties"]["verb"] = serde_json::json!({ "type": "null" });
            schema["properties"]["result"] = serde_json::json!({ "type": "null" });
            schema
        }
    }
}

fn check_entry(entry: &Entry, emitted: &mut BTreeSet<(String, String)>) -> Vec<String> {
    let name = entry.id.name;
    let mut failures = Vec::new();
    let commands = command(entry.input);
    let mut lines = commands.as_deref().unwrap_or_default().lines();
    let (record, envelope) = if let Some(line) = lines.next() {
        let envelope = run(line, &files(entry.input));
        if envelope.findings.len() != 1 {
            return vec![format!(
                "{name}: `{line}` gives {} findings, not one",
                envelope.findings.len()
            )];
        }
        (envelope.findings[0].clone(), Some(envelope))
    } else if let Some(argv) = input(entry, "argv") {
        let Some(args) = os_args(argv) else {
            return Vec::new();
        };
        let scratch = Scratch::new(&files(entry.input));
        let envelope = exact_cli::run_os(&args, &scratch.0);
        if envelope.findings.len() != 1 {
            return vec![format!(
                "{name}: `argv` gives {} findings, not one",
                envelope.findings.len()
            )];
        }
        (envelope.findings[0].clone(), Some(envelope))
    } else if let Some(panic) = input(entry, "panic") {
        let text = String::from_utf8_lossy(panic);
        let mut lines = text.lines();
        let message = lines.next().unwrap_or_default();
        (exact_cli::internal(message, lines.next()), None)
    } else if let Some(error) = input(entry, "output-error") {
        let text = String::from_utf8_lossy(error);
        let (stream, error) = text.trim().split_once('\n').unwrap_or(("stdout", ""));
        (exact_cli::output_failed(stream, error), None)
    } else if input(entry, "missing-sdk").is_some() || input(entry, "android-stderr").is_some() {
        let mut build = std::process::Command::new(env!("CARGO_BIN_EXE_exact"));
        build.args(["build", "android", "--json"]);
        let (scratch, verdict) = if let Some(stderr) = input(entry, "android-stderr") {
            let core = serde_json::json!({
                "version": 2, "commit": "a".repeat(40), "target": exact_toolchain::TARGET,
                "component": "core", "parts": {},
                "files": { (format!("bin/exact{}", std::env::consts::EXE_SUFFIX)):
                    {"sha256":"a".repeat(64), "bytes":1, "executable":true} }
            });
            let scratch = Scratch::new(&[
                ("manifest.json", core.to_string().as_bytes()),
                (
                    "app.contract",
                    b"component App:\n  view:\n    text \"Scan\"\n",
                ),
                (
                    "app.json",
                    br#"{"app":{"id":"dev.exact.scan","name":"Scan"}}"#,
                ),
                ("platforms/android-36/android.jar", b""),
                (
                    "android/hybrid/build.sh",
                    b"cat android-stderr >&2\nexit 1\n",
                ),
            ]);
            let root = &scratch.0;
            build
                .current_dir(root)
                .env("EXACT_TOOLCHAIN_ROOT", root)
                .env("ANDROID_HOME", root);
            android::install(root, root);
            android::configure(&mut build, root);
            #[cfg(unix)]
            {
                for tool in ["sh", "cat"] {
                    std::os::unix::fs::symlink(format!("/bin/{tool}"), root.join("bin").join(tool))
                        .unwrap();
                }
            }
            let report = std::str::from_utf8(stderr)
                .unwrap()
                .strip_prefix("exact-android-tool: ")
                .unwrap()
                .repeat(10);
            let file = root.join("android-stderr");
            std::fs::write(&file, format!("compiler log\nexact-android-tool: {report}")).unwrap();
            let long: Value = serde_json::from_slice(&build.output().unwrap().stdout).unwrap();
            assert_eq!(long["findings"][0]["message"], report.trim_end());
            std::fs::write(file, stderr).unwrap();
            (scratch, Verdict::Findings)
        } else {
            let scratch = Scratch::new(&[]);
            let path = std::str::from_utf8(input(entry, "missing-sdk").unwrap())
                .unwrap()
                .trim();
            build.env("ANDROID_HOME", scratch.0.join(path));
            (scratch, Verdict::Environment)
        };
        build.current_dir(&scratch.0);
        let output = build.output().unwrap();
        let json: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(verdict.exit_code()));
        assert_eq!(json["verdict"], verdict.word());
        assert_eq!(json["findings"].as_array().unwrap().len(), 1);
        let record: exact_diag::Diagnostic =
            serde_json::from_value(json["findings"][0].clone()).unwrap();
        assert_eq!(record.id, name);
        let op = exact_cli::operation("build").unwrap();
        assert!(op.refusals.iter().any(|id| id.name == name));
        failures.extend(validate(&exact_cli::schema::output(op), &json));
        emitted.insert(("build".into(), name.into()));
        (record, None)
    } else if let Some(host) = input(entry, "signing-unavailable") {
        let host = String::from_utf8_lossy(host).trim().to_string();
        let diag = exact_cli::build_signing_unavailable(&host);
        let (_, req) = exact_cli::parse::parse(
            &exact_cli::grammar(),
            &["build".to_string(), "ios".to_string()],
            std::path::Path::new("."),
        )
        .unwrap();
        let receipt = exact_op::Receipt {
            tool: "exact".into(),
            version: exact_cli::VERSION.into(),
            argv: req.argv.clone(),
            input: req.input(),
            elapsed_ms: 0,
        };
        let env = exact_op::Envelope::new(
            Some("build"),
            exact_op::Outcome::refused(vec![diag.clone()]),
            receipt,
            false,
        );
        (diag, Some(env))
    } else {
        return vec![format!(
            "{name}: the input has none of `command`, `argv`, `panic`, `output-error`"
        )];
    };
    let produced = serde_json::to_string_pretty(&record).unwrap() + "\n";
    if std::env::var_os("EXACT_BLESS").is_some() {
        let path = format!(
            "{}/../diag/fixtures/{name}/record.json",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::write(path, &produced).unwrap();
    } else if serde_json::from_str::<Value>(entry.record).ok()
        != serde_json::from_str::<Value>(&produced).ok()
    {
        failures.push(format!(
            "{name}: the CLI produces\n{produced}but record.json holds\n{}",
            entry.record
        ));
    }
    // These commands share the diagnostic, but require different repairs
    // from the attribute edit in the check.finding fixture.
    let extra = (name == "check.finding").then(|| [
        run("exact migrate --write", &[]),
        run("exact module inspect ios", &[
            ("app.json", br#"{"app":{"id":"com.example.probe","name":"Probe"},"packages":["local/probe"],"grants":["notifications.push"]}"#),
            ("app.contract", b"use probe-view from \"local/probe\"\ncomponent App:\n  view:\n    probe-view(width=350, height=140)\n"),
            ("modules/probe/module.contract", b"module:\n  requires notifications.push\n  view probe-view:\n    prop title: string = \"APNs\"\n"),
            ("modules/probe/ios/Probe.swift", b""),
        ]),
    ]);
    for envelope in envelope
        .into_iter()
        .chain(extra.into_iter().flatten())
        .chain(lines.map(|line| run(line, &files(entry.input))))
    {
        if envelope.findings.len() != 1 || envelope.findings[0].id != name {
            failures.push(format!(
                "{name}: {:?} gave {:?}",
                envelope.receipt.argv, envelope.findings
            ));
            continue;
        }
        let verb = envelope.verb.clone().unwrap_or_default();
        emitted.insert((verb.clone(), name.to_string()));
        let listed = exact_cli::help::parser_refusals().contains(&name)
            || exact_cli::operation(&verb)
                .is_some_and(|op| op.refusals.iter().any(|id| id.name == name));
        if !listed {
            failures.push(format!(
                "{name}: `{verb}` emits it, but neither its row nor the parser lists it"
            ));
        }
        let json = serde_json::to_value(&envelope).unwrap();
        for e in validate(&schema_for(&envelope), &json) {
            failures.push(format!("{name}: the envelope breaks its schema: {e}"));
        }
        if envelope.exit_code != envelope.verdict.exit_code() || envelope.verdict == Verdict::Pass {
            failures.push(format!(
                "{name}: verdict {:?} with exit {}",
                envelope.verdict, envelope.exit_code
            ));
        }
    }
    for line in command(entry.repaired).iter().flat_map(|c| c.lines()) {
        let fixed = run(line, &files(entry.repaired));
        if fixed.verdict != Verdict::Pass {
            failures.push(format!(
                "{name}: the repaired command `{line}` gives {:?}",
                fixed.verdict
            ));
        }
    }
    failures
}

#[test]
fn every_cli_id_is_produced_by_its_fixture() {
    let mut failures = Vec::new();
    let mut emitted = BTreeSet::new();
    let supported = |name: &str| match name {
        "build.android-refused" => !cfg!(windows), // Injects Unix shell builder stderr.
        // Windows refuses an iOS build before stamping it.
        "build.stamp-refused" => !cfg!(windows),
        "build.entitlements-conflict" => cfg!(target_os = "macos"),
        _ => true,
    };
    for entry in ENTRIES
        .iter()
        .filter(|e| e.layer == "cli" && supported(e.id.name))
    {
        failures.extend(check_entry(entry, &mut emitted));
    }
    // The session's ids, `verify`'s among them, are produced through the built binary by the
    // session's tests.
    for op in exact_cli::table::OPERATIONS {
        for id in op.refusals.iter().filter(|id| {
            supported(id.name)
                && !["session.", "studio.", "verify."]
                    .iter()
                    .any(|p| id.name.starts_with(p))
        }) {
            if !emitted.contains(&(op.verb.to_string(), id.name.to_string())) {
                failures.push(format!(
                    "`{}` lists {} but no fixture of that verb emits it",
                    op.verb, id.name
                ));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}
