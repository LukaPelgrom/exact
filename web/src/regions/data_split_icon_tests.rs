//! A press on an icon, held until the route activates.
use super::cold_home;

/// Only a changing icon can need its parent to find its replacement. A fixed drawing
/// stays in place and still needs an event when it takes a press.
#[test]
fn only_a_changing_icon_in_a_control_needs_its_parent_for_replay() {
    let app = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(app.path().join(name), text).unwrap();
    std::fs::create_dir_all(app.path().join("assets/icons")).unwrap();
    write(
        "app.json",
        r#"{"app":{"id":"test.split.icons","name":"Icons"}}"#,
    );
    write(
        "app.forma",
        "forma icons\n\nicons\n  icon.add = icon(sf \"plus\", svg \"icons/add.svg\")\n",
    );
    write(
        "assets/icons/add.svg",
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><path d="M0 0h9v9H0z"/></svg>"#,
    );
    let button = r#"button aria-label="Add" press=add"#;
    let icon = r#"image "symbol:close" alt="Close""#;
    let changing = r#"image source alt="""#;
    let native = r#"button appearance="auto" aria-label="Close" popovertarget="info""#;
    let path = r#"path d="M0 0h9v9H0z""#;
    let event = "n.dispatchEvent(new MouseEvent('click',e))";
    for (control, child, redrawn, click) in [
        (button, r#"text "Add""#, false, "n.click()"),
        (button, r#"image "/photo.png" alt="""#, false, "n.click()"),
        ("column", icon, false, "n.click?.()"),
        (r#"link href="/items/two""#, icon, false, "n.click?.()"),
        (button, icon, false, event),
        (native, r#"image "symbol:close""#, false, event),
        ("svg hover=over", path, false, "n.click?.()"),
        (button, changing, true, event),
        (
            r#"column role="button" aria-label="Add" press=add"#,
            changing,
            true,
            event,
        ),
        (
            r#"column role="checkbox" aria-checked=(count > 0) aria-label="Add" press=add"#,
            icon,
            false,
            event,
        ),
        (
            r#"svg role="button" aria-label="Add" press=add"#,
            path,
            false,
            event,
        ),
    ] {
        write(
            "app.contract",
            &format!(
                r#"routes nav:
  home "/" render=build
  item "/items/:id" render=build pages=["one", "two"]
component App:
  state count = 0
  state source = "symbol:icon.add"
  action over(inside: bool):
    count = inside ? 1 : 0
  action add:
    count = count + 1
    source = ""
  view:
    column:
      {control}:
        {child}
      button "Plain" press=add
      column id="info" popover="auto":
        text "Info"
      link "One" href="/items/one"
      text `${{count}}`
"#
            ),
        );
        let (cold, _) = cold_home(app.path().to_str().unwrap(), Default::default());
        assert_eq!(
            cold.contains("e,n.parentNode]"),
            redrawn,
            "{control}: {child}"
        );
        assert_eq!(
            cold.contains("h[3].children"),
            redrawn,
            "{control}: {child}"
        );
        assert!(cold.contains(&format!("{click};")), "{control}: {child}");
    }
}

#[test]
fn shared_artwork_needs_click_events_only_when_a_caller_is_a_control() {
    for child in [
        "Icon(size=24)",
        "Frame():\n          image \"symbol:close\" alt=\"\"",
    ] {
        for (parent, clickable) in [
            ("column", false),
            (r#"button appearance="none" aria-label="Add""#, true),
        ] {
            let source = format!(
                r#"component App:
  view:
    column:
      Icon(size=20)
      Frame():
        text "Caption"
      {parent}:
        {child}
component Icon(size: number):
  view:
    svg width=size height=size:
      path d="M0 0h9v9H0z"
component Frame:
  slot
  view:
    column:
      children
"#
            );
            let compiled = contract::compile(&source).unwrap();
            assert!(compiled.component_uses.len() >= 2, "{source}");
            let drawings = super::super::pressed(&crate::plan::Plan::new(&compiled));
            assert_eq!(drawings.in_control, clickable, "{source}");
            assert_eq!(drawings.fallback, clickable, "{source}");
        }
    }
}
