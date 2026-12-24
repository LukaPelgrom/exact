use super::*;

#[path = "../support/ui.rs"]
mod ui;

#[test]
#[ignore = "presents the system share sheet between two standalone apps"]
fn a_text_share_survives_the_sender_and_opens_once() -> Result<()> {
    let fixtures = root().join("apple/tool/tests/simulator/share");
    let build =
        |name: &str| build::build_simulator_app(name, &fixtures.join(name).join("app.contract"));
    let sender = build("sender")?;
    let league = build("league")?;
    assert!(!sender.bundle.join("PlugIns").exists());
    let mut device = Simulator::named_for_automation("share-text")?;
    device.install(&league)?;
    device.install(&sender)?;
    let result = ui::run_xctest(
        &device,
        "testReceiveText",
        include_str!("share/Observe.swift"),
    );
    device.delete()?;
    result
}
