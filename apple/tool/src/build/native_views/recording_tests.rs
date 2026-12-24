use super::*;

#[test]
fn recording_alone_selects_only_foreground_calls() {
    use local::media::{PACKAGE_ID, START};
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    fs::write(
        &entry,
        format!(
            r#"use {START} from "{PACKAGE_ID}"
component App:
  action record:
    {START}()
  view:
    button "Record" press=record
"#
        ),
    )
    .unwrap();
    let manifest = app.path().join("app.json");
    let mut app_json = serde_json::json!({
        "app":{"name":"Voice","id":"dev.exact.voice"},"packages":[PACKAGE_ID],
        "grants":["media.microphone"],
        "apple":{"permissions":{"NSMicrophoneUsageDescription":"Record a voice note."}}
    });
    fs::write(&manifest, app_json.to_string()).unwrap();
    let contract::PortCompiled::Ordinary(plan, _) =
        contract::compile_path_ported_for_target(&entry, "ios").unwrap()
    else {
        panic!("expected an ordinary app")
    };
    let pkg = ios(&plan, app.path()).unwrap();
    assert!(pkg.calls && pkg.temporary_files);
    assert!(!pkg.providers[0].bindings.contains(local::media::LEVEL));
    assert!(!pkg.background_calls);

    app_json["apple"]["permissions"] = serde_json::json!({});
    fs::write(manifest, app_json.to_string()).unwrap();
    let issues = crate::admit_ios_plan(&plan, app.path(), false).unwrap_err();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        issues[0].key.as_deref(),
        Some("apple.permissions.NSMicrophoneUsageDescription")
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "encodes a voice note and retries it in an installed iOS simulator app"]
fn local_provider_retries_a_recording() -> crate::Result<()> {
    use crate::{
        build,
        simulator::{simctl, Simulator},
    };
    let fixture = root().join("modules/packages/media/tests/ios");
    let product = build::build_simulator_app("recording", &fixture.join("app.contract"))?;
    let mut device = Simulator::fresh_named("w-recording-ios")?;
    let result = (|| -> crate::Result<_> {
        device.install(&product)?;
        simctl(&[
            "privacy",
            &device.id,
            "grant",
            "microphone",
            &product.identifier,
        ])?;
        let pid = device.start(&product, &[])?;
        device.tree(&product, "recording.json", pid)
    })();
    device.delete()?;
    let report = result?;
    assert_eq!(report["status"], "Recognized", "{report}");
    eprintln!(
        "Both reads matched all {} bytes of the finalized recording.",
        report["bytes"]
    );
    Ok(())
}
