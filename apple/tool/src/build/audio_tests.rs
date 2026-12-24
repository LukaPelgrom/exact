use super::*;

#[test]
fn seeded_background_audio_requires_a_linked_app_provider() {
    use exact_apple_stamp::plist::{render_info_plist, PlistOptions};
    use exact_module_schema::local::Release;

    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let module = app.join("modules/alarm");
    fs::create_dir_all(module.join("ios")).unwrap();
    fs::write(module.join("ios/Alarm.swift"), "").unwrap();
    fs::write(
        module.join("module.contract"),
        "module:\n  async ring() -> bool\n",
    )
    .unwrap();
    let source = app.join("app.contract");
    let alarm = r#"use ring from "local/alarm"
component App:
  mutation ringing as shape bool
  action start:
    send ringing = ring()
  view:
    column:
      button "Start" press=start
"#;
    fs::write(&source, alarm).unwrap();
    let write = |modes: &[&str]| {
        let manifest = serde_json::json!({
            "app":{"id":"org.example.alarm","name":"Alarm"},
            "packages":["local/alarm"],
            "host":{"ios":{"backgroundModes":modes}}
        });
        fs::write(app.join("app.json"), manifest.to_string()).unwrap();
    };
    write(&[]);
    let plan = contract::compile_path(&source).unwrap();
    let build = || {
        crate::admit_ios_plan(&plan, app, false).unwrap();
        let packages = native_views::local::ios(&plan, app).unwrap();
        let mut opts = PlistOptions::minimal("org.example.alarm", "Alarm");
        packages.apply_plist(&mut opts);
        let record: Release = serde_json::from_slice(packages.receipt.as_ref().unwrap()).unwrap();
        (render_info_plist(&opts), record)
    };
    let (plain, foreground) = build();
    assert!(!plain.contains("UIBackgroundModes"));
    write(&["audio", "audio"]);
    let (xml, background) = build();
    assert!(xml.contains("<key>UIBackgroundModes</key><array><string>audio</string></array>"));
    assert!(!xml.contains("BGTaskSchedulerPermittedIdentifiers"));
    assert!(foreground.check(&background).is_err());
    assert!(!background
        .delivery_capabilities()
        .is_subset(&foreground.delivery_capabilities()));
    background.check(&foreground).unwrap();
    write(&["location", "audio"]);
    let errors = crate::admit_ios_plan(&plan, app, false).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("geolocation.background-updates"));
    write(&["audio", "voip"]);
    let error = native_views::local::ios(&plan, app).err().unwrap();
    assert!(error.contains("voip") && error.contains("host.ios.backgroundModes"));
    let errors = crate::admit_ios_plan(&plan, app, false).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key.as_deref(), Some("host.ios.backgroundModes"));
    assert_eq!(errors[0].message, error);
    fs::write(&source, format!("{alarm}      audio \"assets/song.mp3\"\n")).unwrap();
    let mixed = contract::compile_path(&source).unwrap();
    let errors = crate::admit_ios_plan(&mixed, app, false).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].key.as_deref(), Some("host.ios.backgroundModes"));

    write(&["audio"]);
    fs::write(&source, "component App:\n  view:\n    text \"Silent\"\n").unwrap();
    let unused = contract::compile_path(&source).unwrap();
    let errors = crate::admit_ios_plan(&unused, app, false).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key.as_deref(), Some("host.ios.backgroundModes"));
    assert!(errors[0].message.contains("local/"));
    assert!(native_views::local::ios(&unused, app)
        .err()
        .unwrap()
        .contains("host.ios.backgroundModes"));
}

#[test]
fn resident_and_collection_hosts_refuse_background_audio_without_a_player_node() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let manifest = serde_json::json!({
        "app":{"id":"org.example.alarm","name":"Alarm"},
        "host":{"ios":{"backgroundModes":["audio"]}}
    });
    fs::write(app.join("app.json"), manifest.to_string()).unwrap();
    let source = app.join("app.contract");
    fs::write(&source, "component App:\n  view:\n    text \"Alarm\"\n").unwrap();
    let resident = resident::Resident::check("alarm", app)
        .unwrap_err()
        .to_string();
    assert!(resident.contains("host.ios.backgroundModes") && resident.contains("standalone"));

    let plan = contract::compile_path(&source).unwrap();
    let mut own = Selected::of(&BuildAction::Link);
    let message = own
        .select_app_providers(&plan, &manifest, false)
        .unwrap_err();
    assert!(message.contains("standalone") && message.contains("host.ios.backgroundModes"));
    let errors = crate::admit_ios_plan(&plan, app, true).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].key.as_deref(), Some("host.ios.backgroundModes"));
    assert_eq!(errors[0].message, message);
}

