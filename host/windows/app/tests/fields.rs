//! Fields and the one editor that serves them, without a window (LLP 1271.002).
#![cfg(feature = "standard")]
use exact_plan::Value;
use exact_windows::forms::{Active, Shown};
use exact_windows::{Answer, Calls, Display, Held, Input, Sources};
use exact_windows_editor::draft::{Draft, Sent};

struct Page;

impl Calls for Page {
    fn call(&mut self, source: &str, args: &[Value], answer: Answer) {
        ().call(source, args, answer);
    }
}

impl Sources for Page {
    const NAMES: &'static [&'static str] = &[];
    const FORMS: bool = true;
    const OUTSIDE: bool = true;
}

/// The window's side: a draft for each field it has edited.
struct Window {
    display: Display<Page>,
    drafts: Vec<Draft>,
}

impl Window {
    fn open(source: &str) -> Self {
        let plan = contract::compile(source).unwrap();
        let display = Display::with_calls(plan, Page, (300, 200), 96, || {}).unwrap();
        let mut window = Self {
            display,
            drafts: Vec::new(),
        };
        window.send(Input::Expose);
        window
    }

    fn send(&mut self, input: Input) {
        let message = self.display.targets().capture(input);
        self.deliver(message);
    }

    fn deliver(&mut self, message: exact_windows::Message) {
        assert!(self.display.deliver(message, |f, _| Ok(f)).unwrap());
    }

    fn key(&mut self, name: &'static str) {
        self.send(Input::Stroke(name, Held::default(), false));
    }

    fn shown(&self) -> Shown {
        self.display.forms()
    }

    fn active(&self) -> Active {
        self.shown().active.expect("a focused field")
    }

    /// The editor of the focused field, up to date with the page.
    fn draft(&mut self) -> &mut Draft {
        let active = self.active();
        let field = active.face.field;
        if !self.drafts.iter().any(|d| d.field() == field) {
            self.drafts.push(Draft::new(field, &active.published));
        }
        self.drafts.iter_mut().find(|d| d.field() == field).unwrap()
    }

    /// Change the text at its end. The message is sent when the test says so.
    fn append(&mut self, text: &str) -> Sent {
        let draft = self.draft();
        let end = draft.text().encode_utf16().count();
        draft.edit(end..end, text)
    }

    fn give(&mut self, sent: Sent) {
        let message = self.display.targets().draft(sent);
        self.deliver(message);
    }

    fn submit(&mut self, sent: &Sent) {
        let message = self.display.targets().submit(sent.field, 1, sent.revision);
        self.deliver(message);
    }

    /// Take the page's answer, and send what the draft repeats on top of it.
    fn answer(&mut self) {
        let published = self.active().published;
        if let Some(written) = self.draft().receive(&published, 1000) {
            let sent = written.sent;
            if let Some(sent) = sent.clone() {
                self.give(sent);
            }
            if let Some(sent) = sent.filter(|_| written.submit) {
                self.submit(&sent);
            }
        }
    }

    fn node(&self, name: &str) -> u32 {
        self.display.host.find(name).unwrap()
    }

    fn text(&self, name: &str) -> String {
        self.display.host.field_text(self.node(name)).to_owned()
    }

    fn click(&mut self, name: &str) {
        let node = self.node(name);
        let shown = self.display.host.presented().unwrap();
        let r = shown.controls.iter().find(|c| c.node == node).unwrap().rect;
        self.send(Input::Down(r.x + 4, r.y + 4));
        self.send(Input::Up(r.x + 4, r.y + 4));
    }
}

const THREE: &str = r##"component App:
  state first = "one"
  state sent = ""
  state left = 0
  action type(value: string):
    first = value
  action send:
    sent = first
    first = ""
  action load:
    first = "loaded"
  action leave:
    left = left + 1
  view:
    column width=300:
      input value=first input=type submit=send blur=leave testId="a" aria-label="A" width=200 height=32
      input value="literal" testId="b" aria-label="B" width=200 height=32
      input testId="c" aria-label="C" placeholder="Hint" width=200 height=32
      text sent testId="sent"
      text `${left}` testId="left"
      button press=load testId="load":
        text "Load"
"##;

