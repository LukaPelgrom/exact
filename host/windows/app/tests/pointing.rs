//! Scroll bars, sideways travel, snapping and hover in the display library (LLP 1271.005).
use exact_windows::{Display, Input, Input::*};

fn open(source: &str) -> Display<()> {
    let plan = contract::compile(source).unwrap();
    let mut display = Display::boot(plan, (200, 200), 96).unwrap();
    send(&mut display, Expose);
    display
}

fn send(display: &mut Display<()>, input: Input) {
    assert!(display.dispatch(input, |frame, _| Ok(frame)).unwrap());
}

fn press(display: &mut Display<()>, name: &str) {
    let node = display.host.find(name).unwrap();
    let shown = display.host.presented().unwrap();
    let at = shown.controls.iter().find(|c| c.node == node).unwrap().rect;
    send(display, Down(at.x + 4, at.y + 4));
    send(display, Up(at.x + 4, at.y + 4));
}

fn pixel(display: &Display<()>, x: i32, y: i32) -> u32 {
    let frame = &display.host.presented().unwrap().frame;
    frame.pixel(x, y).unwrap() & 0xffffff
}

fn offsets(display: &Display<()>) -> (f32, f32) {
    let port = display.host.presented().unwrap().scrollers[0];
    (port.across, port.offset)
}

const TALL: &str = r##"component App:
  view:
    scroll width=200 height=200:
      column width=200:
        box width=200 height=300 background-color="#ff0000"
        box width=200 height=500 background-color="#0000ff"
"##;

#[test]
fn seeded_a_scroll_bar_shows_drags_and_pages() {
    let mut display = open(TALL);
    // The thumb covers a quarter of the track. The page shows through below it.
    assert_ne!(pixel(&display, 194, 20), 0xff0000);
    assert_eq!(pixel(&display, 194, 120), 0xff0000);
    send(&mut display, Down(194, 20));
    send(&mut display, Move(194, 95));
    assert_eq!(offsets(&display).1, 300.);
    assert_eq!(pixel(&display, 20, 10), 0x0000ff);
    // The thumb keeps the pointer outside the window and stops at the end.
    send(&mut display, Move(500, 900));
    assert_eq!(offsets(&display).1, 600.);
    send(&mut display, Up(500, 900));
    send(&mut display, Move(194, 20));
    assert_eq!(offsets(&display).1, 600.);
    // A press beside the thumb pages toward the pointer.
    send(&mut display, Down(194, 20));
    send(&mut display, Up(194, 20));
    assert_eq!(offsets(&display).1, 420.);
}

const STRIP: &str = r##"component App:
  view:
    column:
      scroll width=200 height=100 overflow="scroll" scroll-snap-type="x mandatory":
        row:
          box width=150 height=80 background-color="#ff0000" flex-shrink=0 scroll-snap-align="start"
          box width=150 height=80 background-color="#00ff00" flex-shrink=0 scroll-snap-align="start"
          box width=150 height=80 background-color="#0000ff" flex-shrink=0 scroll-snap-align="start"
"##;

#[test]
fn seeded_sideways_travel_rests_on_snap_positions() {
    let mut display = open(STRIP);
    send(&mut display, Wheel(20, 20, 48.));
    assert_eq!(offsets(&display).0, 0., "the other axis does not move it");
    send(&mut display, Pan(20, 20, 48.));
    assert_eq!(offsets(&display).0, 150.);
    assert_eq!(pixel(&display, 5, 5), 0x00ff00);
    // A touchpad reaches a step with several small moves.
    send(&mut display, Pan(20, 20, 20.));
    assert_eq!(offsets(&display).0, 150.);
    send(&mut display, Pan(20, 20, 30.));
    assert_eq!(offsets(&display).0, 250.);
    send(&mut display, Pan(20, 20, -48.));
    assert_eq!(offsets(&display).0, 150.);
}

const HOVER: &str = r##"component App:
  state over = false
  action enter(now: bool):
    over = now
  view:
    column:
      scroll width=200 height=200:
        column width=200:
          box width=200 height=60 background-color=(over ? "#00ff00" : "#ff0000") hover=enter
          box width=200 height=500
