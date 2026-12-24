fn source(list: &str) -> String {
    format!(
        "component App\n  view\n    list virtualized=true listStyle=\"none\" height=200 {list}\n      for i in range(40) key=i\n        row height=40\n          text `Row ${{i}}`\n"
    )
}

fn plan(list: &str) -> exact_plan::Plan {
    contract::compile(&source(list)).unwrap()
}

fn list_app() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"com.example.list","name":"List"}}"#,
    )
    .unwrap();
    dir
}

#[test]
fn windowed_lists_link_the_native_consumer_for_anchor_and_end_placement() {
    let eager = source("").replace("virtualized=true", "virtualized=false");
    let hello = include_str!("../../../../apps/hello/app.contract");
    for (plan, places) in [
        (plan(""), true),
        (plan("scrollFollowEnd=true"), true),
        (plan("scroll-start=\"end\""), true),
        (contract::compile(&eager).unwrap(), false),
        (contract::compile(hello).unwrap(), false),
    ] {
        let mut sources = Vec::new();
        let selected = super::select(&plan, true, false, &mut sources).unwrap();
        assert_eq!(selected, places);
        assert_eq!(
            sources
                .iter()
                .any(|s| s.ends_with("apple/list-placement/ListPlacement.swift")),
            places
        );
        assert_eq!(
            sources
                .iter()
                .any(|s| s.ends_with("apple/list-placement/AppliedPlacement.swift")),
            places
        );
        assert_eq!(crate::selection::native_hints(&plan), places);
    }
}

#[test]
fn an_image_list_opens_at_the_end_with_its_own_publisher() {
    let source = include_str!("../../../images/tests/scroll/placement.contract");
    let plan = contract::compile(source).unwrap();
    let dir = list_app();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    crate::admit_ios_plan(&plan, dir.path(), false).unwrap();
    let companion = crate::selection::native(&plan, "Image");
    let reports = crate::selection::reports(&plan);
    let native = crate::selection::native_hints(&plan);
    assert!(companion && reports && native);
    let inputs = super::CapturedInputs::for_plan(&plan, false, reports, companion, false);
    let mut sources = Vec::new();
    assert!(super::select(&plan, inputs.is_some(), false, &mut sources).unwrap());
    assert!(sources[0].ends_with("apple/list-placement/ListPlacement.swift"));
    let (header, swift) = super::scene_headers(false, false, native, true, companion, false);
    assert!(header.contains("ExactSceneScrollPlacement"));
    assert!(swift.contains("case `scrollplacement`"));
    let (mut header, mut swift) = super::images::image_api(false).unwrap();
    super::emit(inputs.unwrap(), companion, &mut header, &mut swift);
    assert!(header.contains("bool exact_images_clock_shown_placed("));
    assert!(swift.contains("let exact_snapshot_row = exact_images_snapshot_row\n"));
    assert!(
        header.contains("bool exact_clock_shown_list_coast(void *, uint32_t, double *, double *);")
    );
    assert!(swift.contains("let exact_session_list_coast = exact_clock_shown_list_coast"));
    assert!(swift.contains("let exact_session_placed = exact_images_clock_shown_placed\n"));
    assert!(swift.contains("let exact_session_place_lists = exact_clock_shown_place_lists\n"));
}

#[test]
fn a_product_without_the_consumer_refuses_a_list_that_starts_at_its_end() {
    let end = plan("scroll-start=\"end\"");
    let follow = plan("scrollFollowEnd=true");
    for (captured, resident) in [(true, true), (false, false)] {
        let mut sources = Vec::new();
        let refused = super::select(&end, captured, resident, &mut sources).unwrap_err();
        assert!(
            refused.to_string().contains("list.window-policy"),
            "{refused}"
        );
        assert!(!super::select(&follow, captured, resident, &mut sources).unwrap());
        assert!(sources.is_empty());
    }
}

#[test]
fn resident_and_origin_lists_can_follow_but_cannot_open_at_the_end() {
    let dir = list_app();
    let app = dir.path();
    for (attr, end) in [
        ("scrollFollowEnd=true", false),
        ("scroll-start=\"end\"", true),
    ] {
        std::fs::write(app.join("app.contract"), source(attr)).unwrap();
        let resident = super::super::resident::Resident::preflight("list", app);
        let origin = crate::admit_ios_plan(&plan(attr), app, true);
        if end {
            let error = resident.unwrap_err();
            assert!(error.to_string().contains("scroll-start"), "{error}");
            assert!(origin
                .unwrap_err()
                .iter()
                .any(|r| r.key.as_deref() == Some("list.window-policy")));
        } else {
            resident.unwrap();
            origin.unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn seeded_late_gesture_callbacks_cannot_move_a_recycled_list() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("main.swift");
    let harness = include_str!("../../tests/list/Placement.swift");
    let hooks = super::HOOKS
        .lines()
        .filter(|line| line.contains("Hook("))
        .collect::<Vec<_>>()
        .join("\n");
    let progress = include_str!("../../../list-placement/AppliedPlacement.swift");
    let host =
        include_str!("../../../list-placement/ListPlacement.swift").replace("import UIKit", "");
    std::fs::write(&script, format!("{harness}\n{hooks}\n{progress}\n{host}")).unwrap();
    let mut args = crate::strings(&["swift", "-swift-version", "6", "-warnings-as-errors"]);
    args.push(script.display().to_string());
    crate::run("xcrun", &args).unwrap();
}

#[test]
fn the_hooks_call_the_captured_entries() {
    let (mut header, mut swift) = (String::new(), String::new());
    let inputs = super::CapturedInputs {
        clock: true,
        shown: true,
    };
    super::emit(inputs, false, &mut header, &mut swift);
    assert!(header.contains("bool exact_clock_shown_placed(void *, uint64_t, uint32_t, const ExactSceneTarget *, uint32_t, uint32_t, uint32_t, double, double, bool);"));
    assert!(swift.contains("let exact_session_place_lists = exact_clock_shown_place_lists\n"));
    assert!(swift.contains(
        "func applyListPlacementsHook(_ view: SessionView) { view.applyListPlacements() }"
    ));
}
