#[path = "../navigation_forms/observer.rs"]
mod observer;

use exact_apple_tool::{build, root, simulator::simctl, Result};

struct Tablet(String);

impl Drop for Tablet {
    fn drop(&mut self) {
        let _ = simctl(&["shutdown", &self.0]);
        let _ = simctl(&["delete", &self.0]);
    }
}

#[test]
fn focused_field_receives_header_and_body_shortcuts() -> Result<()> {
    let source = root().join("apple/tool/tests/navigation/shortcuts/app.contract");
    let product = build::build_simulator_app("shortcuts", &source)?;
    let out = build::product_directory("ui-tests").join("shortcuts");
    let tablet = Tablet(simctl(&[
        "create",
        "exact3-shortcuts",
        "com.apple.CoreSimulator.SimDeviceType.iPad-Pro-11-inch-4th-generation-8GB",
    ])?);
    simctl(&["bootstatus", &tablet.0, "-b"])?;
    observer::install(&tablet.0, &product.bundle)?;
    let log = observer::observe(
        &tablet.0,
        &out,
        include_str!("shortcuts/Observe.swift"),
        "Test Case",
    )?;
    assert!(log
        .lines()
        .any(|line| line.contains("testFocusedShortcuts") && line.contains("passed")));
    Ok(())
}
