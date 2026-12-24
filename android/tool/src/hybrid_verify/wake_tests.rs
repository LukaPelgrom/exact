use super::verify;

#[test]
fn wake_needs_both_sides_of_the_reader_only_when_selected() {
    for held in [false, true] {
        let prop = if held { " wakelock=\"screen\"" } else { "" };
        let plan =
            contract::compile(&format!("component App:\n  view:\n    column{prop}\n")).unwrap();
        for class in [false, true] {
            let classes = class
                .then(|| "exact.android.power.WakeNative".to_owned())
                .into_iter()
                .collect();
            for kind in ["T", "U"] {
                let symbol =
                    format!("00000100 {kind} Java_exact_android_power_WakeNative_takeDelta");
                assert_eq!(
                    verify(&plan, false, &classes, &symbol).is_ok(),
                    held == class && held == (kind == "T")
                );
            }
        }
    }
}

#[test]
fn only_progress_apps_ship_the_canvas_indicator() {
    for (control, required) in [("progress", true), ("text \"Hello\"", false)] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {control}\n")).unwrap();
        for present in [false, true] {
            let mut dex = std::collections::HashSet::new();
            if present {
                dex.insert("exact.android.ProgressKt".to_string());
            }
            assert_eq!(verify(&plan, false, &dex, "").is_ok(), required == present);
            dex.insert("exact.android.ProgressStubKt".to_string());
            assert!(verify(&plan, false, &dex, "").is_err());
        }
    }
}

#[test]
fn only_date_apps_ship_the_native_picker() {
    for (control, required) in [
        ("text \"Hello\"", false),
        ("input type=\"text\" aria-label=\"Name\"", false),
        ("input type=\"date\" aria-label=\"Date\"", true),
        ("input type=\"time\" aria-label=\"Time\"", false),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {control}\n")).unwrap();
        let stub = ["exact.android.ExactPickerHostStubKt".to_owned()].into();
        assert!(verify(&plan, false, &stub, "").is_err());
        for present in [false, true] {
            let classes = present
                .then(|| "exact.android.ExactPickerHost".to_owned())
                .into_iter()
                .collect();
            assert_eq!(
                verify(&plan, false, &classes, "").is_ok(),
                required == present,
                "{control}, present={present}"
            );
        }
    }
}

#[test]
fn every_windowed_list_needs_the_complete_placement_bridge_and_plain_apps_omit_it() {
    let class = "exact.android.PlacementNative";
    let exports = ["scale", "answer", "scroll"];
    let chat = include_str!("../../../hybrid/tests/fixtures/list-placement/app.contract");
    let start = chat.replace(r#"scroll-start="end" scrollFollowEnd=true"#, "");
    for (source, selected) in [
        ("component App:\n  view:\n    text \"Hello\"\n", false),
        (start.as_str(), true),
        (chat, true),
    ] {
        let plan = contract::compile(source).unwrap();
        for mask in 0..16 {
            let classes = (mask & 8 != 0)
                .then(|| class.to_string())
                .into_iter()
                .collect();
            let symbols = exports
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, method)| {
                    format!("00000100 T Java_exact_android_PlacementNative_{method}\n")
                })
                .collect::<String>();
            assert_eq!(
                verify(&plan, false, &classes, &symbols).is_ok(),
                mask == if selected { 15 } else { 0 }
            );
        }
    }
}

#[test]
fn launch_facts_need_both_sides_for_time_or_installed_version() {
    for (reads, source) in [
        (false, "component App:\n  view:\n    text \"Hello\"\n"),
        (true, "component App:\n  resource wall = exactTime()\n  view:\n    text wall.timeZone\n"),
        (true, "type Build = { buildNumber: string }\ncomponent App:\n  resource release = exactDelivery() as shape Build\n  view:\n    text release.buildNumber\n"),
    ] {
        let plan = contract::compile(source).unwrap();
        for class in [false, true] {
            let classes = class
                .then(|| "exact.android.WallClockNative".to_owned())
                .into_iter()
                .collect();
            for (create_kind, refresh_kind) in [("T", "T"), ("T", "U"), ("U", "T"), ("U", "U")] {
                let symbols = format!(
                    "00000100 {create_kind} Java_exact_android_WallClockNative_create\n\
                     00000200 {refresh_kind} Java_exact_android_WallClockNative_refresh\n"
                );
                let both_exported = create_kind == "T" && refresh_kind == "T";
                let none_exported = create_kind == "U" && refresh_kind == "U";
                let expected = if reads {
                    class && both_exported
                } else {
                    !class && none_exported
                };
                assert_eq!(
                    verify(&plan, false, &classes, &symbols).is_ok(),
                    expected,
                    "reads={reads} class={class} create={create_kind} refresh={refresh_kind}"
                );
            }
        }
    }
}