"##;

#[test]
fn seeded_hover_follows_the_pointer_and_the_content() {
    let mut display = open(HOVER);
    send(&mut display, Move(20, 20));
    assert_eq!(pixel(&display, 100, 30), 0x00ff00);
    send(&mut display, Move(20, 100));
    assert_eq!(pixel(&display, 100, 30), 0xff0000);
    send(&mut display, Move(20, 20));
    send(&mut display, Leave);
    assert_eq!(pixel(&display, 100, 30), 0xff0000);
    // The box scrolls away from a pointer that stays still.
    send(&mut display, Move(20, 50));
    send(&mut display, Wheel(20, 50, 48.));
    assert_eq!(pixel(&display, 100, 5), 0xff0000);
}

const STICKY: &str = r##"component App:
  view:
    scroll width=200 height=200:
      column width=200:
        column width=200 height=300:
          box position="sticky" top=0 width=150 height=40 background-color="#ff0000"
          box width=150 height=260 background-color="#ffffff"
        column width=200 height=300:
          box position="sticky" top=0 width=100 height=40 background-color="#0000ff"
          box width=150 height=260 background-color="#ffffff"
"##;

#[test]
fn seeded_a_sticky_header_stays_until_its_section_ends() {
    let mut display = open(STICKY);
    send(&mut display, Wheel(20, 20, 100.));
    assert_eq!(pixel(&display, 20, 5), 0xff0000);
    assert_eq!(pixel(&display, 20, 45), 0xffffff);
    // The end of its section carries the header out.
    send(&mut display, Wheel(20, 20, 180.));
    assert_eq!(pixel(&display, 20, 10), 0xff0000);
    assert_eq!(pixel(&display, 20, 25), 0x0000ff);
    assert_eq!(pixel(&display, 120, 10), 0xff0000);
    assert_eq!(pixel(&display, 120, 25), 0xffffff);
    send(&mut display, Wheel(20, 20, 100.));
    assert_eq!(pixel(&display, 20, 5), 0x0000ff);
}

#[test]
fn seeded_a_released_bar_rests_on_a_snap_position() {
    let mut display = open(STRIP);
    send(&mut display, Down(20, 94));
    send(&mut display, Move(70, 94));
    let held = offsets(&display).0;
    assert!(held > 80. && held < 145., "{held} follows the pointer");
    send(&mut display, Up(70, 94));
    assert_eq!(offsets(&display).0, 150.);
}

const BEHIND: &str = r##"component App:
  state over = false
  action enter(now: bool):
    over = now
  view:
    column align-items="start":
      box width=300 height=60 background-color=(over ? "#00ff00" : "#ff0000") hover=enter testId="behind"
      button commandfor="ask" command="show-modal" testId="open":
        text "Ask"
      dialog id="ask" aria-label="Sure?":
        text "Sure?"
"##;

#[test]
fn seeded_a_dialog_ends_and_blocks_hover_behind_it() {
    let mut display = open(BEHIND);
    press(&mut display, "open");
    assert!(display.host.presented().unwrap().card.is_some());
    let before = pixel(&display, 20, 20);
    send(&mut display, Move(20, 20));
    assert_eq!(pixel(&display, 20, 20), before);
}

const SIDEWAYS: &str = r##"component App:
  action go:
    focus("far")
  view:
    column align-items="start":
      scroll width=200 height=60 overflow="scroll":
        row:
          button press=go width=180 flex-shrink=0 testId="near":
            text "Near"
          button press=go width=180 flex-shrink=0 testId="far" id="far":
            text "Far"
"##;

#[test]
fn seeded_focus_brings_a_control_into_view_sideways() {
    let mut display = open(SIDEWAYS);
    for name in ["Tab", "Tab"] {
        send(&mut display, Stroke(name, Default::default(), false));
    }
    assert_eq!(display.host.focus(), display.host.find("far"));
    assert_eq!(offsets(&display).0, 160.);
    let mut display = open(SIDEWAYS);
    press(&mut display, "near");
    assert_eq!(offsets(&display).0, 160.);
}
