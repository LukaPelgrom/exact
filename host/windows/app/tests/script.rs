//! Functions from app.ts (LLP 1271.004 D5).
#![cfg(feature = "script")]
mod support;
use exact_windows::{tree::Watch, Display, Input};
use exact_windows_api::{admit, describe, encode, App, Art, Runner};
use exact_windows_app::{check, Standard};
use std::{path::Path, sync::mpsc, time::Duration};
use support::*;

const PAGE: &str = r#"component App:
  state n = 2
  resource total = price(n) as shape number else empty()
  action more:
    n = n + 1
  view:
    column align-items="start":
      button "More" press=more testId="more"
      if failed(total):
        text "Failed"
      else:
        if pending(total):
          text "Waiting"
        else:
          text `Total ${total}`
"#;

fn module(source: &str) -> Vec<u8> {
    let compiled = exact_js_ibex_compile::compile_module("app.ts", source);
    compiled.unwrap().bytes
}

fn app(module: Vec<u8>) -> App {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/apple-images");
    App {
        script: true,
        module,
        ..describe(&root, false).unwrap()
    }
}

struct Page {
    display: Display<Standard>,
    watch: Watch,
    woken: mpsc::Receiver<()>,
}

impl Page {
    fn open(source: &str) -> Self {
        let (send, woken) = mpsc::channel();
        let plan = contract::compile(PAGE).unwrap();
        let root = Path::new(".");
        let mut display = launch(root, app(module(source)), plan, None, move || {
            let _ = send.send(());
        });
        let watch = display.targets().watch();
        show(&mut display);
        Self {
            display,
            watch,
            woken,
        }
    }

    /// Wait for the function's answer to reach the page.
    fn says(&mut self, text: &str) {
        loop {
            send(&mut self.display, Input::Tick);
            show(&mut self.display);
            let tree = self.watch.tree();
            if tree.items.iter().any(|e| e.name.contains(text)) {
                return;
            }
            let answer = self.woken.recv_timeout(Duration::from_secs(20));
            answer.unwrap_or_else(|_| panic!("no {text:?} in {:?}", tree.items));
        }
    }
}

#[test]
fn seeded_a_page_shows_what_its_function_returns() {
    let mut page = Page::open("export function price(n) { return n * 10 }");
    page.says("Total 20");
    click(&mut page.display, "more");
    page.says("Total 30");
}

#[test]
fn seeded_a_failing_function_is_a_failure_the_page_can_show() {
    let source = "export function price(n) { if (n < 3) throw new Error('too few'); return n }";
    let mut page = Page::open(source);
    page.says("Failed");
    click(&mut page.display, "more");
    page.says("Total 3");
}

#[test]
fn seeded_a_function_that_never_returns_is_stopped() {
    let source = "export function price(n) { while (n < 3) {} return n }";
    let mut page = Page::open(source);
    page.says("Failed");
    click(&mut page.display, "more");
    page.says("Total 3");
}

#[test]
fn seeded_only_the_script_program_takes_functions_and_they_must_exist() {
    let plan = contract::compile(PAGE).unwrap();
    let good = app(module("export function price(n) { return n }"));
    assert_eq!(admit(&plan, &good).unwrap(), Runner::Script);
    let bare = App {
        script: false,
        ..good.clone()
    };
    let refusals = admit(&plan, &bare).unwrap_err();
    assert!(refusals[0].message.contains("Export `price` from app.ts"));

    let pack = |app: &App| encode(app, &plan, &Art::default()).unwrap();
    let load = |bytes: &[u8], runner| check(bytes, runner).err();
    assert_eq!(load(&pack(&good), Runner::Script), None);
    let error = load(&pack(&good), Runner::Standard).unwrap();
    assert!(error.contains("another version"), "{error}");
    let other = app(module("export function cost(n) { return n }"));
    assert!(load(&pack(&other), Runner::Script)
        .unwrap()
        .contains("price"));
}
