use super::*;

#[test]
fn seeded_layout_and_name_follow_the_selected_tab_and_its_stack() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  tab home "/":
    detail "/detail"
  tab list "/list"
component App:
  action showList:
    nav = select(nav, "list")
  action open:
    nav = push(nav, "/detail")
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for t in nav.tabs key=t.name:
        column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0:
          for e in t.stack key=e.id:
            column navigationKey=`${e.id}` position="absolute" inset=0:
              button `Open ${e.name}` press=open testId=`open-${e.name}` width=120 height=44
      row role="tablist":
        button "List" role="tab" aria-controls="panel-list" press=showList testId="list"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "retained entries":
  expect layout "open-home" width == 120
  expect name "open-home" == "Open home"
  expect layout "open-list" width == 120
  expect name "open-list" == "Open list"
  tap "open-home"
  expect layout "open-detail" width == 120
  expect name "open-detail" == "Open detail"
  expect layout "open-home" width == 120
  expect name "open-home" == "Open home"
  tap "list"
  expect layout "open-list" width == 120
  expect name "open-list" == "Open list"
  expect layout "open-detail" width == 120
  expect name "open-detail" == "Open detail"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.test.contract");
    let rows = failures(&out);
    assert_eq!(rows.len(), 1, "{:?}", out.findings);
    assert_eq!(
        rows[0].1,
        ["open-list", "open-home", "open-detail"]
            .map(|id| [
                format!("{id:?} is covered by another route"),
                format!("no accessible control has test ID {id:?}"),
            ])
            .concat()
    );
}

#[test]
fn selected_tab_keeps_its_split_placeholder() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  tab home "/" Page
  tab inbox "/inbox" split Page width=240 minWidth=600 empty=Empty:
    item "/item" Page
component App:
  action pick(name: string):
    nav = select(nav, name)
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      outlet
      row role="tablist":
        button "Home" role="tab" aria-controls="panel-home" press=pick("home")
        button "Inbox" role="tab" aria-controls="panel-inbox" press=pick("inbox")
component Page:
  view:
    text "Page"
component Empty:
  state touched = false
  action touch:
    touched = true
  view:
    button (touched ? "Selected" : "Select") testId="empty" press=touch width=120

test "empty detail on the second tab":
  size 1024x768
  at "/inbox"
  expect layout "empty" width == 120
  expect name "empty" == "Select"
  tap "Select"
  expect name "empty" == "Selected"
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.contract");
    assert_eq!(out.text, "1 tests, 0 failed", "{:?}", out.findings);
}

#[test]
fn hostless_back_dispatches_active_navigation_back_guard_with_display_none() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  home "/":
    entry "/entry"
  notfound

component App:
  state saved = false
  action edit:
    nav = push(nav, "/entry")
  action close:
    saved = true
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      if top(nav).name == "home":
        button "Edit" press=edit testId="edit"
      else:
        button "Back" id="back" press=close display="none"
        text "Editing"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "Back dispatches the active page guard":
  tap "edit"
  back
  expect state saved == true
  expect tree has "edit"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn hostless_back_guards_nested_routes_and_skips_inactive_tabs() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  tab home "/":
    entry "/entry":
      preview "/entry/preview"
  tab settings "/settings"
  notfound

component App:
  state dirty = false
  state prompted = 0
  action openEntry:
    nav = push(nav, "/entry")
  action openPreview:
    nav = push(nav, "/entry/preview")
  action markDirty:
    dirty = true
  action leave:
    if dirty:
      prompted = prompted + 1
    else:
      nav = back(nav)
  action pickSettings:
    nav = select(nav, "settings")
  action pickHome:
    nav = select(nav, "home")
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back":
      button "Home" press=pickHome testId="home-tab"
      button "Settings" press=pickSettings testId="settings-tab"
      for tab in nav.tabs key=tab.name:
        for entry in tab.stack key=entry.id:
          column navigationKey=`${entry.id}`:
            if entry.name == "home":
              button "Edit" press=openEntry testId="open-entry"
            if entry.name == "entry":
              button "Back" id="back" press=leave display="none"
              button "Dirty" press=markDirty testId="dirty"
              button "Preview" press=openPreview testId="preview"
              text "Editor" testId="editor-marker"
            if entry.name == "preview":
              text "Preview" testId="preview-marker"
            if entry.name == "settings":
              text "Settings" testId="settings-marker"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "Dirty editor intercepts Back while unguarded routes and other tabs do not":
  tap "open-entry"
  tap "dirty"
  back
  expect state prompted == 1
  expect tree has "editor-marker"
  tap "settings-tab"
  back
  expect state prompted == 1
  tap "home-tab"
  tap "preview"
  back
  expect state prompted == 1
  expect tree has "editor-marker"
  expect tree missing "preview-marker"

test "Clean editor pops through its guard":
  tap "open-entry"
  back
  expect state prompted == 0
  expect tree missing "editor-marker"
  expect tree has "open-entry"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "2 tests, 0 failed");
}

#[test]
fn hostless_back_refuses_disabled_guard_and_skips_inert_guard() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"routes nav:
  home "/":
    entry "/entry"
  notfound

component App:
  state locked = true
  state muted = false
  state guardHits = 0
  action openEntry:
    nav = push(nav, "/entry")
  action mute:
    muted = true
  action guard:
    guardHits = guardHits + 1
  view:
    main navigationBack="back":
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}`:
          if entry.name == "home":
            button "Edit" press=openEntry testId="open-entry"
          if entry.name == "entry":
            column inert=muted:
              button "Back" id="back" press=guard disabled=locked display="none"
            button "Mute" press=mute testId="mute"
            text "Editing" testId="editing"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "Disabled guard drops Back":
  tap "open-entry"
  back

test "Inert guard is skipped and Back pops":
  tap "open-entry"
  tap "mute"
  back
  expect state guardHits == 0
  expect tree missing "editing"
  expect tree has "open-entry"
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(outcome.text, "2 tests, 1 failed");
    let ran = failures(&outcome);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(
        ran[0]
            .1
            .iter()
            .any(|msg| msg.contains("the Contract test's Back was refused")),
        "{ran:?}"
    );
    assert!(ran[1].1.is_empty(), "{ran:?}");
}
