//! Exercise the same routes through both desktop input paths.
use super::*;

const ORDINARY: &str = r#"routes nav:
  home "/" Start:
    more "/more" Detail
component App:
  view:
    main width="100%" height="100%":
      outlet
component Start:
  action go:
    nav = push(nav, "/more")
  view:
    button "Open" press=go testId="go" width=100 height=44
component Detail:
  view:
    text "Detail"
"#;

#[test]
fn unsplit_back_restores_the_keyboard_target() {
    let mut d = Driver::launch(ORDINARY, "/", 667);
    let open = d.host.find("go").unwrap();
    for (key, url) in [
        ("Tab", "/"),
        ("Enter", "/more"),
        ("BrowserBack", "/"),
        ("Enter", "/more"),
    ] {
        d.key(key);
        assert_eq!(d.host.url(), url);
        assert_eq!(d.host.focus(), Some(open));
    }
}

#[test]
fn unsplit_navigation_skips_pane_queries() {
    let mut d = Driver::launch(ORDINARY, "/", 667);
    for key in ["Tab", "Enter", "BrowserBack", "Enter"] {
        d.key(key);
        assert!(!d.host.snapshot().queried_panes());
    }
    let mut split = Driver::launch(include_str!("../split.contract"), "/", 667);
    split.width(599);
    assert!(split.host.snapshot().queried_panes());
    assert!(!d.host.snapshot().queried_panes());
}

fn nested(source: &str) -> String {
    source
        .replace(
            "split Shortcuts width=320 empty=Inbox:",
            "split Inbox width=240:\n    mid \"/mid\" split Shortcuts width=300:",
        )
        .replace("    item \"/item\"", "      item \"/mid/item\"")
        .replace("push(nav, \"/item\")", "push(nav, \"/mid/item\")")
}

impl Driver {
    fn folded(source: &str) -> Self {
        Self::launch(&nested(source), "/mid/item", 1024)
    }

    fn tap(&mut self, id: &str) {
        let node = self.host.find(id).unwrap();
        let rect = self
            .host
            .presented()
            .unwrap()
            .controls
            .iter()
            .find(|c| c.node == node)
            .expect(id)
            .rect;
        assert!(rect.w > 0 && rect.h > 0);
        self.click(rect.x + rect.w / 2, rect.y + rect.h / 2);
    }

    fn fold(&mut self, folded: bool) {
        self.host.set_fold_geometry(folded, 480, 32).unwrap();
        self.show();
    }
}

#[test]
fn split_fold_hides_the_column_and_releases_focus() {
    let mut d = Driver::folded(include_str!("../split.contract"));
    d.tap("add");
    let add = d.host.find("add").unwrap();
    assert_eq!(d.host.focus(), Some(add));
    d.fold(true);
    assert_eq!(d.host.focus(), None);
    let frame = d.host.presented().unwrap();
    assert_eq!(frame.frame.pixel(500, 20), Some(0xffffffff));
    assert!(frame.controls.iter().all(|c| c.node != add));
    assert!(frame.scrollers.is_empty());
    assert!(!d.host.snapshot().reading_order().contains(&add));
    d.click(500, 20);
    d.wheel(500, 80);
    d.fold(false);
    assert_eq!(d.host.text("total").as_deref(), Some("Total 1"));
    assert_eq!(d.host.presented().unwrap().scrollers[0].offset, 0.);
    assert!(d.host.snapshot().reading_order().contains(&add));
}

fn check_layer(menu: bool, fold: bool) {
    let (opener, layer) = if menu {
        (
            r#"popovertarget="menu" width"#,
            r#"      column id="menu" popover="auto" role="menu" position="absolute" width=140:
        button "Confirm" role="menuitem" press=add testId="confirm" width="100%" height=44
component Message:"#,
        )
    } else {
        (
            r#"command="show-modal" commandfor="ask" width"#,
            r#"      dialog id="ask" width=160 padding=8:
        button "Confirm" press=add testId="confirm" width="100%" height=44
component Message:"#,
        )
    };
    let source = include_str!("../split.contract")
        .replace("press=add width", opener)
        .replace("component Message:", layer);
    let mut d = if fold {
        Driver::folded(&source)
    } else {
        Driver::launch(&source, "/", 667)
    };
    d.tap("add");
    let confirm = d.host.find("confirm").unwrap();
    let shown = |d: &Driver| {
        d.host
            .presented()
            .unwrap()
            .controls
            .iter()
            .any(|c| c.node == confirm)
    };
    assert!(shown(&d));
    if fold {
        d.fold(true);
    } else {
        d.width(599);
        if menu {
            // The placeholder visit retired.
            assert!(!shown(&d));
            return;
        }
    }
    assert!(shown(&d));
    if !menu {
        assert_eq!(d.host.companion().open_modals, ["ask"]);
        assert_eq!(d.host.presented().unwrap().controls.len(), 1);
    }
    let scene = d.host.snapshot();
    assert!(!scene.inert(confirm));
    assert_eq!(
        scene
            .reading_order()
            .iter()
            .filter(|&&id| id == confirm)
            .count(),
        1
    );
    for _ in 0..4 {
        d.key("Tab");
        if d.host.focus() == Some(confirm) {
            break;
        }
    }
    assert_eq!(d.host.focus(), Some(confirm));
    d.key("Enter");
    d.tap("confirm");
    assert_eq!(d.host.text("total").as_deref(), Some("Total 2"));
    d.key("Escape");
    assert!(!shown(&d));
    assert!(d.host.companion().open_modals.is_empty());
    assert!(!d.host.snapshot().reading_order().contains(&confirm));

    if fold {
        d.fold(false);
    } else {
        d.width(667);
    }
    assert_eq!(d.host.text("total").as_deref(), Some("Total 2"));
}

