const _: &str = include_str!("../../ratchets/tab_focus.toml");
use super::generate::root;
use std::{fmt::Write, path::Path};

#[test]
#[ignore = "Build tab keyboard fixtures for the Chrome suite"]
fn tab_stop_publications() {
    let output =
        std::env::var_os("EXACT_TAB_STOPS").expect("Set EXACT_TAB_STOPS to the output directory");
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    std::fs::copy(
        root().join("web/tests/routes/history-app.json"),
        app.join("app.json"),
    )
    .unwrap();
    for (kind, source) in [
        ("routed", ROUTED.into()),
        ("routed-history", include_str!("history.contract").into()),
        ("local-live", LIVE.into()),
        (
            "local-recovery",
            include_str!("focus-recovery.contract").into(),
        ),
        ("local-late", LATE.into()),
        ("local-menus", MENUS.into()),
        ("local-static", standalone(8)),
        ("local-static-large", standalone(64)),
        ("local-plain", PLAIN.into()),
        ("local-dead", dead(false)),
        ("local-dead-live", dead(true)),
        ("local-fixed-roles", FIXED_ROLES.into()),
        ("routed-tab-elsewhere", ELSEWHERE.into()),
        ("routed-tab-elsewhere-deferred", ELSEWHERE.into()),
        ("routed-menu-keys", menu_keys()),
        ("local-authored", authored(false)),
        ("local-mixed-keys", authored(true)),
        ("local-fragment", standalone(8)),
        ("local-fragment-live", LIVE.into()),
        ("local-fragment-recovery", REMOVABLE.into()),
        ("local-fragment-second", standalone(8)),
    ] {
        std::fs::write(app.join("app.contract"), source).unwrap();
        for (mode, development) in [("release", false), ("dev", true)] {
            let cold_entries = match kind {
                "routed-tab-elsewhere" => exact_static_web::ColdEntries::Full,
                "routed-tab-elsewhere-deferred" => exact_static_web::ColdEntries::CompareDeferred,
                _ => exact_static_web::ColdEntries::Automatic,
            };
            let result = exact_static_web::build_with_cold_entries(
                &exact_static_web::Build {
                    app: app.into(),
                    out: Path::new(&output).join(kind).join(mode),
                    development,
                    fragment: match kind {
                        "local-fragment" | "local-fragment-live" | "local-fragment-recovery" => {
                            Some("mount".into())
                        }
                        "local-fragment-second" => Some("second".into()),
                        _ => None,
                    },
                },
                cold_entries,
            );
            assert_eq!(result.exit_code, 0, "{kind}/{mode}: {:?}", result.findings);
            println!("{kind}/{mode}: {}", result.result["files"]);
        }
    }
}

const ROUTED: &str = r#"routes nav
  tab one "/"
  tab two "/two"
component App
  view
    main
      button testId="before"
        text "Before"
      row role="tablist" aria-label="Views" testId="tabs"
        button href="/" role="tab" aria-selected=(nav.tab == "one") testId="one"
          text "One"
        button href="/two" role="tab" aria-selected=(nav.tab == "two") testId="two"
          text "Two"
      button testId="after"
        text "After"
"#;

const LIVE: &str = r#"component App
  state removed = false
  state lastKey = ""
  action remove
    removed = true
  action toggle(value: bool)
    removed = value
  action keySeen(k: string)
    lastKey = k
  view
    main
      button press=remove testId="before"
        text "Remove first tab"
      row role="tablist" aria-label="Views" testId="tabs"
        column keydown=keySeen
          button role="tab" aria-selected=true testId="key-tab"
            text "Authored key"
        button role="tab" aria-selected=true display=(removed ? "none" : "block") testId="one"
          text "One"
        button role="tab" testId="two"
          text "Two"
      button testId="after"
        text "After"
      input type="checkbox" checked=removed change=toggle aria-label="Hide first tab"
      text lastKey testId="last-key"
"#;

const REMOVABLE: &str = r#"component App:
  state visible = true
  action remove:
    visible = false
  view:
    row role="tablist":
      if visible:
        button "First" role="tab" press=remove testId="first"
      button "Last" role="tab" testId="last"
"#;

const MENUS: &str = r#"component App:
  state seen = 0
  action remember(value: string):
    seen = seen + 1
  action left:
    seen = seen + 1
  view:
    main:
      button "Menu" popovertarget="menu" testId="menu-button"
      column id="menu" popover="auto" role="menu" position="absolute":
        button "Cut" testId="cut"
        button "More" popovertarget="more" testId="more-button"
        button "Find" popovertarget="find" testId="find-button"
        button "Note" popovertarget="note" testId="note-button"
      column id="more" popover="auto" role="menu" position="absolute":
        button "Paste" testId="paste"
        button "Clear" testId="clear"
      column id="find" popover="auto" position="absolute":
        button "Next" testId="next"
      column id="note" popover="manual" position="absolute":
        button "Write" testId="write"
      button "Single" popovertarget="single" testId="single-button"
      column id="single" popover="auto" role="menu" position="absolute" focusout=left:
        button "Only" testId="only"
      button "Pinned" popovertarget="pinned" testId="pinned-button"
      column id="pinned" popover="manual" role="menu" position="absolute":
        button "Kept" testId="kept"
      button "Own" popovertarget="own" testId="own-button"
      column id="own" popover="auto" role="menu" position="absolute" keyup=remember:
        button "Held" testId="held"
      button "After" testId="after"