#[test]
fn seeded_each_field_keeps_its_own_text_while_the_focus_moves() {
    let mut window = Window::open(THREE);
    assert_eq!(window.shown().mounted.len(), 3);
    assert!(window.shown().active.is_none());
    for (name, text) in [("a", "!"), ("b", "?"), ("c", "狐")] {
        window.key("Tab");
        assert_eq!(window.active().face.field.node, window.node(name));
        let sent = window.append(text);
        window.give(sent);
        window.answer();
    }
    // An unrelated change publishes the page again, and the literal with it.
    window.click("load");
    assert_eq!(window.text("a"), "loaded");
    assert_eq!(window.text("b"), "literal?");
    assert_eq!(window.text("c"), "狐");
    assert_eq!(window.display.host.text("left").unwrap(), "1");
}

#[test]
fn seeded_late_answers_leave_the_newest_text() {
    let mut window = Window::open(THREE);
    window.click("a");
    let sent = ["a", "b", "c"].map(|ch| window.append(ch));
    for edit in sent {
        window.give(edit);
    }
    window.answer();
    assert_eq!(window.draft().text(), "oneabc");
    assert_eq!(window.text("a"), "oneabc");
}

#[test]
fn seeded_text_typed_after_a_submit_starts_the_next_message() {
    let mut window = Window::open(THREE);
    window.click("a");
    let hello = window.append(" hello");
    let next = window.append("w");
    window.give(hello.clone());
    window.submit(&hello);
    window.give(next);
    assert_eq!(window.text("a"), "");
    window.answer();
    assert_eq!(window.draft().text(), "w");
    assert_eq!(window.text("a"), "w");
    assert_eq!(window.display.host.text("sent").unwrap(), "one hello");
}

#[test]
fn seeded_a_loaded_value_and_an_unseen_edit_both_stay() {
    let mut window = Window::open(THREE);
    window.click("a");
    let sent = window.append("!");
    let load = window.node("load");
    window.display.host.press(load).unwrap();
    window.give(sent);
    window.answer();
    assert_eq!(window.text("a"), "loaded!");
}

const PLACES: &str = r##"component App:
  state locked = true
  action unlock:
    locked = false
  view:
    column width=300:
      scroll width=300 height=100 testId="port":
        column width=300:
          box width=300 height=80
          input testId="edge" aria-label="Edge" width=200 height=60 padding=10 appearance="none" color="#ff0000" background-color="#00ff00" font-size=20
          box width=300 height=400
          input testId="far" aria-label="Far" width=200 height=32
      input value="secret" type="password" testId="code" aria-label="Code" width=200 height=32
      input value="fixed" readonly=locked testId="fixed" aria-label="Fixed" width=200 height=32
      input value="off" disabled=locked testId="off" aria-label="Off" width=200 height=32
"##;

#[test]
fn seeded_the_editor_covers_the_text_and_nothing_else() {
    let mut window = Window::open(PLACES);
    window.click("edge");
    let active = window.active();
    let (area, clip) = (active.face.area, active.clip);
    assert_eq!((area.x, area.y, area.w, area.h), (10, 90, 200, 60));
    // The scroll view ends at 100, in the middle of the field.
    assert_eq!((clip.y, clip.h), (90, 10));
    assert_eq!(active.face.colors, Some((0x00ff00ff, 0xff0000ff)));
    assert_eq!(active.style.size, 20.);
    // Scrolled past the top, the field keeps the focus with nothing to show.
    window.send(Input::Wheel(20, 20, 300.));
    assert_eq!(window.active().clip.h, 0);
    // The keyboard moves to a field outside the port, and the port follows.
    window.key("Tab");
    let far = window.active();
    assert_eq!(far.face.field.node, window.node("far"));
    // All of the text shows, inside the focus mark.
    assert_eq!((far.clip.x, far.clip.w), (far.face.area.x, 184));
    assert_eq!(far.clip.h, 26);
}

#[test]
fn seeded_locked_fields_refuse_what_their_state_refuses() {
    let mut window = Window::open(PLACES);
    window.click("code");
    assert!(window.active().face.secure);
    window.click("fixed");
    assert!(window.active().face.read_only);
    let sent = window.append("!");
    window.give(sent);
    assert_eq!(window.text("fixed"), "fixed");
    window.click("off");
    assert_eq!(
        window.active().face.field.node,
        window.node("fixed"),
        "a disabled field leaves the focus where it is"
    );
}

const COVERED: &str = r##"component App:
  state banner = false
  action cover(value: string):
    banner = true
  view:
    box width=300 height=200 position="relative":
      input testId="under" input=cover aria-label="Under" width=200 height=32
      if banner:
        box position="absolute" top=0 left=20 width=30 height=200 background-color="#0000ff"
      for name in ["x", "y"] key=name:
        input autofocus=(name == "y") testId=name aria-label=name width=200 height=32
