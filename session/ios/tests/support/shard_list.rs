use std::{fs, path::Path, process::Command};

pub fn assert_ignored_shards(root: &Path, prefix: &str, except: &[&str]) {
    let started = std::time::Instant::now();
    let mut files: Vec<_> = fs::read_dir(root.join("loop/tables/units"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    files.sort();
    let table = files
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let prefix = format!("{prefix} -- ");
    let list = |args: &[&str]| -> Vec<String> {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(args)
            .args(["--list", "--format", "terse"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .filter_map(|line| line.strip_suffix(": test").map(str::to_owned))
            .collect()
    };
    let mut expected = list(&["--ignored"]);
    let mut actual = Vec::new();
    let mut shards = 0;
    let checks = table.lines().filter_map(|line| {
        let command = line.strip_prefix("check = \"")?;
        let mut command = command.strip_prefix("env ").unwrap_or(command);
        while let Some((assignment, rest)) = command.split_once(' ') {
            if !assignment.contains('=') {
                break;
            }
            command = rest;
        }
        command.strip_prefix(&prefix)
    });
    for check in checks {
        let check = check
            .strip_suffix('"')
            .expect("expected a single-line test row");
        let args: Vec<_> = check.split_whitespace().collect();
        if !args.contains(&"--ignored") && !args.contains(&"--include-ignored") {
            continue;
        }
        let names = list(&args);
        assert!(!names.is_empty(), "{prefix}{check}: test-filter-empty");
        // A mixed shard also lists regular tests. An on-demand test in it is still a mistake.
        actual.extend(names.into_iter().filter(|name| expected.contains(name)));
        shards += 1;
    }
    expected.retain(|name| !except.contains(&name.as_str()));
    assert!(!expected.is_empty(), "{prefix}: no ignored tests to cover");
    expected.sort();
    actual.sort();
    assert_eq!(actual, expected, "{prefix}: ignored test coverage");
    println!(
        "SHARD_COVERAGE {prefix} tests={} shards={shards} wall={:?}",
        actual.len(),
        started.elapsed()
    );
    actual.pop();
    assert_ne!(actual, expected, "{prefix}: a removed test escaped");
    actual.push(actual.first().cloned().unwrap_or_default());
    actual.sort();
    assert_ne!(actual, expected, "{prefix}: a duplicate test escaped");
}
