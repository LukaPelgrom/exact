use exact_macos::{
    admit_plan,
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};

const APP: &str = r#"component App:
  state log = ""
  action turn(e: WheelEvent):
    log = `${e.deltaX} ${e.offsetY} ${e.phase} ${e.momentum}`
  action swipe(e: HistorySwipeEvent):
    log = `${e.phase} ${e.direction} ${e.amount}`
  view:
    main navigationKey="root" historyswipe=swipe:
      scroll wheel=turn height=100:
        text log
"#;

#[test]
fn only_appkit_links_wheel_and_history_input() {
    let dir = tempfile::tempdir().unwrap();
    let config = MacosAppConfig::defaults_for("Wheel");
    for source in [
        APP.to_owned(),
        APP.replace(" historyswipe=swipe", ""),
        APP.replace(" wheel=turn", ""),
    ] {
        let plan = contract::compile(&source).unwrap();
        admit_plan(&plan, dir.path(), false).unwrap();
        assert!(exact_core_link::admit_ios(&plan, false).is_err());
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.native_hints && selected.captured.is_some_and(|c| c.shown));
        let (_, swift) = emit_links(&selected);
        assert!(swift.contains("wheelInput.route("));
        assert_eq!(
            swift.contains("var wheelNode: UInt32?")
                && swift.contains("currentEvent?.type == .scrollWheel"),
            source.contains(" wheel=turn")
        );
        assert_eq!(
            swift.contains("trackSwipeEvent("),
            source.contains("historyswipe=")
        );
    }
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    let (_, swift) = emit_links(&select_for_plan(&hello, &config, true));
    assert!(!swift.contains("trackSwipeEvent(") && !swift.contains("wheelInput.route("));
    assert!(!swift.contains("wheelNode"));
    assert!(!include_str!("../../swift/Text.swift").contains("wheelNode"));
}

#[test]
fn wheel_veto_is_closed_and_propagation_controls_stay_keyboard_only() {
    let dir = tempfile::tempdir().unwrap();
    for (command, expected) in [
        ("preventDefault()", true),
        ("if e.ctrlKey:\n      preventDefault()", false),
        ("stopPropagation()", false),
    ] {
        let plan = contract::compile(&APP.replace(
            "log = `${e.deltaX}",
            &format!("{command}\n    log = `${{e.deltaX}}"),
        ))
        .unwrap();
        let result = admit_plan(&plan, dir.path(), false);
        assert_eq!(result.is_ok(), expected, "{command}: {result:?}");
        if command.contains("if ") {
            assert!(result
                .unwrap_err()
                .iter()
                .any(|r| r.key.as_deref() == Some("handlers.event.wheel") && !r.sites.is_empty()));
        }
    }
    let history = contract::compile(&APP.replace(
        "log = `${e.phase}",
        "stopPropagation()\n    log = `${e.phase}",
    ))
    .unwrap();
    assert!(admit_plan(&history, dir.path(), false).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn native_wheel_ownership_and_history_tracking_are_session_local() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    let input = [
        include_str!("../../swift/Wheel.swift"),
        include_str!("../../swift/HistorySwipe.swift"),
    ]
    .join("\n")
    .replace("NSEvent", "WheelEventDouble")
    .replace("NSWindow", "WheelWindow")
    .replace("history_visit", "historyVisit");
    std::fs::write(&source, input + include_str!("../WheelHistory.swift")).unwrap();
    let result = std::process::Command::new("xcrun")
        .arg("swift")
        .arg(source)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn component_wheel_rejects_a_conditional_veto() {
    let source = r#"component App:
  state stop = true
  action veto:
    if stop:
      preventDefault()
  action observe:
    stop = !stop
  view:
    column:
      Pad(turn=veto)
      Pad(turn=observe)

component Pad(turn: action()):
  view:
    text "Scroll" wheel=turn
"#;
    let dir = tempfile::tempdir().unwrap();
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    let errors = admit_plan(&plan, dir.path(), false).unwrap_err();
    assert!(errors
        .iter()
        .any(|e| e.key.as_deref() == Some("handlers.event.wheel")));
}

#[test]
fn bound_history_without_swipes_selects_the_native_back_policy() {
    let source = r#"routes nav:
  home "/"
  page "/page"
component App:
  state ways = "none"
  action allow:
    ways = "back"
  view:
    main navigationKey="root" navigationHistory=ways:
      button "Allow" press=allow
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          text e.name
"#;
    let plan = contract::compile(source).unwrap();
    let dir = tempfile::tempdir().unwrap();
    admit_plan(&plan, dir.path(), false).unwrap();
    let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("History"), true);
    assert!(selected.router && selected.native_hints && !selected.history_swipe);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains("e.back_withheld != 0"));
    assert!(!swift.contains("trackSwipeEvent("));
}
