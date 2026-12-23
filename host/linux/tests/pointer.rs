//! A pointer and a finger (LLP 1231 D11), by the cases exact2 holds its own presenter to
//! (`host/painted/src/presenter/touch_tests.rs`): what a press focuses and shows, what a
//! tap is and what a pan is, and what the wheel moves.
mod support;
use exact_linux::{Host, Keys, Rect, Typed, TOUCH_SLOP};
use std::cell::RefCell;
use std::rc::Rc;
use support::text;

/// A page: a field, two buttons one over the other's corner, a disabled button, a list
/// of buttons in a scroller with a second scroller inside it, and a dialog.
const PAGE: &str = r#"component App
  state log = ""
  state name = ""
  action rename(v: string)
    name = v
  action press(which: string)
    log = `${log}${which};`
  action ask
    showModal("sure")
  view
    box position="relative" width=320 height=400
      input value=name input=rename aria-label="Name" testId="name" position="absolute" left=10 top=10 width=140 height=30
      button "Under" press=press("under") testId="under" position="absolute" left=10 top=50 width=100 height=40
      button "Over" press=press("over") testId="over" position="absolute" left=90 top=70 width=100 height=40
      button "Off" press=press("off") disabled=true testId="off" position="absolute" left=120 top=60 width=100 height=40
      button "Ask" press=ask testId="ask" position="absolute" left=200 top=10 width=100 height=30
      scroll testId="outer" position="absolute" left=10 top=130 width=300 height=120
        button "Row 1" press=press("row1") testId="row1" height=40
        scroll testId="inner" height=60
          text "a" height=40
          text "b" height=40
          text "c" height=40
        button "Row 2" press=press("row2") testId="row2" height=40
        button "Row 3" press=press("row3") testId="row3" height=40
        button "Row 4" press=press("row4") testId="row4" height=40
      text log testId="log" position="absolute" left=10 top=260
      text name testId="shown" position="absolute" left=10 top=290
      dialog id="sure" width=160 padding=8
        button "Yes" press=press("yes") testId="yes"
"#;

fn boot() -> Host {
    support::boot(PAGE, (320, 400))
}

/// The box the presented frame shows the control named `name` in.
fn shown(host: &Host, name: &str) -> Rect {
    let node = host.find(name).unwrap();
    let controls = &host.presented().unwrap().controls;
    let control = controls.iter().find(|control| control.node == node);
    control
        .unwrap_or_else(|| panic!("`{name}` is not shown"))
        .rect
}

fn centre(host: &Host, name: &str) -> (f32, f32) {
    let rect = shown(host, name);
    (
        rect.x as f32 + rect.w as f32 / 2.0,
        rect.y as f32 + rect.h as f32 / 2.0,
    )
}

fn click(host: &mut Host, at: (f32, f32)) {
    host.pointer_down(at.0, at.1).unwrap();
    host.pointer_up(at.0, at.1).unwrap();
    host.frame().unwrap();
}

fn click_on(host: &mut Host, name: &str) {
    let at = centre(host, name);
    click(host, at);
}

/// A finger down at `from`, moved through each of `through`, and lifted.
fn finger(host: &mut Host, from: (f32, f32), through: &[(f32, f32)]) {
    host.touch_down(1, from.0, from.1);
    for &(x, y) in through {
        host.touch_move(1, x, y).unwrap();
    }
    host.touch_up(1).unwrap();
    host.frame().unwrap();
}

fn focused(host: &Host) -> String {
    let meta = host
        .focus()
        .and_then(|focus| host.companion().nodes.get(&focus));
    meta.and_then(|m| m.test_id.clone()).unwrap_or_default()
}

fn port(host: &Host, name: &str) -> exact_linux::paint::Scroller {
    let node = host.find(name).unwrap();
    let scrollers = &host.presented().unwrap().scrollers;
    *scrollers.iter().find(|s| s.node == node).unwrap()
}

