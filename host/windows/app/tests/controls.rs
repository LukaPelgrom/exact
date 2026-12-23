//! Checkboxes, switches and sliders (LLP 1271.002 D5).
#![cfg(feature = "standard")]
mod support;
use exact_windows::{
    tree::{Action, Kind, Watch},
    Display, Held, Input,
};
use exact_windows_app::Standard;
use support::*;

const PAGE: &str = r##"component App:
  state done = false
  state loud = true
  state level = 25
  state size = "m"
  action check(v: bool):
    done = v
  action turn(v: bool):
    loud = v
  action slide(v: number):
    level = v
  action pick(v: string):
    size = v
  view:
    column gap=8 align-items="start" padding=10:
      input type="checkbox" checked=done change=check aria-label="Done" testId="done"
      input type="checkbox" role="switch" checked=loud change=turn aria-label="Loud" testId="loud"
      input type="range" min=0 max=100 step=5 value=level input=slide aria-label="Level" testId="level"
      input type="checkbox" checked=true disabled=true change=check aria-label="Fixed" testId="fixed"
      select value=size change=pick aria-label="Size" testId="size":
        option "Small" value="s"
        option "Medium" value="m"
        option "Large" value="l" disabled=true
        option "Huge" value="x"
      text size testId="picked"
      progress value=0.25 max=1 aria-label="Quarter" width=200 height=20 testId="quarter"
      progress aria-label="Waiting" width=32 height=32 testId="waiting"
      text `${done} ${loud} ${level}`
"##;
const ACCENT: u32 = 0x0067c0;

fn read(display: &mut Display<Standard>) -> Watch {
    let watch = display.targets().watch();
    send(display, Input::Expose);
    watch
}

fn said(watch: &Watch) -> String {
    let tree = watch.tree();
    let mut all = tree.items.iter().filter(|e| e.kind == Kind::Text);
    all.next_back().unwrap().name.clone()
}

fn key(display: &mut Display<Standard>, name: &'static str) {
    send(display, Input::Stroke(name, Held::default(), false));
    show(display);
}

#[test]
fn seeded_a_painted_control_shows_and_changes_its_state() {
    let mut display = open(PAGE);
    let watch = read(&mut display);
    assert_eq!(count(&display, "done", ACCENT), 0);
    let on = count(&display, "loud", ACCENT);
    assert!(on > 200, "a switch that is on is filled: {on}");

    click(&mut display, "done");
    click(&mut display, "loud");
    assert_eq!(said(&watch), "true false 25");
    let ticked = count(&display, "done", ACCENT);
    assert!((60..150).contains(&ticked), "a tick covers part: {ticked}");
    assert!(count(&display, "done", 0xffffff) > 5);
    assert_eq!(count(&display, "loud", ACCENT), 0);

    // A quarter of a bar 4 pixels high, and most of a ring.
    let part = count(&display, "quarter", ACCENT);
    assert!((170..=200).contains(&part), "{part} of 200");
    let ring = count(&display, "waiting", ACCENT);
    assert!((60..250).contains(&ring), "{ring} on the ring");

    // A disabled control keeps its state and loses the accent.
    assert_eq!(count(&display, "fixed", ACCENT), 0);
    let [x, y, w, h] = bounds(&display, "fixed");
    press(&mut display, x + w / 2, y + h / 2);
    assert_eq!(said(&watch), "true false 25");
}

#[test]
fn seeded_a_painted_control_follows_the_keyboard() {
    let mut display = open(PAGE);
    let watch = read(&mut display);
    key(&mut display, "Tab");
    key(&mut display, " ");
    assert_eq!(said(&watch), "true true 25");
    key(&mut display, "Tab");
    key(&mut display, "Tab");
    key(&mut display, "ArrowRight");
    assert_eq!(said(&watch), "true true 30");
    key(&mut display, "End");
    assert_eq!(said(&watch), "true true 100");
}

#[test]
fn seeded_a_reader_moves_a_slider() {
    let mut display = open(PAGE);
    let watch = read(&mut display);
    let slider = |watch: &Watch| {
        let tree = watch.tree();
        let found = tree.items.iter().find(|e| e.kind == Kind::Slider);
        found.expect("a slider").clone()
    };
    let level = slider(&watch);
    assert_eq!(level.name, "Level");
    assert_eq!(level.range, Some([25., 0., 100., 5., 10.]));
    let request = display.targets().act(level.id, Action::Slide(60.));
    assert!(display.deliver(request, |frame, _| Ok(frame)).unwrap());
    show(&mut display);
    assert_eq!(slider(&watch).range.unwrap()[0], 60.);
    assert_eq!(said(&watch), "false true 60");
}

#[test]
fn seeded_a_select_opens_and_takes_an_option() {
    let mut display = open(PAGE);
    let watch = read(&mut display);
    let select = |watch: &Watch| {
        let tree = watch.tree();
        let found = tree.items.iter().find(|e| e.kind == Kind::Choice);
        let e = found.unwrap();
        (e.id, e.name.clone(), e.value.clone().unwrap())
    };
    let (id, name, value) = select(&watch);
    assert_eq!((name.as_str(), value.as_str()), ("Size", "Medium"));
    // The options are in the list, not on the page.
    assert!(!watch.tree().items.iter().any(|e| e.name == "Huge"));

    click(&mut display, "size");
    assert_eq!(display.host.take_opened(), Some(id.node));
    assert_eq!(display.host.take_opened(), None);
    let all = display.host.choices(id.node).unwrap();
    assert_eq!((all.options.len(), all.selected), (4, Some(1)));

    // The keys skip a disabled option and stop at the last.
    for _ in 0..2 {
        key(&mut display, "ArrowDown");
        assert_eq!(select(&watch).2, "Huge");
    }
    key(&mut display, " ");
    assert_eq!(display.host.take_opened(), Some(id.node));

    let act = |display: &mut Display<Standard>, action| {
        let message = display.targets().act(id, action);
        display.deliver(message, |frame, _| Ok(frame)).unwrap();
        show(display);
        select(&watch).2
    };
    let choose = |at: usize| Action::Choose(all.options[at].clone());
    assert_eq!(act(&mut display, choose(0)), "Small");
    assert_eq!(act(&mut display, choose(2)), "Small", "disabled");
    let title = |title: &str| Action::Write(title.into());
    assert_eq!(act(&mut display, title("Medium")), "Medium");
    assert_eq!(act(&mut display, title("None")), "Medium");
}