"##;

#[test]
fn seeded_a_later_box_covers_the_editor() {
    let mut window = Window::open(COVERED);
    assert_eq!(window.active().face.field.node, window.node("y"));
    window.click("under");
    assert!(window.active().covers.is_empty());
    let sent = window.append("z");
    window.give(sent);
    let covers = window.active().covers;
    let active = window.active().face.area;
    assert_eq!(covers.len(), 1);
    assert_eq!((covers[0].x, covers[0].w), (20, 30));
    assert!(covers[0].h >= active.h);
}

#[test]
fn seeded_an_action_can_leave_the_field() {
    let source = r##"component App:
  state code = ""
  action type(value: string):
    code = value
    if value == "12":
      blur()
  view:
    column width=300:
      input value=code input=type testId="code" aria-label="Code" width=200 height=32
"##;
    let mut window = Window::open(source);
    window.click("code");
    let sent = window.append("1");
    window.give(sent);
    assert_eq!(window.display.host.focus(), Some(window.node("code")));
    let sent = window.append("2");
    window.give(sent);
    assert_eq!(window.display.host.focus(), None);
    assert_eq!(window.text("code"), "12");
}

#[test]
fn seeded_enter_survives_an_app_that_rewrites_the_text() {
    let mut window = Window::open(
        r##"component App:
  state code = ""
  state sent = ""
  action type(value: string):
    code = value.toUpperCase()
  action send:
    sent = code
  view:
    column width=300:
      input value=code input=type submit=send testId="a" aria-label="A" width=200 height=32
      text sent testId="sent"
"##,
    );
    window.click("a");
    let (a, b) = (window.append("a"), window.append("b"));
    // Enter comes before the app's first answer, and nothing waits for it.
    let at = window.draft().submit();
    let early = window.display.targets().submit(b.field, 1, at);
    window.give(a);
    window.give(b);
    window.deliver(early);
    window.answer();
    assert_eq!(window.display.host.text("sent").as_deref(), Some("AB"));
    window.answer();
    assert_eq!(window.text("a"), "AB");
}

#[test]
fn seeded_an_input_drops_the_line_breaks_it_is_given() {
    let source = THREE.replace("\"loaded\"", "\"two\\u000d\\nlines\"");
    let mut window = Window::open(&source);
    window.click("load");
    window.click("a");
    assert_eq!(window.active().published.text, "twolines");
    let sent = window.append("!");
    window.give(sent);
    assert_eq!(window.text("a"), "twolines!");
}

#[test]
fn seeded_a_change_beside_a_press_does_not_cancel_it() {
    let source = THREE
        .replace("input=type submit=send", "input=type change=note")
        .replace(
            "  action leave:",
            "  action note(value: string):\n    left = 5\n  action leave:",
        )
        .replace(" blur=leave", "");
    let mut window = Window::open(&source);
    window.click("a");
    let sent = window.append("!");
    window.give(sent);
    let load = window.node("load");
    let shown = window.display.host.presented().unwrap();
    let r = shown.controls.iter().find(|c| c.node == load).unwrap().rect;
    // Both halves of the click are queued before the field reports its change.
    let targets = window.display.targets();
    let (down, up) = (
        targets.capture(Input::Down(r.x + 4, r.y + 4)),
        targets.capture(Input::Up(r.x + 4, r.y + 4)),
    );
    window.deliver(down);
    assert_eq!(window.display.host.text("left").as_deref(), Some("5"));
    window.deliver(up);
    assert_eq!(window.text("a"), "loaded");
}

#[test]
fn seeded_a_press_on_a_control_that_moved_is_canceled() {
    let mut window = Window::open(
        r##"component App:
  state open = false
  state hits = 0
  action grow:
    open = true
  action hit:
    hits = hits + 1
  view:
    column width=300:
      if open:
        box height=40
      button press=hit testId="hit" width=100 height=40:
        text "Hit"
      button press=grow testId="grow" width=100 height=40:
        text "Grow"
      text `${hits}` testId="hits"
"##,
    );
    // The press is aimed at one button, whose place the other takes.
    let node = window.node("grow");
    let shown = window.display.host.presented().unwrap();
    let r = shown.controls.iter().find(|c| c.node == node).unwrap().rect;
    let (x, y) = (r.x + 4, r.y + 4);
    let late = window.display.targets().capture(Input::Down(x, y));
    window.click("grow");
    window.deliver(late);
    window.send(Input::Up(x, y));
    assert_eq!(window.display.host.text("hits").as_deref(), Some("0"));
}