/// Whether the frame shows the focus on the control named `name`: its ground is ink.
fn ringed(host: &Host, name: &str) -> bool {
    let rect = shown(host, name);
    let frame = &host.presented().unwrap().frame;
    frame.pixel(rect.x + 3, rect.y + 3).unwrap() & 0xff < 0x10
}

#[test]
fn seeded_keyboard_focus_after_a_click_survives_prevent_default() {
    let source = r#"component App:
  action move(key: string):
    if key == "ArrowDown":
      focus("second")
      preventDefault()
  view:
    column keydown=move:
      button "First" testId="first" width=100 height=40
      button "Second" testId="second" width=100 height=40
"#;
    let mut host = support::boot(source, (160, 100));
    host.keys_are(Keys::Keyboard);
    click_on(&mut host, "first");
    assert!(!ringed(&host, "first"));
    host.stroke("Control", Default::default(), false).unwrap();
    host.frame().unwrap();
    assert!(!ringed(&host, "first"));
    host.stroke("ArrowDown", Default::default(), false).unwrap();
    host.frame().unwrap();
    assert_eq!(focused(&host), "second");
    assert!(ringed(&host, "second"));
    click_on(&mut host, "first");
    assert!(!ringed(&host, "first"));
}

#[test]
fn seeded_a_held_button_needs_the_same_id_until_release() {
    let source = r#"component App:
  state turn = 0
  state count = 0
  action add:
    count = count + 1
  action step(key: string):
    if key == "ArrowDown" || key == "ArrowUp":
      turn = turn == 0 ? 1 : 0
      preventDefault()
    if key == "ArrowLeft":
      preventDefault()
  view:
    column keydown=step:
      button "Add" id=`add-${turn}` press=add testId="add" width=100 height=40
      button "Next" press=add aria-keyshortcuts="F3"
      text `${count}` testId="count"
"#;
    let mut host = support::boot(source, (160, 100));
    host.keys_are(Keys::Keyboard);
    let (x, y) = centre(&host, "add");
    let first = host.find("add-0").unwrap();
    host.pointer_down(x, y).unwrap();
    for (key, id) in [("ArrowDown", "add-1"), ("ArrowUp", "add-0")] {
        host.stroke(key, Default::default(), false).unwrap();
        host.frame().unwrap();
        assert_eq!(host.focus(), Some(first));
        assert_eq!(host.find(id), Some(first));
        assert!(host.pointer_pressed());
    }
    host.pointer_up(x, y).unwrap();
    host.frame().unwrap();
    assert_eq!(text(&host, "count"), "0");
    host.pointer_down(x, y).unwrap();
    for key in ["Control", "ArrowLeft", "F3"] {
        host.stroke(key, Default::default(), false).unwrap();
        host.frame().unwrap();
    }
    host.pointer_up(x, y).unwrap();
    host.frame().unwrap();
    assert_eq!(text(&host, "count"), "2");
}

#[test]
fn a_click_presses_the_button_under_it_and_a_key_then_shows_the_focus() {
    let mut host = boot();
    let at = centre(&host, "ask");
    host.pointer_down(at.0, at.1).unwrap();
    assert_eq!(
        focused(&host),
        "ask",
        "the focus moves as the button goes down"
    );
    assert!(
        host.companion().open_modals.is_empty(),
        "and the press waits for the lift"
    );
    host.pointer_up(at.0, at.1).unwrap();
    assert_eq!(host.companion().open_modals, ["sure"]);
    let mut host = boot();
    host.keys_are(Keys::Keyboard);
    click_on(&mut host, "under");
    assert_eq!(
        (text(&host, "log").as_str(), focused(&host).as_str()),
        ("under;", "under")
    );
    assert!(
        !ringed(&host, "under"),
        "a focus the pointer placed is not shown"
    );
    host.key_down(42, false).unwrap();
    host.frame().unwrap();
    assert!(!ringed(&host, "under"), "nor by a modifier alone");
    host.key_down(108, false).unwrap();
    host.frame().unwrap();
    assert!(ringed(&host, "under"), "a key shows it");
}

