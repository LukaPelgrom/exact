//! Pictures, symbols and drawings in the painted window (LLP 1271.003).
#![cfg(feature = "standard")]
mod support;
use exact_linux::frame::Grid;
use exact_windows::Display;
use exact_windows_api::{describe, encode, Art, Runner};
use exact_windows_app::{check, Standard};
use std::path::Path;
use support::*;

const GREEN: u32 = 0x008000;
const RED: u32 = 0xff0000;

#[test]
fn seeded_a_packed_picture_is_in_the_first_frame_at_its_own_size() {
    let source = r##"component App:
  state loads = 0
  state failures = 0
  state other = 0
  action loaded:
    loads = loads + 1
  action failed(reason: string):
    failures = failures + 1
  action bump:
    other = other + 1
  view:
    column width=200 align-items="start":
      image "assets/sample.png" testId="picture" load=loaded error=failed
      image "assets/sample.png" width=30 height=30 object-fit="contain" testId="fitted"
      text `${loads} ${failures} ${other}` testId="told"
      button press=bump testId="bump":
        text "Bump"
"##;
    let mut display = open(source);
    // Three bands of the test picture.
    assert_eq!(bounds(&display, "picture"), [0, 0, 40, 20]);
    assert_eq!(count(&display, "picture", RED), 400);
    // Fifteen rows of thirty, centred.
    assert_eq!(pixel(&display, 1, 21), 0xffffff);
    assert_ne!(pixel(&display, 1, 35), 0xffffff);
    assert_eq!(display.host.text("told").as_deref(), Some("1 0 0"));
    for _ in 0..2 {
        click(&mut display, "bump");
    }
    assert_eq!(display.host.text("told").as_deref(), Some("1 0 2"));
}

#[test]
fn seeded_a_picture_that_cannot_load_reports_one_error() {
    // Nothing listens on this port.
    let source = r##"component App:
  state address = "http://127.0.0.1:1/a.png"
  state failures = ""
  action failed(reason: string):
    failures = `${failures}${reason}.`
  action change:
    address = "http://127.0.0.1:1/b.png"
  view:
    column width=200 align-items="start":
      image `${address}` width=20 height=20 testId="picture" error=failed
      text failures testId="told"
      button press=change testId="change":
        text "Change"
"##;
    let (woke, wakes) = std::sync::mpsc::channel();
    let mut display = waking(source, move || woke.send(()).unwrap_or_default());
    let settle = |display: &mut Display<Standard>, told: &str| {
        while display.host.text("told").as_deref() != Some(told) {
            let limit = std::time::Duration::from_secs(20);
            wakes.recv_timeout(limit).expect("the picture's result");
            show(display);
        }
    };
    settle(&mut display, "error.");
    click(&mut display, "change");
    settle(&mut display, "error.error.");
}

#[test]
fn seeded_a_symbol_takes_its_size_from_font_and_its_colour_from_the_page() {
    let source = r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column width=200 align-items="start" color="light-dark(#008000,#ff0000)":
      image "symbol:sf/star.fill" font-size=(on ? 40 : 20) testId="inherits"
      image "symbol:sf/star.fill" color="#0000ff" width=30 height=30 testId="own"
      button press=flip testId="flip":
        text "Flip"
"##;
    let mut display = open(source);
    let shape = |display: &Display<Standard>, name: &str| {
        let all = colours(display, bounds(display, name));
        all.iter().map(|(_, n)| *n).sum::<usize>() - count(display, name, 0xffffff)
    };
    assert_eq!(bounds(&display, "inherits"), [0, 0, 20, 20]);
    assert!(count(&display, "inherits", GREEN) > 10);
    assert!(count(&display, "own", 0x0000ff) > 20);
    let ink = shape(&display, "inherits");
    display.host.set_dark(true);
    show(&mut display);
    assert!(count(&display, "inherits", RED) > 10);
    assert_eq!(count(&display, "inherits", GREEN), 0);
    display.host.set_dark(false);
    show(&mut display);
    assert_eq!(shape(&display, "inherits"), ink);
    click(&mut display, "flip");
    assert_eq!(bounds(&display, "inherits"), [0, 0, 40, 40]);
}

