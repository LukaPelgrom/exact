//! The dialog transaction ships its popover stack only where a popover can be open when the
//! dialog opens (`popovers`): a node with a `popover`, or a fragment in a host's document.
use super::*;

/// Every spelling of the popover stack, as the helper and the turn hooks print it, with the fact
/// that admits it.
const GATED: (&str, [&str; 9]) = (
    "popovers",
    [
        "const pStack=new Map();",
        "addEventListener('beforetoggle',",
        "function prepareDialogs(o,p){",
        "document.querySelectorAll('[popover]:popover-open')",
        "function restoreDialogs(f,p){",
        "q.showPopover(",
        "_po=[]",
        "prepareDialogs(_d,_po)",
        "restoreDialogs(_df,_po)",
    ],
);

/// The spellings a script gets wrong against its fact: shipped while the fact is false, or
/// missing while it is true.
fn misplaced(script: &str, admitted: bool) -> Vec<&'static str> {
    GATED
        .1
        .into_iter()
        .filter(|spelling| script.contains(spelling) != admitted)
        .collect()
}

/// A dialog a refused turn can open, beside `view`.
fn source(view: &str) -> String {
    format!(
        "component App\n  state count = 0\n  action reveal\n    count = count + 1\n    showModal(\"confirm\")\n  view\n    column\n      button press=reveal testId=\"reveal\"\n        text \"Reveal\"\n      dialog id=\"confirm\" aria-label=\"Confirm\" max-width=\"none\" max-height=\"none\"\n        text \"Confirm\"\n{view}"
    )
}

