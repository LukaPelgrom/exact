#![cfg(debug_assertions)]
use exact_linux::Host;

#[path = "support/panes.rs"]
mod panes;

struct Driver {
    host: Host,
}

impl Driver {
    fn launch(source: &str, url: &str, width: u32) -> Self {
        let plan = contract::compile(source).unwrap();
        let mut d = Self {
            host: Host::boot(plan, url, (), (), (width, 200)).unwrap(),
        };
        d.show();
        d
    }

    fn show(&mut self) {
        self.host.frame().unwrap();
    }

    fn key(&mut self, key: &'static str) {
        self.host.stroke(key, Default::default(), false).unwrap();
        self.show();
    }

    fn click(&mut self, x: i32, y: i32) {
        self.host.pointer_down(x as f32, y as f32).unwrap();
        self.host.pointer_up(x as f32, y as f32).unwrap();
        self.show();
    }

    fn width(&mut self, width: u32) {
        self.host.resize((width, 200)).unwrap();
        self.show();
    }

    fn wheel(&mut self, x: i32, y: i32) {
        self.host.wheel(x as f32, y as f32, 30.).unwrap();
        self.show();
    }
}

#[test]
#[cfg(all(
    target_os = "macos",
    target_arch = "aarch64",
    not(any(
        feature = "desktop-audio",
        feature = "loopback",
        feature = "commands",
        feature = "copy-output",
        feature = "text-export",
        feature = "shortcut-menu",
        feature = "follow-end",
        feature = "range-text",
        feature = "pointing"
    ))
))]
fn unsplit_hello_keeps_its_storage() {
    let d = Driver::launch(include_str!("../../../apps/hello/app.contract"), "/", 667);
    assert!(std::mem::size_of_val(d.host.companion()) <= 104);
    assert!(std::mem::size_of_val(&d.host) <= 7064);
}

#[test]
fn installed_split_checks_the_same_reader_as_source() {
    let mut plan = contract::compile(include_str!("split.contract")).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = exact_linux_api::describe(root, &plan, true).unwrap();
    let load = |p: &exact_plan::Plan| {
        let bytes = exact_linux_api::encode(&app, p).unwrap();
        exact_linux_api::decode_desktop::<false, false>(&bytes)
    };
    load(&plan).unwrap();
    panes::break_split_index(&mut plan);
    assert!(load(&plan).unwrap_err().contains("viewport-fields"));
}

#[test]
fn split_accepts_only_the_literal_placeholder() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for value in [
        r#""none""#,
        "320",
        r#"(splitCollapsed(nav, "home") ? "none" : "placeholder")"#,
    ] {
        let source = include_str!("split.contract")
            .replace("main width", &format!("main navigationSplit={value} width"));
        let plan = contract::compile(&source).unwrap();
        let result = exact_linux_api::describe(root, &plan, true);
        assert!(result.is_err(), "{value}");
    }
}

/// Hosts with native bars cover this header and tablist. Linux draws both.
#[test]
fn the_drawn_header_and_tabs_stay_in_reach() {
    let source = r#"routes nav:
  tab chats "/"
  tab settings "/settings"
component App:
  action pick(name: string):
    nav = select(nav, name)
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%" display="flex" flex-direction="column":
      column flex=1 navigationKey=`${top(nav).id}` navigationBar="auto":
        header testId="header":
          text "Chats" role="heading" aria-level=1
        text "body"
      row role="tablist" height=56:
        button role="tab" aria-selected=(nav.tab == "chats") press=pick("chats") testId="chats" flex=1:
          image "symbol:home" width=22 height=22
          text "Chats"
        button role="tab" aria-selected=(nav.tab == "settings") press=pick("settings") testId="settings" flex=1:
          image "symbol:gear" width=22 height=22
          text "Settings"
"#;
    let mut d = Driver::launch(source, "/", 320);
    let header = d.host.find("header").unwrap();
    assert!(!d.host.snapshot().navigation_covered(header));
    for (tab, url) in [("settings", "/settings"), ("chats", "/")] {
        let node = d.host.find(tab).unwrap();
        let controls = &d.host.presented().unwrap().controls;
        let at = controls.iter().find(|c| c.node == node).expect(tab).rect;
        d.click(at.x + at.w / 2, at.y + at.h / 2);
        assert_eq!(d.host.url(), url);
    }
}
