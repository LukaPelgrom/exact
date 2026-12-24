//! Pages that hide the navigation bar in the window toolbar (LLP 1252 D3).
use super::exercise_list_fixture;

#[test]
#[ignore = "pushes pages that hide the navigation bar in an AppKit window"]
fn a_hidden_bar_removes_back_from_the_toolbar() {
    exercise_list_fixture(
        false,
        "Chromeless",
        include_str!("chromeless.contract"),
        include_str!("ChromelessWindow.swift"),
    );
}

fn follow(case: &str, contract: &str, steps: &str) {
    let window = include_str!("BarSteps.swift");
    exercise_list_fixture(
        false,
        case,
        contract,
        &format!("private let steps: [(String, [String]?)] = {steps}\n{window}"),
    );
}

#[test]
#[ignore = "opens a split inside a tab beside a leading search field"]
fn every_page_hides_back_in_a_tabbed_split() {
    follow(
        "BarTabs",
        include_str!("bar-tabs.contract"),
        r#"[
          ("folder", ["Back", "Search"]),
          ("bare", ["Back", "Search"]),
          ("back", ["Back", "Search"]),
          ("quiet", nil),
          ("bare", nil),
          ("info", nil),
          ("back", nil),
          ("auto", ["Back"]),
          ("back", nil),
          ("back", nil),
          ("compose", nil),
          ("step", nil),
          ("sheet-bar", ["Back"]),
          ("sheet-bar", nil),
        ]"#,
    );
}

#[test]
#[ignore = "mounts only the current page in an AppKit window"]
fn the_only_mounted_page_decides_back() {
    follow(
        "BarSingle",
        include_str!("bar-single.contract"),
        r#"[("next", nil), ("next", nil), ("bar", ["Back"]), ("bar", nil), ("back", nil)]"#,
    );
}

#[test]
fn only_an_app_that_can_hide_its_bar_links_the_rule() {
    let config = exact_macos::MacosAppConfig::defaults_for("Bar");
    for (bar, linked) in [
        (r#"navigationBar="none""#, true),
        (r#"navigationBar=(bare ? "none" : "auto")"#, true),
        (r#"navigationBar=(bare ? "auto" : "transparent")"#, false),
        (r#"navigationBar=mode"#, false),
        (r#"navigationBar=plain"#, false),
        (r#"navigationBar=alternate"#, true),
        (r#"navigationBar="auto""#, false),
        (r#"navigationScroll="rows""#, false),
    ] {
        let plan = contract::compile(&format!(
            r#"routes nav:
  home "/"
component App:
  state bare = true
  state mode = "auto"
  state alternate = "transparent"
  state plain = "auto"
  state saved = ""
  action change:
    let before = plain
    plain = "transparent"
    saved = before
  action toggle:
    mode = bare ? "auto" : "transparent"
    alternate = bare ? "none" : "transparent"
    bare = !bare
  view:
    main navigationKey=`${{top(nav).id}}`:
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}` {bar}:
          scroll id="rows" height=80:
            button "Bar" press=toggle
            button saved press=change
"#
        ))
        .unwrap();
        let selected = exact_macos::select::select_for_plan(&plan, &config, true);
        assert!(selected.nav_chrome, "{bar}");
        let (_, swift) = exact_macos::build::emit_links(&selected);
        assert_eq!(swift.contains("let modes = pages"), linked, "{bar}");
    }
}