fn published(source: &str, development: bool, fragment: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let manifest = serde_json::json!({
        "name": "Dialog popovers",
        "app": {"id": "dev.exact.fixture.dialog-popovers", "name": "Dialog popovers"},
    });
    std::fs::write(dir.path().join("app.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let result = crate::build(&crate::Build {
        app: dir.path().into(),
        out: dir.path().join("site"),
        development,
        fragment: fragment.map(Into::into),
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::read_to_string(dir.path().join("site/index.html")).unwrap()
}

#[test]
fn dialogs_need_a_name_even_with_a_heading() {
    let source = r#"component App:
  view:
    main:
      dialog:
        h2 "Delete note?"
      column role="alertdialog" aria-label=" " title="  ":
        text "Save changes?"
      view role="DIALOG" aria-labelledby=""
      dialog role="alertdialog" gap=4:
        text "Discard changes?"
        button "Cancel"
      dialog aria-labelledby="heading":
        h2 "Settings" id="heading"
      dialog role="alertdialog":
        text "Remove item?"
        button "Cancel"
      dialog title=""
"#;
    let (_temp, request) = crate::regressions_tests::fixture(source);
    let findings = crate::check_source(&request.app.join("app.contract"), source);
    let mut lines = Vec::new();
    for finding in &findings {
        assert_eq!(finding.id, "web.input-invalid", "{finding:?}");
        assert!(finding.message.contains("accessible name"), "{finding:?}");
        assert!(finding.fixes[0].title.contains("aria-labelledby"));
        let range = finding.range.as_ref().unwrap();
        assert_eq!(range.file, "app.contract");
        assert_eq!(range.column, 7);
        lines.push(range.line);
    }
    lines.sort_unstable();
    assert_eq!(lines, [4, 6, 8, 9, 17], "{findings:?}");
}

#[test]
fn title_names_dialog_elements_and_roles() {
    let html = crate::expr_tests::build(
        r#"component App:
  view:
    main:
      dialog title="Account"
      view role="dialog" title="Settings"
      view role="alertdialog" title="Discard changes?"
      Panel(caption="Profile")
component Panel:
  props:
    caption: string
  view:
    dialog title=caption
"#,
    )
    .unwrap();
    for title in ["Account", "Settings", "Discard changes?", "Profile"] {
        assert!(html.contains(&format!(r#"title="{title}""#)), "{html}");
    }
}

#[test]
fn a_shared_dialog_reports_a_missing_name_once() {
    let source = r#"component App:
  view:
    main:
      Panel(caption="Account")
      Panel(caption="")
      Panel(caption=" ")
component Panel:
  props:
    caption: string
  view:
    dialog title=caption
"#;
    let (_temp, request) = crate::regressions_tests::fixture(source);
    let findings = crate::check_source(&request.app.join("app.contract"), source);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].message.contains("accessible name"));
    assert_eq!(findings[0].range.as_ref().unwrap().line, 11);
}

#[test]
fn dialog_names_can_follow_state() {
    let html = crate::expr_tests::build(
        r#"component App:
  state title = "Edit note"
  action rename:
    title = "New note"
  view:
    main:
      button "New" press=rename
      dialog aria-label=title
      view role="dialog" title=title
"#,
    )
    .unwrap();
    assert!(html.contains(r#"aria-label="Edit note""#));
    assert!(html.contains("'aria-label'"));
    assert!(html.contains(r#"title="Edit note""#));
    assert!(html.contains("'title'"));
}

#[test]
fn dialog_can_clear_both_browser_size_limits() {
    let page = published(&source(""), false, None);
    assert!(page.contains("max-width:none;"));
    assert!(page.contains("max-height:none;"));
}

#[test]
fn closed_popover_css_follows_the_elements_that_can_open() {
    // The surrounding view already has a flex column and a separate dialog.
    let page = |view| crate::expr_tests::build(&source(view)).unwrap();
    let menu = "[popover]:not(:popover-open){display:none!important}";
    let dialog = "[popover]:not(dialog[open],:popover-open){display:none!important}";
    assert!(!page(r#"      view popover="auto""#).contains("[popover]:not("));
    for view in [
        r#"      column popover="auto""#,
        r#"      text "Hint" popover="manual" line-clamp=2"#,
        r#"      if count > 0
        view popover="auto" display=(count == 1 ? "grid" : "flex")"#,
    ] {
        assert!(page(view).contains(menu), "{view}");
    }
    let mixed = r#"      column popover="auto"
      dialog popover="manual" aria-label="Edit""#;
    assert!(page(mixed).contains(dialog));
}

#[test]
fn a_plain_static_popover_needs_no_visibility_rule() {
    let html =
        crate::expr_tests::build("component App\n  view\n    view popover=\"auto\"\n").unwrap();
    assert!(html.contains("popover=\"auto\""));
    assert!(!html.contains("<script") && !html.contains("[popover]:not("));
}

#[test]
fn a_windowed_popover_needs_the_rule_only_when_the_row_sets_display() {
    for (row, block) in [
        ("view", false),
        (r#"link href="https://example.org/""#, true),
    ] {
        let html = crate::expr_tests::build(&format!(
            r#"component App
  view
    list virtualized=true height=100
      for i in range(10) key=i
        {row} popover="auto" height=20
          text i.toString()
"#
        ))
        .unwrap();
        assert!(html.contains("window-rail") && html.contains("popover=\"auto\""));
        assert_eq!(html.contains("display:block;"), block, "{row}");
        assert_eq!(html.contains("[popover]:not("), block, "{row}");
    }
}

#[test]
fn a_managed_preview_supplies_display_on_a_popover() {
    let html = crate::expr_tests::build(
        r#"component App
  state count = 0
  action loaded
    count = count + 1
  view
    iframe src="https://preview.example.org/" sandbox="allow-scripts" title="Preview" popover="manual" load=loaded
"#,
    )
    .unwrap();
    assert!(html.contains("<exact-preview") && html.contains("display:inline-block"));
    assert!(html.contains("[popover]:not(:popover-open){display:none!important}"));
}

/// A dialog page with no popover ships none of the stack, nor does one whose menu is not a
/// popover; a `popover` on any node, or a fragment build, ships all of it, in release and
/// development.
#[test]
fn seeded_popover_stack_ships_only_with_a_popover_source() {
    let bare = source("");
    let pages = [
        (bare.clone(), None, false),
        // A menu is in the top layer only as a popover.
        (
            source("      column role=\"menu\"\n        text \"Menu\"\n"),
            None,
            false,
        ),
        (
            source("      column popover=\"auto\" role=\"menu\"\n        text \"Menu\"\n"),
            None,
            true,
        ),
        (bare, Some("embed"), true),
    ];
    for (source, fragment, admitted) in &pages {
        let compiled = contract::compile(source).unwrap();
        let plan = Plan::new(&compiled);
        assert!(transactional(&plan), "{source}");
        assert_eq!(popovers(&plan, fragment.is_some()), *admitted, "{source}");
        for development in [false, true] {
            let html = published(source, development, *fragment);
            assert_eq!(
                misplaced(&html, *admitted),
                Vec::<&str>::new(),
                "{} {source} {fragment:?} development={development}",
                GATED.0
            );
        }
    }
}

/// The same check refuses the stack forced onto a page without a popover, and the stack
/// dropped from a page with one, through the hooks and helper a page's script is written from.
#[test]
fn seeded_popover_stack_refuses_a_forced_fact() {
    let script = |source: &str, popovers: bool| {
        let compiled = contract::compile(source).unwrap();
        let plan = Plan::new(&compiled);
        let template = turn_template(&plan, include_str!("mutation.js"), popovers).unwrap();
        wire(&plan, template, false, popovers, false).unwrap()
    };
    let bare = source("");
    let menu = source("      column popover=\"auto\" role=\"menu\"\n        text \"Menu\"\n");
    assert_eq!(misplaced(&script(&bare, false), false), Vec::<&str>::new());
    assert_eq!(misplaced(&script(&menu, true), true), Vec::<&str>::new());
    // Seed: the stack emitted on a popover-free page.
    assert_eq!(misplaced(&script(&bare, true), false), GATED.1);
    // Seed: the stack dropped from a page with a popover.
    assert_eq!(misplaced(&script(&menu, false), true), GATED.1);
}

/// A component that receives its dialog's id as a prop closes the dialog with the folded constant,
/// as it opens it.
#[test]
fn a_prop_dialog_id_folds_for_close_as_for_show_modal() {
    let page = published(
        "component App\n  view\n    Confirm(id=\"confirm\")\ncomponent Confirm\n  props\n    id: string\n  action open\n    showModal(id)\n  action dismiss\n    close(id)\n  view\n    column\n      button press=open\n        text \"Open\"\n      dialog id=id aria-label=\"Confirm\"\n        button press=dismiss\n          text \"Close\"\n",
        false,
        None,
    );
    assert!(page.contains("[openBrowserDialog,\"confirm\"]"));
    assert!(page.contains("[closeBrowserDialog,\"confirm\"]"));
}