#[test]
fn split_dialog_stays_interactive_when_its_placeholder_collapses() {
    check_layer(false, false);
}

#[test]
fn split_dialog_stays_interactive_when_its_column_folds() {
    check_layer(false, true);
}

#[test]
fn split_menu_survives_a_fold_but_dismisses_with_its_visit() {
    check_layer(true, true);
    check_layer(true, false);
}

#[test]
fn the_second_tabs_empty_pane_takes_its_shown_press() {
    let source = include_str!("../split.contract")
        .replace(
            "  home \"/\"",
            "  tab start \"/\" Missing\n  tab home \"/library\"",
        )
        .replace("\"/item\"", "\"/library/item\"");
    let mut d = Driver::launch(&source, "/library", 720);
    assert_eq!(
        d.host.presented().unwrap().frame.pixel(520, 180),
        Some(0xff003399)
    );
    d.click(520, 22);
    assert_eq!(d.host.text("total").as_deref(), Some("Total 1"));
    d.tap("list");
    assert_eq!(d.host.url(), "/library/item");
}

const TABS: &str = r##"routes nav:
  tab home "/"
  tab saved "/saved"
component App:
  state total = 0
  action pick(name: string):
    nav = select(nav, name)
  action add:
    total = total + 1
  view:
    main width="100%" height="100%" display="flex" flex-direction="column":
      column flex=1 min-height=0 position="relative":
        for t in nav.tabs key=t.name:
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0 z-index=(t.name == "home" ? 2 : 1) background-color="#003399":
            for e in t.stack key=e.id:
              column navigationKey=`${e.id}` position="absolute" inset=0:
                row role="heading" aria-level=1 height=40:
                  text "Title"
                button `Total ${total}` press=add testId=`add-${t.name}` width="100%" height=44
      row role="tablist" height=56:
        for t in nav.tabs key=t.name:
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name) testId=`tab-${t.name}` flex=1 display="flex" flex-direction="column":
            text t.name
"##;

#[test]
fn a_hidden_tab_panel_leaves_the_shown_one_in_reach() {
    let mut d = Driver::launch(TABS, "/saved", 320);
    for (tab, other) in [("saved", "home"), ("home", "saved"), ("saved", "home")] {
        let shown = d.host.find(&format!("add-{tab}")).unwrap();
        assert!(!d.host.snapshot().navigation_covered(shown), "{tab}");
        d.tap(&format!("add-{tab}"));
        assert_eq!(d.host.focus(), Some(shown));
        d.tap(&format!("tab-{other}"));
    }
}

#[test]
fn split_read_follows_painted_clickable_and_accessible_columns() {
    let mut d = Driver::launch(include_str!("../split.contract"), "/", 667);
    let check = |d: &Driver, layout: &str, width: i32, detail: Option<(i32, i32)>| {
        assert_eq!(d.host.text("layout").as_deref(), Some(layout));
        let scene = d.host.snapshot();
        let frame = d.host.presented().unwrap();
        assert_eq!(frame.frame.pixel(width - 1, 150), Some(0xffaa2200));
        if let Some((x, _)) = detail {
            assert_eq!(frame.frame.pixel(x, 150), Some(0xff003399));
        }
        for (id, expected) in [("list", Some((0, width))), ("add", detail)] {
            let node = d.host.find(id).unwrap();
            let control = frame.controls.iter().find(|c| c.node == node);
            assert_eq!(control.map(|c| (c.rect.x, c.rect.w)), expected);
            assert_eq!(scene.reading_order().contains(&node), expected.is_some());
            if let Some((x, w)) = expected {
                assert_eq!(
                    scene.window_frame(node),
                    Some((x as f32, 0., w as f32, 44.))
                );
            }
        }
    };
    check(&d, "Two", 320, Some((320, 347)));
    d.click(600, 20);
    assert_eq!(d.host.text("total").as_deref(), Some("Total 1"));
    d.width(599);
    check(&d, "One", 599, None);
    d.fold(true);
    check(&d, "Two", 480, Some((512, 87)));
    d.click(550, 20);
    assert_eq!(d.host.text("total").as_deref(), Some("Total 2"));
    d.fold(false);
    check(&d, "One", 599, None);
    d.click(550, 20);
    assert_eq!(d.host.url(), "/item");
}

pub(super) fn break_split_index(plan: &mut exact_plan::Plan) {
    let record = plan.type_(plan.resources[0].ty);
    let id = record.fields.iter().next().unwrap();
    plan.fields[id.0 as usize].name = plan.routes[0].name;
}
