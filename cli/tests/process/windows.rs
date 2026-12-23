use std::process::Command;

/// Building needs Windows and the installed programs. Checking and planning do not.
#[test]
fn seeded_a_windows_plan_names_its_program_and_what_blocks_it() {
    let app = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(app.path().join(name), text).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_exact"))
            .args(args)
            .current_dir(app.path())
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        (out.status.code().unwrap(), json)
    };
    write(
        "app.json",
        r#"{"app":{"id":"org.example.hi","name":"Hi"},"host":{"windows":{}}}"#,
    );
    write("app.contract", "component App:\n  view:\n    text \"Hi\"\n");
    assert_eq!(run(&["check", "windows", "--json"]).0, 0);
    let (status, plan) = run(&["build", "windows", "--plan", "--json"]);
    assert_eq!(status, 0, "{plan}");
    let result = &plan["result"];
    assert_eq!(result["host"]["runner"], "exact-windows-plain");
    if result["state"] == "blocked" {
        assert!(result["blockers"][0].is_string(), "{plan}");
        let (status, refusal) = run(&["build", "windows", "--json"]);
        assert_eq!(status, 1, "{refusal}");
        assert!(!app.path().join("target").exists());
    }
    let foreign = ["build", "windows", "--plan", "--host-pack", "ios", "--json"];
    assert_eq!(run(&foreign).0, 2);

    // Plain `check` includes Windows because app.json has the host.
    write(
        "app.contract",
        "component App:\n  view:\n    text \"Hi\" text-transform=\"uppercase\"\n",
    );
    for args in [&["check", "windows", "--json"][..], &["check", "--json"]] {
        let (status, refusal) = run(args);
        assert_eq!(status, 1, "{refusal}");
        let finding = &refusal["findings"][0];
        assert!(
            finding["message"].as_str().unwrap().contains("Windows"),
            "{refusal}"
        );
        assert_eq!(finding["range"]["file"], "app.contract", "{refusal}");
    }
    assert_eq!(run(&["build", "windows", "--plan", "--json"]).0, 1);
}