#[test]
fn seeded_a_plain_button_fits_its_caption_and_symbol() {
    let source = r##"component App:
  view:
    column width=200 align-items="start":
      button testId="text":
        text "Add"
      button testId="both":
        image "symbol:add"
        text "Add"
      button testId="icon" aria-label="Add one":
        image "symbol:add"
      button testId="long":
        text "A much longer caption"
"##;
    let display = open(source);
    let width = |name| bounds(&display, name)[2];
    assert_eq!(width("both"), width("text") + 16);
    assert!(width("long") > 2 * width("text"));
    // The caption is dark in both. The symbol adds its strokes on the left.
    let dark = |area| {
        let all = colours(&display, area);
        let ink = all.iter().filter(|(colour, _)| colour & 0xff < 0x60);
        ink.map(|(_, count)| count).sum::<usize>()
    };
    let (both, text) = (bounds(&display, "both"), bounds(&display, "text"));
    assert!(dark(both) > dark(text) + 20);
    let [x, y, w, h] = bounds(&display, "icon");
    let marks = |x, w| dark([x, y + 4, w, h - 8]);
    assert_eq!(marks(x + 4, w / 2 - 4), marks(x + w / 2, w / 2 - 4));
    assert!(marks(x + 4, w / 2 - 4) > 10);
}

#[test]
fn seeded_state_recolours_one_drawing_and_leaves_its_neighbour() {
    let source = r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column width=200 align-items="start":
      for i in range(2) key=i:
        svg width=24 height=24 viewBox="0 0 24 24" fill=(on && i == 1 ? "red" : "green") testId=`mark-${i}`:
          path d="M4 4H20V20H4Z"
      row color="AccentColor":
        svg width=24 height=24 viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width=2 testId="accent":
          path d="M2 12H22"
      button press=flip testId="flip":
        text "Flip"
"##;
    let mut display = open(source);
    assert_eq!(count(&display, "mark-0", GREEN), 256);
    assert_eq!(count(&display, "mark-1", GREEN), 256);
    assert_eq!(count(&display, "accent", 0xffffff), 24 * 24 - 40);
    click(&mut display, "flip");
    assert_eq!(count(&display, "mark-0", GREEN), 256);
    assert_eq!(count(&display, "mark-1", RED), 256);
}

#[test]
fn seeded_a_package_without_a_picture_is_refused() {
    let source = r##"component App:
  view:
    column:
      image "assets/sample.png" testId="picture"
"##;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/apple-images");
    let plan = contract::compile(source).unwrap();
    let bytes = encode(&describe(&root, false).unwrap(), &plan, &Art::default()).unwrap();
    let error = check(&bytes, Runner::Standard).err().unwrap();
    assert!(error.contains("assets/sample.png"), "{error}");
}

#[test]
fn seeded_a_symbol_shows_everywhere_in_the_window_at_every_scale() {
    let source = r##"component App:
  view:
    column width=400 align-items="end":
      image "symbol:sf/star.fill" color="#0000ff" width=30 height=30 testId="far"
"##;
    let display = open(source);
    /// A window at twice the usual scale.
    struct Double;
    impl exact_windows::paint::Native for Double {
        fn grid(&self) -> Grid {
            Grid::new(SIZE, (SIZE.0 * 2, SIZE.1 * 2))
        }
    }
    let ink = |frame: &exact_windows::Frame| {
        let blue = |p: &&u32| **p == 0xff0000ff;
        frame.pixels.iter().filter(blue).count()
    };
    let small = ink(&display.host.presented().unwrap().frame);
    assert!(small > 100, "{small}");
    let painted = display
        .host
        .stage_native(Vec::new(), &mut Double, |_| Default::default());
    let large = ink(&painted.frame);
    assert!(large > small * 3, "{large} after {small}");
}
