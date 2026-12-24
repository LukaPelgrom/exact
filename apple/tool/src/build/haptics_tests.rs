use super::*;
use serde_json::json;

const PLAY: &str = r#"component App:
  state count = 0
  action play:
    count = count + 1
    haptic("success")
  view:
    button "Play" press=play
"#;

const MIXED: &str = r#"{"Version":1,"Pattern":[
        {"Event":{"Time":0,"EventType":"HapticTransient"}},
        {"Event":{"Time":0,"EventType":"AudioCustom","EventWaveformPath":"haptics/tap.wav"}}
    ]}"#;

fn manifest(path: &str) -> Value {
    json!({"app":{"name":"Harvest","id":"org.exact.harvest"},"apple":{"haptics":{"success":path}}})
}

#[test]
fn seeded_haptic_admission_requires_a_cue_source_and_valid_resource() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    let path = "haptics/harvest.ahap";
    fs::create_dir(app.join("haptics")).unwrap();
    fs::copy(
        crate::root().join("apps/plant-life").join(path),
        app.join(path),
    )
    .unwrap();
    let mut config = manifest(path);
    config["data"] = json!(["count"]);
    fs::write(app.join("app.json"), config.to_string()).unwrap();
    let check = |plan: &exact_plan::Plan| crate::admit_ios_plan(plan, app, false);
    for text in [
        r#"text "exact-gesture""#,
        r#"text "Hello" data-title="exact-gesture""#,
        r#"text "Hello" data-count=(1 + 2) data-title=(show ? "exact-gesture" : "none")"#,
    ] {
        let silent = contract::compile(&format!(
            "component App:\n  state show = true\n  view:\n    {text}\n"
        ))
        .unwrap();
        let issue = &check(&silent).unwrap_err()[0];
        assert_eq!(issue.key.as_deref(), Some("apple.haptics"));
        assert!(issue.message.contains("haptic action"), "{issue:?}");
    }
    // A manifest that names a cue stays valid while no control calls its action.
    check(&contract::compile(&PLAY.replace(" press=play", "")).unwrap()).unwrap();
    let source = app.join("app.contract");
    let preflight = || crate::build::resident::Resident::preflight("harvest", app);
    for standalone in [
        "component App:\n  state show = true\n  view:\n    column data-count=(show ? 1 : 2) gesture=\"detents(translate, 0, 300)\"\n      text \"Sheet\"\n",
        r#"component App
  state rows = ["a", "b"]
  action moved(item: string, before: option<string>)
    rows = rows
  view
    list id="items" virtualized=true height=200 reorderdrop=moved
      for n in rows key=n
        column reorderFor="items" height=40
          text n
"#,
    ] {
        fs::write(&source, standalone).unwrap();
        let (plan, map) = contract::compile_path_mapped(&source).unwrap();
        check(&plan).unwrap();
        let guidance = "build simulator core";
        let error = preflight().unwrap_err().to_string();
        assert!(error.contains(guidance), "{error}");
        let error = super::super::resident::admit(&plan, &map, app, app, None)
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains(guidance), "{error}");
    }
    fs::write(&source, PLAY).unwrap();
    let active = contract::compile_path(&source).unwrap();
    check(&active).unwrap();
    preflight().unwrap();
    fs::write(app.join(path), b"{}").unwrap();
    assert!(preflight()
        .unwrap_err()
        .to_string()
        .contains("harvest.ahap"));
    assert!(check(&active).unwrap_err()[0]
        .message
        .contains("harvest.ahap"));
}