#[test]
fn foreground_audio_agrees_at_check_and_build() {
    let dir = tempfile::tempdir().unwrap();
    for (props, accepted) in [
        ("", true),
        (
            "controls=false paused=off autoplay=true muted=true loop=true volume=0.5 playbackRate=1.5",
            true,
        ),
        ("controls=true", false),
        ("controls=off", false),
        ("currentTime=1", false),
        ("preload=\"auto\"", false),
        ("ended=finish", false),
        ("play=finish", false),
        ("playing=finish", false),
        ("pause=finish", false),
        ("timeupdate=tick", false),
        ("error=failed", false),
    ] {
        let plan = contract::compile(&format!(
            r#"component App
  state off = false
  action finish
    off = true
  action tick(t: number)
    off = t > 0
  action failed(message: string)
    off = message != ""
  view
    audio "assets/song.mp3" {props}
"#
        ))
        .unwrap();
        let mut own = Selected::of(&BuildAction::Link);
        let build = own.select_app_providers(&plan, &serde_json::Value::Null, true);
        let check = crate::admit_ios_plan(&plan, dir.path(), false);
        assert_eq!(build.is_ok(), accepted, "{props}: {build:?}");
        assert_eq!(check.is_ok(), accepted, "{props}: {check:?}");
        let links = exact_core_link::admit_ios(&plan, false);
        assert_eq!(links.is_ok(), accepted, "{props}: {links:?}");
        let portable = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
        for host in [
            exact_core_plan::AdmissionHost::Portable,
            exact_core_plan::AdmissionHost::AppKit,
            exact_core_plan::AdmissionHost::AndroidCanvas,
        ] {
            let admission = portable.admit_on(host, &plan, |_, _| {}).unwrap();
            assert!(admission.missing.contains_key("node.Audio"));
        }
    }
    let plan =
        contract::compile("component App\n  view\n    audio \"app:/assets/song.mp3\"\n").unwrap();
    let mut own = Selected::of(&BuildAction::Link);
    assert!(own
        .select_app_providers(&plan, &serde_json::Value::Null, false)
        .is_err());
    assert!(crate::admit_ios_plan(&plan, dir.path(), true).is_err());
    for mode in [Own::Seed, Own::DynamicCore] {
        let mut shared = Selected::of(&BuildAction::LinkOwn(mode));
        assert!(shared
            .select_app_providers(&plan, &serde_json::Value::Null, true)
            .is_err());
    }
    let background = serde_json::json!({"app":{"id":"org.exact.audio","name":"Audio"},"host":{"ios":{"backgroundModes":["audio"]}}});
    std::fs::write(dir.path().join("app.json"), background.to_string()).unwrap();
    assert!(own.select_app_providers(&plan, &background, true).is_err());
    let errors = crate::admit_ios_plan(&plan, dir.path(), false).unwrap_err();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("backgroundModes"));
}

#[test]
fn only_audio_products_link_the_audio_row_and_player() {
    let dir = tempfile::tempdir().unwrap();
    let hello = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    let audio =
        contract::compile("component App\n  view\n    audio \"assets/song.mp3\"\n").unwrap();
    let video =
        contract::compile("component App\n  view\n    video \"assets/demo.mp4\"\n").unwrap();
    let mixed = contract::compile("component App\n  view\n    column\n      audio \"assets/song.mp3\"\n      video \"assets/demo.mp4\" controls=true\n").unwrap();
    for (plan, sound, picture) in [
        (&hello, false, false),
        (&audio, true, false),
        (&video, false, true),
        (&mixed, true, true),
    ] {
        let mut own = Selected::of(&BuildAction::LinkOwn(Own::Core));
        own.select_app_providers(plan, &serde_json::Value::Null, true)
            .unwrap();
        let mut sources = Vec::new();
        let hosts = swift_link::select_opt_in_hosts(
            plan,
            dir.path(),
            false,
            false,
            false,
            &mut sources,
            &own,
        )
        .unwrap();
        let mut swift = String::new();
        swift_hooks::SwiftHooks {
            audio: own.config.audio,
            video: hosts.video,
            ..Default::default()
        }
        .emit(&mut swift);
        let archive = own.ios_plan(false, ("rust-native", "aarch64-apple-ios", "session"), true);
        assert_eq!(core_archive_recipe("out", &archive, None).is_err(), sound);
        let args = core_archive_recipe("out", &archive, Some("links.rs")).unwrap();
        assert_eq!(args.iter().any(|a| a.contains("exact_audio")), sound);
        assert_eq!(
            sources.iter().any(|s| s.ends_with("video/Audio.swift")),
            sound
        );
        assert_eq!(swift.contains("SceneAudioView"), sound);
        assert_eq!(swift.contains("SceneVideoView"), picture);
        let (header, _) = own.scene_headers(false, false, true, true, false);
        assert_eq!(header.contains("ExactSceneAudioPlayback"), sound);
    }
}
