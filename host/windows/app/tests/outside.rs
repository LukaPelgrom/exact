//! What a page hands to the rest of the computer (LLP 1271.005 D3).
#![cfg(feature = "standard")]
mod support;
use exact_windows::{Display, Held, Input};
use exact_windows_api::{admit, App, Runner};
use exact_windows_app::Standard;
use std::{cell::RefCell, path::Path, rc::Rc};
use support::*;

const PAGE: &str = r##"component App:
  state n = 0
  action copy:
    copyText("copied")
  action help:
    n = n + 1
    openURL("https://help.example/a?b=1")
  action bad:
    n = n + 1
    openURL("file:///C:/Windows/notepad.exe")
  action dark:
    setScheme("dark")
  action system:
    setScheme("system")
  action go:
    openURL("https://enter.example/")
  action pick(value: string):
    openURL("https://choice.example/")
  action save:
    saveFile("save", text="hello", suggestedName="Notes.txt")
  view:
    column align-items="start" background-color="light-dark(#ffffff, #101010)" height="100%":
      button press=copy testId="copy":
        text "Copy"
      button press=help testId="help":
        text "Help"
      button press=bad testId="bad":
        text "Bad"
      button press=dark testId="dark":
        text "Dark"
      button press=system testId="system":
        text "System"
      button press=save testId="save":
        text "Save"
      a href="https://web.example/page" testId="web":
        text "Web"
      a href="javascript:alert(1)" testId="script":
        text "Script"
      text `${n}` testId="told"
      input submit=go testId="field" aria-label="Field"
      select value="a" change=pick testId="choice" aria-label="Choice":
        option "A" value="a"
        option "B" value="b"
"##;

fn app(grants: &[&str]) -> App {
    App {
        grants: grants.iter().map(|g| g.to_string()).collect(),
        ..App::default()
    }
}

fn start() -> (Display<Standard>, Rc<RefCell<Vec<String>>>) {
    let plan = contract::compile(PAGE).unwrap();
    let app = app(&["clipboard.write", "fs.write doc:/"]);
    let mut display = launch(Path::new("."), app, plan, None, || {});
    let said = Rc::new(RefCell::new(Vec::new()));
    let (copied, opened, saved) = (said.clone(), said.clone(), said.clone());
    let host = &mut display.host;
    host.on_copy(move |text| copied.borrow_mut().push(format!("copy {text}")));
    host.on_browse(move |url| opened.borrow_mut().push(format!("open {url}")));
    host.on_text_export(move |name, text| saved.borrow_mut().push(format!("save {name} {text}")));
    (display, said)
}

#[test]
fn seeded_a_press_reaches_the_clipboard_the_browser_and_the_save_dialog() {
    let (mut display, said) = start();
    for id in ["copy", "help", "web", "save"] {
        click(&mut display, id);
    }
    assert_eq!(
        said.take(),
        [
            "copy copied",
            "open https://help.example/a?b=1",
            "open https://web.example/page",
            "save Notes.txt hello",
        ]
    );
    // An address that could start a program goes nowhere. Its action still runs.
    click(&mut display, "bad");
    click(&mut display, "script");
    assert_eq!(said.take(), Vec::<String>::new());
    assert_eq!(display.host.text("told").as_deref(), Some("2"));
}

#[test]
fn seeded_enter_in_a_field_and_a_choice_count_as_a_press() {
    let (mut display, said) = start();
    click(&mut display, "field");
    let field = display.forms().active.unwrap().face.field;
    let message = display.targets().submit(field, 1, 0);
    display.deliver(message, |frame, _| Ok(frame)).unwrap();
    let choice = display.host.find("choice").unwrap();
    display.host.set_focus(Some(choice));
    send(
        &mut display,
        Input::Stroke("ArrowDown", Held::default(), false),
    );
    assert_eq!(
        said.take(),
        [
            "open https://enter.example/",
            "open https://choice.example/"
        ]
    );
}

#[test]
fn seeded_the_app_chooses_its_scheme_over_the_systems() {
    let (mut display, _) = start();
    let ground = |display: &Display<Standard>| pixel(display, 390, 390);
    let light = ground(&display);
    click(&mut display, "dark");
    let dark = ground(&display);
    assert_ne!(light, dark);
    // The window's title bar follows this.
    assert!(display.host.dark());
    display.host.set_dark(true);
    click(&mut display, "system");
    assert_eq!(ground(&display), dark);
    display.host.set_dark(false);
    show(&mut display);
    assert_eq!(ground(&display), light);
}

#[test]
fn seeded_the_clipboard_and_files_need_a_grant() {
    let plan = contract::compile(PAGE).unwrap();
    assert_eq!(
        admit(&plan, &app(&["clipboard.write", "fs.write doc:/"])).unwrap(),
        Runner::Standard
    );
    let refusals = admit(&plan, &app(&["clipboard.write"])).unwrap_err();
    assert_eq!(refusals.len(), 1);
    assert!(refusals[0].message.contains("`saveFile` needs"));
}
