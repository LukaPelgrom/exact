#[test]
#[ignore = "runs the offscreen AppKit split view on the worker"]
fn retained_position_on_split() {
    exercise_split(true);
}

#[test]
#[ignore = "runs the offscreen AppKit split view on the main thread"]
fn retained_split_on_main() {
    exercise_split(false);
}

fn exercise_split(worker: bool) {
    super::exercise_list_fixture(
        worker,
        "Retained",
        r#"routes nav:
  home "/" split width=280 minWidth=800:
    detail "/detail"
    preview "/preview" fullscreen
component App:
  state loaded = false
  state query = ""
  state title = ""
  state filter = ""
  state draft = ""
  state locked = false
  state visits = 0
  state sidebar = true
  action toggle:
    sidebar = !sidebar
  action entered:
    visits = visits + 1
  action save(value: string):
    draft = value
  action open:
    nav = push(nav, "/detail")
    loaded = true
  action preview:
    nav = push(nav, "/preview")
  action closePage:
    nav = back(nav)
  action lock:
    locked = true
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0:
          if e.name == "home":
            column display=(sidebar ? "flex" : "none"):
              input bind=query aria-label="Filter" testId="filter"
              input bind=filter aria-label="Fixed Filter" testId="fixed" width=160 height=28 focus=entered disabled=locked
              input value=draft change=save aria-label="Draft" testId="draft" width=160 height=28
              row:
                button "Open" press=open testId="open"
                button "Preview" press=preview testId="preview"
                text `${visits}` testId="visits"
                text (splitCollapsed(nav, "home") ? "List" : "Shortcuts") testId="layout"
              if loaded:
                list testId="rows" listStyle="none" virtualized=true initial-item-count=4 estimated-item-height=90 width=240 height=360 flex-shrink=0 scrollTop=4500:
                  for i in range(100) key=i:
                    row height=90:
                      text `Row ${i}` testId=`row-${i}`
          if e.name == "detail":
            input bind=title aria-label="Title" testId="title"
            button "Sidebar" press=toggle testId="toggle"
            text (splitCollapsed(nav, "home") ? "One" : "Two") testId="columns"
            button "Back" press=closePage testId="back"
          if e.name == "preview":
            button "Close" press=closePage testId="close"
            button "Lock filter" press=lock testId="lock"
"#,
        include_str!("RetainedWindow.swift"),
    );
}