#[test]
fn action_bridges_require_both_the_dex_class_and_jni_export_only_when_used() {
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    for (command, bridge) in [
        (r#"haptic("impact-heavy")"#, "HapticNative"),
        (r#"openURL("app-settings:")"#, "OpenUrlNative"),
    ] {
        let action = contract::compile(&format!(
            "component App:\n  action go:\n    {command}\n  view:\n    button \"Go\" press=go\n"
        ))
        .unwrap();
        for (plan, required) in [(&action, true), (&hello, false)] {
            for class in [false, true] {
                let classes = class
                    .then(|| format!("exact.android.{bridge}"))
                    .into_iter()
                    .collect();
                for exported in [false, true] {
                    let kind = if exported { "T" } else { "U" };
                    let symbol = format!("00000100 {kind} Java_exact_android_{bridge}_take");
                    assert_eq!(
                        verify(plan, false, &classes, &symbol).is_ok(),
                        required == class && required == exported,
                        "{bridge} required={required} class={class} exported={exported}"
                    );
                }
            }
        }
    }
}

#[test]
fn root_settings_require_both_the_class_and_export_only_for_persisted_slots() {
    for persist in [false, true] {
        let marker = if persist { " persist" } else { "" };
        let plan = contract::compile(&format!(
            "component App\n  state count = 0{marker}\n  view\n    text `${{count}}`\n"
        ))
        .unwrap();
        for class in [false, true] {
            let classes = class
                .then(|| "exact.android.SettingsNative".to_owned())
                .into_iter()
                .collect();
            for kind in ["T", "U"] {
                let symbol = format!("00000100 {kind} Java_exact_android_SettingsNative_createApp");
                assert_eq!(
                    verify(&plan, false, &classes, &symbol).is_ok(),
                    persist == class && persist == (kind == "T")
                );
            }
        }
    }
}

#[test]
fn seeded_page_bridge_must_match_the_fields_android_publishes() {
    for (field, required) in [
        ("hasFocus: bool", true),
        ("visibilityState: string", true),
        ("persisted: bool, restores: number", false),
        ("platform: string", false),
    ] {
        let plan = contract::compile(&format!(
            "type Page = {{ {field} }}\ncomponent App:\n  resource page = exactPage() as shape Page\n  view:\n    text \"Hello\"\n"
        ))
        .unwrap();
        for class in [false, true] {
            let dex = class
                .then(|| "exact.android.PageNative".to_owned())
                .into_iter()
                .collect();
            for kind in ["T", "U"] {
                let symbol = format!("00000100 {kind} Java_exact_android_PageNative_set");
                assert_eq!(
                    verify(&plan, false, &dex, &symbol).is_ok(),
                    required == class && required == (kind == "T"),
                    "{field}, class={class}, symbol={kind}"
                );
            }
        }
    }
}

#[test]
fn seeded_motion_bridge_matches_the_viewport_fields() {
    let dex = ["exact.android.MotionNative".to_owned()].into();
    let symbol = "00000100 T Java_exact_android_MotionNative_set";
    for (field, required) in [
        ("width: number", false),
        ("prefersReducedMotion: bool", true),
    ] {
        let plan = contract::compile(&format!(
            "type Media = {{ {field} }}\ncomponent App:\n  resource media = exactViewport() as shape Media\n  view:\n    text \"Hello\"\n"
        ))
        .unwrap();
        let empty = Default::default();
        assert_eq!(verify(&plan, false, &empty, "").is_ok(), !required);
        assert_eq!(verify(&plan, false, &dex, symbol).is_ok(), required);
        assert!(verify(&plan, false, &dex, "").is_err());
        assert!(verify(&plan, false, &empty, symbol).is_err());
    }
}