"#;

const PLAIN: &str = r#"component App
  view
    button role="button"
      text "[role=tablist] [role=tab] ArrowRight tabindex"
"#;

const LATE: &str = r#"component App
  state shown = false
  action show(value: bool)
    shown = value
  view
    main
      input type="checkbox" checked=shown change=show testId="show" aria-label="Show tabs"
      if shown
        row role="tablist"
          button role="tab" aria-selected=true testId="one"
            text "One"
          button role="tab" testId="two"
            text "Two"
"#;

fn standalone(count: usize) -> String {
    let mut source = String::from(
        r#"component App
  view
    main
      button testId="before"
        text "Before"
      row role="tablist" aria-label="Views" testId="tabs"
        button role="tab" aria-selected=true testId="one"
          text "One"
        column testId="wrapper"
          button role="tab" testId="two"
            text "Two"
        row role="tablist" aria-label="Nested views" testId="inner"
"#,
    );
    for i in 0..count {
        writeln!(
            source,
            "          button role=\"tab\" testId=\"inner-{i}\"\n            text \"Inner\""
        )
        .unwrap();
    }
    source.push_str(
        r#"      button testId="after"
        text "After"
      dialog aria-label="Late views" testId="dialog"
        button testId="close"
          text "Close"
        row role="tablist" aria-label="Late views"
          button role="tab" aria-selected=true testId="late-one"
            text "Late one"
          button role="tab" testId="late-two"
            text "Late two"
      row role="tablist" aria-label="Hidden selection"
        button role="tab" aria-selected=true display="none" testId="covered-one"
          text "Covered"
        button role="tab" testId="covered-two"
          text "Visible"
      row role="tablist" aria-label="Inert selection"
        button role="tab" aria-selected=true inert=true testId="inert-one"
          text "Inert"
        button role="tab" testId="inert-two"
          text "Reachable"
"#,
    );
    source
}

fn dead(live: bool) -> String {
    let control = if live {
        "      input type=\"checkbox\" checked=changed change=toggle aria-label=\"Changed\" testId=\"changed\"\n"
    } else {
        ""
    };
    format!(
        r#"component App
  state changed = false
  action toggle(value: bool)
    changed = value
  view
    main
{control}      if false
        row role="tablist"
          button role="tab"
            text "Unreachable"
"#
    )
}

const FIXED_ROLES: &str = r#"component App
  view
    main
      for item in ["group", "region"] key=item
        row role=item
          text item
"#;

const ELSEWHERE: &str = r#"routes nav
  tab home "/" render=request
  tab other "/other" render=request
component App
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=follow
      link href="/other" testId="elsewhere-link"
        text "Other"
      if top(nav).name == "other"
        row role="tablist"
          button role="tab" testId="one"
            text "One"
          button role="tab" testId="two"
            text "Two"
      else
        text "Home"
"#;

/// One route handles its menu's keys. The other needs the roving script. The text makes a release
/// publish each route as its own template.
fn menu_keys() -> String {
    let filler: String = (0..35)
        .map(|i| {
            format!("          text \"Paragraph {i} describes one part of the page at length\"\n")
        })
        .collect();
    format!(
        r#"routes nav
  tab home "/" render=build
  tab other "/other" render=build
component App
  state seen = ""
  state large = false
  action remember(k: string)
    seen = k
  action grow
    large = true
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${{top(nav).id}}` navigate=follow
      link href="/" testId="home-link"
        text "Home"
      link href="/other" testId="other-link"
        text "Other"
      if top(nav).name == "home"
        column
          button "Menu" popovertarget="menu" testId="menu-button"
          column id="menu" popover="auto" role="menu" position="absolute" keydown=remember
            button "Cut" testId="cut"
            button "Copy" testId="copy"
          button "After" testId="after"
          text seen testId="seen"
{filler}
      if top(nav).name == "other"
        column
          row role="radiogroup" aria-label="Size"
            button role="radio" aria-checked=(!large) testId="small"
              text "Small"
            button role="radio" aria-checked=large press=grow testId="large"
              text "Large"
{filler}
"#
    )
}

fn authored(mixed: bool) -> String {
    let mut source = String::from(
        r#"component App
  state seen = ""
  action remember(k: string)
    seen = k
  action rememberList(k: string)
    seen = `List ${k}`
  action focused
    seen = "Focused"
  view
    main
      row role="tablist" testId="tabs"
        button role="tab" keyup=remember testId="one"
          text "One"
        button role="tab" testId="two"
          text "Two"
      row role="tablist" keydown=rememberList
        button role="tab" testId="list-one"
          text "List one"
        button role="tab" testId="list-two"
          text "List two"
      text seen testId="seen"
"#,
    );
    if mixed {
        source.push_str(
            r#"      row role="tablist"
        button role="tab" testId="free-one"
          text "Free one"
        button role="tab" focus=focused testId="free-two"
          text "Free two"
"#,
        );
    }
    source
}