#[test]
fn a_press_that_lifts_off_its_button_presses_nothing() {
    let mut host = boot();
    let (under, off) = (centre(&host, "under"), centre(&host, "ask"));
    host.pointer_down(10.0 + 5.0, 50.0 + 5.0).unwrap();
    host.pointer_up(off.0, off.1).unwrap();
    host.pointer_up(under.0, under.1).unwrap();
    host.frame().unwrap();
    assert_eq!(
        text(&host, "log"),
        "",
        "neither the button left nor the one lifted on"
    );
    assert!(host.companion().open_modals.is_empty());
}

#[test]
fn the_topmost_control_at_a_point_takes_the_click() {
    let mut host = boot();
    click(&mut host, (100.0, 80.0));
    assert_eq!(
        text(&host, "log"),
        "over;",
        "where two overlap, the one painted last"
    );
    click(&mut host, (20.0, 60.0));
    assert_eq!(text(&host, "log"), "over;under;");
}

#[test]
fn the_pointer_passes_through_a_control_that_ignores_it() {
    let page = PAGE.replace(r#"button "Over""#, r#"button "Over" pointer-events="none""#);
    let mut host = support::boot(&page, (320, 400));
    let at = (100., 80.);
    click(&mut host, at);
    finger(&mut host, at, &[]);
    assert_eq!(text(&host, "log"), "under;under;");
    assert_eq!(focused(&host), "under");
    host.keys_are(Keys::Keyboard);
    host.key_down(15, false).unwrap(); // Tab
    assert_eq!(focused(&host), "over", "keys still reach the upper button");
}

#[test]
fn inherited_pointer_changes_take_effect_when_presented() {
    let page = PAGE
        .replace(
            "box position",
            r#"box pointer-events=(log == "" ? "none" : "auto") position"#,
        )
        .replace(
            r#"button "Under""#,
            r#"button "Under" pointer-events="auto""#,
        );
    let mut host = support::boot(&page, (320, 400));
    host.press(host.find("under").unwrap()).unwrap();
    let over = host.find("over").unwrap();
    assert!(!host.companion().nodes[&over].pointer_ignored);
    host.pointer_down(100., 80.).unwrap();
    assert_eq!(focused(&host), "under", "only Under opted back in");
    host.frame().unwrap();
    host.pointer_up(100., 80.).unwrap();
    click(&mut host, (100., 80.));
    assert_eq!(text(&host, "log"), "under;over;");
}

#[test]
fn a_click_on_a_field_shows_its_focus_and_one_on_nothing_takes_the_focus_away() {
    let mut host = boot();
    host.keys_are(Keys::Keyboard);
    click_on(&mut host, "name");
    assert_eq!(focused(&host), "name");
    assert!(
        ringed(&host, "name"),
        "a field shows the focus a pointer gave it"
    );
    host.key_down(23, false).unwrap();
    host.frame().unwrap();
    assert_eq!(text(&host, "shown"), "i", "and the keys type into it");
    click(&mut host, (300.0, 380.0));
    assert_eq!(host.focus(), None);
}

#[test]
fn a_disabled_button_shields_the_button_below_and_leaves_the_focus() {
    let mut host = boot();
    click_on(&mut host, "under");
    let at = centre(&host, "off");
    assert!(shown(&host, "over").contains(at.0 as i32, at.1 as i32));
    click(&mut host, at);
    finger(&mut host, at, &[]);
    assert_eq!(
        (text(&host, "log").as_str(), focused(&host).as_str()),
        ("under;", "under")
    );
}

#[test]
fn a_click_reaches_only_what_an_open_dialog_shows() {
    let mut host = boot();
    click_on(&mut host, "ask");
    assert_eq!(host.companion().open_modals, ["sure"]);
    click(&mut host, (20.0, 60.0));
    assert_eq!(text(&host, "log"), "", "the page behind takes no click");
    click_on(&mut host, "yes");
    assert_eq!(text(&host, "log"), "yes;");
}

#[test]
fn a_tap_that_drifts_inside_the_slop_still_presses_at_its_lift() {
    let mut host = boot();
    let at = centre(&host, "under");
    host.touch_down(1, at.0, at.1);
    host.touch_move(1, at.0 + 3.0, at.1 + 4.0).unwrap();
    assert_eq!(
        (text(&host, "log").as_str(), host.focus()),
        ("", None),
        "nothing until the lift"
    );
    // A drift that leaves the button and stays in the slop is still that button's tap.
    host.touch_move(1, at.0, at.1 + TOUCH_SLOP).unwrap();
    host.touch_up(1).unwrap();
    host.frame().unwrap();
    assert_eq!(
        (text(&host, "log").as_str(), focused(&host).as_str()),
        ("under;", "under")
    );
    assert!(!ringed(&host, "under"));
}

#[test]
fn seeded_with_no_slop_a_drifting_tap_presses_nothing() {
    let mut host = boot();
    host.slop_with(0.0);
    let at = centre(&host, "under");
    finger(&mut host, at, &[(at.0 + 3.0, at.1 + 4.0)]);
    assert_eq!(text(&host, "log"), "");
}

#[test]
fn a_pan_moves_its_scroller_and_neither_presses_nor_focuses_the_button_it_began_on() {
    let mut host = boot();
    let at = centre(&host, "row1");
    // The first move past the slop begins the pan, and the scroller follows from there.
    finger(&mut host, at, &[(at.0, at.1 - 12.0), (at.0, at.1 - 42.0)]);
    assert_eq!(port(&host, "outer").offset, 30.0);
    assert_eq!((text(&host, "log").as_str(), host.focus()), ("", None));
    finger(&mut host, at, &[(at.0, at.1 + 12.0), (at.0, at.1 + 200.0)]);
    assert_eq!(
        port(&host, "outer").offset,
        0.0,
        "and stops at its content's start"
    );
}

#[test]
fn a_pan_and_the_wheel_move_the_innermost_scroller_that_can_move_that_way() {
    let mut host = boot();
    let inner = port(&host, "inner").port;
    let at = (inner.x as f32 + 20.0, inner.y as f32 + 30.0);
    host.wheel(at.0, at.1, 25.0).unwrap();
    host.frame().unwrap();
    assert_eq!(nested(&host), (25.0, 0.0));
    host.wheel(at.0, at.1, 500.0).unwrap();
    host.frame().unwrap();
    assert_eq!(nested(&host), (60.0, 0.0), "to its end");
    // At its end the inner scroller has no room that way, and the outer one moves.
    host.wheel(at.0, at.1, 25.0).unwrap();
    host.frame().unwrap();
    assert_eq!(nested(&host), (60.0, 25.0));
    host.wheel(at.0, at.1 - 25.0, -10.0).unwrap();
    host.frame().unwrap();
    assert_eq!(nested(&host), (50.0, 25.0), "back up");
    let inner = port(&host, "inner").port;
    let at = (inner.x as f32 + 20.0, inner.y as f32 + 30.0);
    finger(&mut host, at, &[(at.0, at.1 + 10.0), (at.0, at.1 + 30.0)]);
    assert_eq!(nested(&host), (30.0, 25.0));
    host.wheel(5.0, 5.0, 40.0).unwrap();
    host.frame().unwrap();
    assert_eq!(nested(&host), (30.0, 25.0), "no scroller there");
}

fn nested(host: &Host) -> (f32, f32) {
    (port(host, "inner").offset, port(host, "outer").offset)
}

#[test]
fn a_second_finger_is_not_followed_and_a_finger_taken_away_presses_nothing() {
    let mut host = boot();
    let (under, ask) = (centre(&host, "under"), centre(&host, "ask"));
    host.touch_down(1, under.0, under.1);
    host.touch_down(2, ask.0, ask.1);
    host.touch_up(2).unwrap();
    assert!(
        host.companion().open_modals.is_empty(),
        "the second finger taps nothing"
    );
    host.touch_up(1).unwrap();
    assert_eq!(text(&host, "log"), "under;");
    host.touch_down(3, under.0, under.1);
    host.touch_cancel();
    host.touch_up(3).unwrap();
    assert_eq!(text(&host, "log"), "under;");
}

#[test]
fn on_a_keypad_a_tap_on_a_field_asks_the_systems_keyboard() {
    let mut host = boot();
    let asked: Rc<RefCell<Vec<(String, Typed)>>> = Rc::default();
    let record = asked.clone();
    host.keyboard_with(Box::new(move |title, _, typed| {
        record.borrow_mut().push((title.to_string(), typed));
    }));
    let at = centre(&host, "name");
    finger(&mut host, at, &[]);
    assert_eq!(asked.borrow().len(), 1);
    assert_eq!(asked.borrow()[0].0, "Name");
    let (_, typed) = asked.borrow_mut().pop().unwrap();
    typed.give(Some("flipper".into()));
    host.settle().unwrap();
    assert_eq!(text(&host, "shown"), "flipper");
    // With a keyboard to type on, the field is typed into and the system is not asked.
    host.keys_are(Keys::Keyboard);
    host.frame().unwrap();
    finger(&mut host, at, &[]);
    assert!(asked.borrow().is_empty());
}

#[test]
fn a_press_repaints_only_when_the_visible_focus_changes() {
    let mut host = boot();
    let (x, y) = centre(&host, "ask");
    host.pointer_down(x, y).unwrap();
    assert_eq!(focused(&host), "ask");
    assert!(!host.stale(), "a hidden focus should not cost a frame");
    assert_eq!(host.stage().frame, host.presented().unwrap().frame);
    host.pointer_leave();

    let (fx, fy) = centre(&host, "name");
    host.pointer_down(fx, fy).unwrap();
    assert!(host.stale(), "a field shows its focus");
    host.frame().unwrap();
    host.pointer_down(fx, fy).unwrap();
    assert!(!host.stale(), "the same field is still focused");
    host.pointer_down(x, y).unwrap();
    assert!(host.stale(), "remove the field's focus");
    host.pointer_down(x, y).unwrap();
    assert!(host.stale(), "a second press must preserve pending work");
    host.frame().unwrap();

    host.keys_are(Keys::Keyboard);
    host.key_down(108, false).unwrap();
    host.frame().unwrap();
    assert!(ringed(&host, "ask"));
    host.pointer_down(x, y).unwrap();
    assert!(host.stale(), "remove the keyboard focus ring");
    host.frame().unwrap();
    assert!(!ringed(&host, "ask"));
}

#[test]
fn seeded_nested_wheel_retargets_each_turn_at_the_inner_limit() {
    let mut host = boot();
    let inner = port(&host, "inner").port;
    let x = inner.x as f32 + 20.;
    let y = inner.y as f32 + 30.;
    for (step, outer) in [(25., 0.), (500., 0.), (25., 25.)] {
        let more = std::iter::from_fn(|| panic!("read past a nested port"));
        host.wheel_series(x, y, step, more).unwrap();
        host.frame().unwrap();
        assert_eq!(port(&host, "outer").offset, outer);
    }
    assert_eq!(port(&host, "inner").offset, 60.);
}

#[test]
fn wheel_pan_and_keys_chain_to_ancestors_not_overlapping_siblings() {
    let page = r#"component App
  view
    scroll testId="page" width=160 height=100
      box position="relative" height=140
        scroll testId="list" position="absolute" width=160 height=100
          text "Books" height=240
        scroll testId="panel" position="absolute" left=60 width=100 height=100
          button "Shelves" height=40
          text "Rows" height=100
"#;
    let mut host = support::boot(page, (160, 100));
    let offsets = |h: &Host| ["panel", "list", "page"].map(|id| port(h, id).offset);
    for expected in [[20., 0., 0.], [40., 0., 0.], [40., 0., 20.]] {
        let more = std::iter::from_fn(|| panic!("read past overlapping ports"));
        host.wheel_series(80., 50., 20., more).unwrap();
        host.frame().unwrap();
        assert_eq!(offsets(&host), expected);
    }
    finger(&mut host, (80., 50.), &[(80., 40.), (80., 20.)]);
    assert_eq!(offsets(&host), [40., 0., 40.]);

    // At both limits a pan can still reverse on the panel.
    host.wheel(80., 50., 10.).unwrap();
    host.frame().unwrap();
    assert_eq!(offsets(&host), [40., 0., 40.]);
    finger(&mut host, (80., 50.), &[(80., 40.), (80., 30.), (20., 40.)]);
    assert_eq!(offsets(&host), [30., 0., 40.]);
    host.wheel(20., 50., 10.).unwrap();
    host.frame().unwrap();
    assert_eq!(offsets(&host), [30., 10., 40.]);

    let mut host = support::boot(page, (160, 100));
    host.stroke("Tab", Default::default(), false).unwrap();
    for (key, expected) in [
        ("PageDown", [40., 0., 0.]),
        ("PageDown", [40., 0., 40.]),
        ("PageDown", [40., 0., 40.]),
        ("PageUp", [0., 0., 40.]),
        ("Home", [0., 0., 0.]),
        ("End", [40., 0., 0.]),
        ("ArrowUp", [22., 0., 0.]),
        ("ArrowDown", [40., 0., 0.]),
    ] {
        host.stroke(key, Default::default(), false).unwrap();
        host.frame().unwrap();
        assert_eq!(offsets(&host), expected, "{key}");
    }
}

fn split() -> Host {
    support::boot(include_str!("split.contract"), (667, 200))
}

#[test]
fn split_rtl_places_the_sidebar_on_the_right() {
    let source = r##"routes nav:
  home "/" split Folders width=240 empty=Empty:
    item "/item" Empty
component App:
  view:
    main direction="rtl" width="100%" height="100%":
      outlet
component Folders:
  view:
    box position="absolute" inset=0 background-color="#aa2200"
component Empty:
  view:
    box position="absolute" inset=0 background-color="#003399"
"##;
    let host = support::boot(source, (667, 200));
    let frame = &host.presented().unwrap().frame;
    assert_eq!(frame.pixel(427, 50), Some(0xffaa2200));
    assert_eq!(frame.pixel(426, 50), Some(0xff003399));
}

#[test]
fn split_paints_both_sides_of_the_divider() {
    let host = split();
    let frame = &host.presented().unwrap().frame;
    assert_eq!(
        [319, 320, 666].map(|x| frame.pixel(x, 150).unwrap()),
        [0xffaa2200, 0xff003399, 0xff003399]
    );
}

#[test]
fn split_clicks_reach_the_placeholder_and_the_selected_detail() {
    let mut host = split();
    click(&mut host, (400., 20.));
    assert_eq!(text(&host, "total"), "Total 1");
    click(&mut host, (80., 20.));
    assert_eq!(host.url(), "/item");
    click(&mut host, (400., 20.));
    assert_eq!(host.url(), "/");
}

#[test]
fn split_wheel_only_scrolls_the_pane_under_the_pointer() {
    let mut host = split();
    for (x, offset) in [(400., 30.), (80., 30.)] {
        host.wheel(x, 80., 30.).unwrap();
        host.frame().unwrap();
        assert_eq!(port(&host, "port").offset, offset);
    }
    assert_eq!(shown(&host, "add"), Rect::snap(320., -30., 347., 44.));
}

#[test]
fn split_focus_follows_the_displayed_columns() {
    use exact_linux::{Direction, Key};
    let mut host = split();
    for (direction, name) in [
        (Direction::Right, "list"),
        (Direction::Right, "add"),
        (Direction::Left, "list"),
    ] {
        support::key(&mut host, Key::Arrow(direction));
        assert_eq!(focused(&host), name);
    }
}

#[test]
fn split_button_names_and_bounds_follow_reading_order() {
    let host = split();
    let scene = host.snapshot();
    let buttons: Vec<_> = scene
        .reading_order()
        .into_iter()
        .filter(|&id| scene.role(id) == Some(exact_scene::Role::Button))
        .map(|id| (scene.name(id).unwrap(), scene.window_frame(id).unwrap()))
        .collect();
    assert_eq!(
        buttons,
        [
            ("List".into(), (0., 0., 320., 44.)),
            ("Add".into(), (320., 0., 347., 44.))
        ]
    );
}

#[test]
fn split_collapsed_placeholder_skips_tab_and_enter() {
    let mut host = split();
    host.resize((599, 200)).unwrap();
    host.frame().unwrap();
    for key in ["Tab", "Tab", "Enter"] {
        host.stroke(key, Default::default(), false).unwrap();
        host.frame().unwrap();
    }
    assert_eq!(host.url(), "/item");
    assert_eq!(shown(&host, "close"), Rect::snap(0., 0., 599., 44.));
}

#[test]
fn split_placeholder_loses_focus_and_keeps_its_state_while_collapsed() {
    let mut host = split();
    let add = host.find("add").unwrap();
    let scroll = host.find("port").unwrap();
    click_on(&mut host, "add");
    assert_eq!(host.focus(), Some(add));

    host.resize((599, 200)).unwrap();
    host.frame().unwrap();
    let scene = host.snapshot();
    assert!(scene.inert(add));
    assert!(!scene.reading_order().contains(&scroll));
    assert_eq!(host.focus(), None);
    let shown = host.presented().unwrap();
    assert!(shown.controls.iter().all(|c| c.node != add));
    assert!(shown.scrollers.is_empty());
    host.set_focus(Some(add));
    assert_eq!(host.focus(), None);
    host.wheel(400., 80., 30.).unwrap();
    host.press(add).unwrap();
    host.frame().unwrap();

    host.resize((667, 200)).unwrap();
    host.frame().unwrap();
    assert_eq!(text(&host, "total"), "Total 1");
    assert_eq!(port(&host, "port").offset, 0.);
    assert!(host.snapshot().reading_order().contains(&add));
    click_on(&mut host, "add");
    assert_eq!(text(&host, "total"), "Total 2");
}

#[cfg(feature = "drag-source")]
#[test]
fn seeded_lift_owns_one_visible_press_and_keeps_the_original_text() {
    let mut host = support::boot(
        r##"component App:
  state name = "朝 ☕"
  state clicked = false
  action edit:
    name = "New text"
  action open:
    clicked = true
  view:
    column:
      link href="#detail" testId="card" id=name press=open draggable=true dataTransfer=DataTransfer(text=name) width=160 height=32:
        text name
      button "Edit" testId="edit" press=edit height=32
      if clicked:
        text "Reader" testId="opened"
"##,
        (320, 240),
    );
    let at = centre(&host, "card");
    let other = centre(&host, "edit");
    let down = |host: &mut Host| {
        host.pointer_down(at.0, at.1).unwrap();
        host.frame().unwrap();
    };
    let up = |host: &mut Host| {
        host.pointer_up(at.0, at.1).unwrap();
        host.frame().unwrap();
    };
    assert!(host.take_drag_source(at).is_none());
    host.pointer_down(at.0, f32::NAN).unwrap();
    up(&mut host);
    assert!(host.find("opened").is_none());
    down(&mut host);
    assert!(host.take_drag_source(other).is_none());
    assert!(host.take_drag_source((f32::NAN, at.1)).is_none());
    host.pointer_leave();
    assert!(host.take_drag_source(at).is_none());
    down(&mut host);
    let held = host.take_drag_source(at).unwrap();
    assert!(host.take_drag_source(at).is_none());
    up(&mut host);
    assert!(host.find("opened").is_none());
    down(&mut host);
    host.press(host.find("edit").unwrap()).unwrap();
    assert!(host.take_drag_source(at).is_none());
    host.frame().unwrap();
    assert!(host.take_drag_source(at).is_none());
    assert_eq!(held.text(), "朝 ☕");
    down(&mut host);
    assert_eq!(host.take_drag_source(at).unwrap().text(), "New text");
    down(&mut host);
    up(&mut host);
    assert!(host.find("opened").is_some());
}
