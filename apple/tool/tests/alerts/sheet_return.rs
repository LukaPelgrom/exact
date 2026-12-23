use super::*;

#[test]
#[ignore = "presents and cancels sheets in a simulator window"]
fn list_opener_after_dismissal() -> exact_apple_tool::Result<()> {
    let tmp = tempfile::tempdir().unwrap();
    let swift = repo_root().join("apple/swift");
    let doubles = tmp.path().join("Doubles.swift");
    let (scene, _) = include_str!("../DialogsHarness.swift")
        .split_once("final class TransitioningOwner")
        .unwrap();
    let helpers = applier_helpers::extract_applier_animation_helpers(include_str!(
        "../../../swift/Applier.swift"
    ));
    fs::write(&doubles, format!("{helpers}\n{scene}")).unwrap();
    let app = build_probe_app(
        tmp.path(),
        "sheet-return",
        "SheetReturnProbe",
        &["ALERTS"],
        &[
            &doubles,
            &swift.join("Dialogs.swift"),
            &swift.join("SheetReturn.swift"),
            &repo_root().join("apple/tool/tests/alerts/SheetReturnProbe.swift"),
        ],
    )?;
    let mut device = TestSim::acquire(&format!("sheet-return-target-{}", std::process::id()))?;
    // All 29 cases together can exceed the per-launch deadline on a cold simulator.
    let mut failures = Vec::new();
    for group in ["--rows", "--transitions"] {
        failures.extend(run_probe(&mut device, &app, "sheet-return.json", &[group])?.0);
    }
    device.delete()?;
    assert!(failures.is_empty(), "{failures:?}");
    Ok(())
}