#[test]
fn press_feedback_sources_follow_the_controls_that_can_play_them() {
    for (node, cue, active) in [
        ("button", r#""selection""#, true),
        ("button", r#""none""#, false),
        ("button", r#"(on ? "none" : "none")"#, false),
        ("button", r#"(on ? "selection" : "none")"#, true),
        ("text", r#""impact-light""#, false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state on = false\n  action toggle:\n    on = !on\n  view:\n    {node} \"Choose\" -exact-press-haptic={cue}\n"
        ))
        .unwrap();
        if node == "button" {
            assert!(
                crate::selection::native(&plan, "Button"),
                "the cue must preserve the native face"
            );
        }
        let mut sources = Vec::new();
        let mut swift = String::new();
        let selected = link_press(&plan, false, &mut swift, &mut sources);
        Patterns::default().link(None, selected, &mut String::new(), &mut swift, &mut sources);
        for path in ["HapticFeedback.swift", "PressFeedback.swift"] {
            assert_eq!(
                sources.iter().any(|p| p.ends_with(path)),
                active,
                "{node} {cue}"
            );
        }
        assert!(!sources.iter().any(|p| p.ends_with("HapticCommands.swift")));
    }
}

#[test]
fn worker_haptic_mailbox_follows_the_selected_actions() {
    use super::super::{
        core_product,
        swift_hooks::{DeliveryHooks, SwiftHooks},
        BuildAction, Options,
    };
    let out = tempfile::tempdir().unwrap();
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let mut product = core_product::Selected::of(&BuildAction::LinkOwn(core_product::Own::Core));
    let active = contract::compile(PLAY).unwrap();
    let silent = contract::compile(&PLAY.replace("    haptic(\"success\")\n", "")).unwrap();
    for (plan, worker, delivery, commands) in [
        (&active, true, DeliveryHooks::None, true),
        (&silent, true, DeliveryHooks::None, false),
        (&silent, true, DeliveryHooks::View, true),
        (&active, false, DeliveryHooks::None, true),
    ] {
        let hooks = SwiftHooks {
            worker_engine: worker,
            delivery,
            ..Default::default()
        };
        assert_eq!(product.select_haptic_commands(plan, &hooks), commands);
        for piece in ["shown", "inputs"] {
            let (_, args) =
                core_product::command(out.path(), options, ("rust", piece), &product).unwrap();
            assert_eq!(
                args.windows(2).any(|pair| pair[0] == "--features"
                    && pair[1].split(',').any(|name| name == "worker-haptics")),
                commands && worker
            );
        }
    }
    let mut ordinary = core_product::Selected::of(&BuildAction::Link);
    let delivery = SwiftHooks {
        delivery: DeliveryHooks::View,
        ..Default::default()
    };
    assert!(!ordinary.select_haptic_commands(&silent, &SwiftHooks::default()));
    for (plan, expected) in [
        (&silent, vec![]),
        (&active, vec![vec![exact_plan::Value::str("success")]]),
    ] {
        assert!(ordinary.select_haptic_commands(plan, &delivery));
        let mut session = exact_core_link::boot(
            plan,
            1,
            Default::default(),
            exact_core_plan::StyleColumn::Ios,
        )
        .unwrap();
        session.action(exact_plan::ActionsId(0), &[]).unwrap();
        assert_eq!(session.drain_named_commands("haptic"), expected);
    }
}

#[test]
fn seeded_haptic_links_follow_actions_gestures_and_patterns() {
    let link = |config: &Patterns, actions: Option<&str>, native| {
        let (mut header, mut swift, mut sources) = (String::new(), String::new(), Vec::new());
        config.link(actions, native, &mut header, &mut swift, &mut sources);
        let names: Vec<_> = sources
            .iter()
            .map(|s| s.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        (header, swift, names)
    };
    let empty = Patterns::default();
    assert_eq!(link(&empty, None, false), Default::default());
    let (header, swift, sources) = link(&empty, Some("exact_clock_shown_"), false);
    assert!(header.contains("exact_clock_shown_take_haptics"));
    assert!(!swift.contains("PatternPlayback"));
    assert!(swift.contains("isSupported: Bool { false }"));
    assert_eq!(sources, ["HapticFeedback.swift", "HapticCommands.swift"]);
    let inputs = Some(super::super::CapturedInputs {
        clock: false,
        shown: true,
    });
    let worker = Some(action_prefix(None, inputs, true));
    let (header, swift, _) = link(&empty, worker, false);
    assert!(header.contains("exact_worker_take_haptics"));
    assert!(swift.contains("let takeHapticCommands = exact_worker_take_haptics"));
    assert_eq!(action_prefix(None, inputs, false), "exact_clock_shown_");
    let app = tempfile::tempdir().unwrap();
    fs::create_dir(app.path().join("haptics")).unwrap();
    fs::write(app.path().join("haptics/tap.ahap"), MIXED).unwrap();
    fs::write(app.path().join("haptics/tap.wav"), b"audio").unwrap();
    let config = Patterns::read(
        app.path(),
        &json!({"apple":{"haptics":{"impact":"haptics/tap.ahap"}}}),
    )
    .unwrap();
    let (header, swift, sources) = link(&config, None, true);
    assert!(header.is_empty());
    assert!(swift.contains("PatternPlayback(includesAudio: true)"));
    assert!(swift.contains("default: player.play(nil, fallback: fallback)"));
    assert!(swift.contains("isSupported: Bool { player.isSupported }"));
    assert!(swift.contains(r#"case .impact, .impactMedium: player.play("haptics/tap.ahap""#));
    assert_eq!(sources, ["HapticFeedback.swift", "PatternPlayback.swift"]);
    let all: BTreeMap<_, _> = exact_plan::HAPTIC_KINDS
        .into_iter()
        .filter(|kind| *kind != "impact")
        .map(|kind| (kind, "haptics/tap.ahap"))
        .collect();
    let all = Patterns::read(app.path(), &json!({"apple":{"haptics":all}})).unwrap();
    let (_, swift, _) = link(&all, None, true);
    assert!(!swift.contains("default:"));
    assert_eq!(swift.matches("player.play(").count(), all.cues.len());
}

#[test]
fn stage_only_declared_patterns_and_their_bundle_relative_audio() {
    let app = tempfile::tempdir().unwrap();
    let bundle = tempfile::tempdir().unwrap();
    let dir = app.path().join("haptics");
    fs::create_dir_all(dir.join("effects")).unwrap();
    fs::write(dir.join("tap.wav"), b"audio").unwrap();
    fs::write(dir.join("effects/tap.ahap"), MIXED).unwrap();
    fs::write(dir.join("unused.ahap"), "unused").unwrap();
    let path = "haptics/effects/tap.ahap";
    let config = Patterns::read(app.path(), &manifest(path)).unwrap();
    assert_eq!(config.cues["success"], path);
    assert!(config.audio);
    config.stage(bundle.path()).unwrap();
    assert_eq!(fs::read_to_string(bundle.path().join(path)).unwrap(), MIXED);
    assert_eq!(
        fs::read(bundle.path().join("haptics/tap.wav")).unwrap(),
        b"audio"
    );
    assert!(!bundle.path().join("haptics/unused.ahap").exists());
    Patterns::read(app.path(), &json!({}))
        .unwrap()
        .stage(bundle.path())
        .unwrap();
    assert!(!bundle.path().join("haptics").exists());
}

#[test]
fn seeded_haptics_reject_unbound_cues_and_unsafe_or_missing_resources() {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path().join("haptics");
    fs::create_dir(&dir).unwrap();
    let file = dir.join("tap.ahap");
    fs::write(&file, MIXED).unwrap();
    let refused = |config: Value, key: &str| {
        let error = Patterns::read(app.path(), &config).unwrap_err();
        assert!(error.contains(key), "{error}");
    };
    refused(
        json!({"apple":{"haptics":{"fanfare":"haptics/tap.ahap"}}}),
        "fanfare",
    );
    fs::write(
        dir.join("first.ahap"),
        r#"{"Version":1,"Pattern":[{"Event":{"Time":0,"EventType":"HapticTransient"}}]}"#,
    )
    .unwrap();
    refused(
        json!({"apple":{"haptics":{"impact":"haptics/first.ahap","impact-medium":"haptics/tap.ahap"}}}),
        "same cue",
    );
    for bad in [
        "../tap.ahap",
        "haptics/../tap.ahap",
        "/tap.ahap",
        "haptics/x.txt",
        "haptics/missing.ahap",
    ] {
        refused(manifest(bad), "success");
    }
    let valid = || manifest("haptics/tap.ahap");
    refused(valid(), "haptics/tap.wav");
    fs::write(dir.join("clip.wav"), b"audio").unwrap();
    for bad in [
        "../tap.wav",
        "haptics/../tap.wav",
        "file:///tmp/tap.wav",
        "haptics/clip.wav/",
        "haptics/clip.wav/.",
    ] {
        fs::write(&file, MIXED.replace("haptics/tap.wav", bad)).unwrap();
        refused(valid(), bad);
    }
    #[cfg(unix)]
    {
        fs::write(&file, MIXED).unwrap();
        fs::write(app.path().join("outside.wav"), b"private").unwrap();
        std::os::unix::fs::symlink("../outside.wav", dir.join("tap.wav")).unwrap();
        refused(valid(), "haptics/tap.wav");
        std::os::unix::fs::symlink("..", dir.join("escape")).unwrap();
        refused(manifest("haptics/escape/haptics/tap.ahap"), "escape");
    }
}
