use super::*;

const LEVEL: &str = r#"component App:
  state level = 2
  state inputs = 0
  state changes = 0
  action preview(v: number):
    inputs = inputs + 1
  action commit(v: number):
    changes = changes + 1
    level = v
  view:
    column padding=10:
      input type="range" value=level min=2 max=10 step=2 input=preview change=commit aria-label="Level" testId="level" width=220 height=28
      text `${level}/${inputs}/${changes}` testId="readout"
"#;

#[test]
#[cfg(not(feature = "slider"))]
fn seeded_slider_needs_a_presenter() {
    let plan = contract::compile(LEVEL).unwrap();
    let error = Display::boot(plan, (640, 480), 96).err().unwrap();
    assert!(error.contains("slider"), "{error}");
}

#[test]
#[cfg(feature = "slider")]
fn seeded_slider_uses_the_displayed_track_and_commits_one_normalized_edit() {
    let plan = contract::compile(LEVEL).unwrap();
    let mut app = Display::boot(plan, (640, 480), 192).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Expose, show).unwrap();
    let readout = |app: &Display| app.host.text("readout").unwrap();
    let pixel = |app: &Display, x| app.host.presented().unwrap().frame.pixel(x, 24).unwrap();
    let thumb = pixel(&app, 22);
    let rail = pixel(&app, 120);
    assert_ne!(thumb, rail);
    assert_eq!(readout(&app), "2/0/0");
    for input in [Down(60, 46), Cancel, Up(410, 46)] {
        app.dispatch(input, show).unwrap();
    }
    assert_eq!(readout(&app), "2/0/0");
    app.dispatch(Down(60, 46), show).unwrap();
    app.dispatch(Drag(408), show).unwrap();
    assert_eq!(pixel(&app, 204), thumb);
    assert_eq!(readout(&app), "2/0/0");
    app.dispatch(Up(252, 46), show).unwrap();
    assert_eq!(readout(&app), "6/1/1");
    assert_eq!(pixel(&app, 120), thumb);
    assert_eq!(pixel(&app, 204), rail);
    for (key, expected) in [
        ("ArrowRight", "8/2/2"),
        ("Home", "2/3/3"),
        ("End", "10/4/4"),
        ("PageDown", "8/5/5"),
        ("PageUp", "10/6/6"),
    ] {
        app.dispatch(Stroke(key, Held::default(), false), show)
            .unwrap();
        assert_eq!(readout(&app), expected);
    }
    app.dispatch(Stroke("ArrowLeft", Held::default(), true), show)
        .unwrap();
    assert_eq!(readout(&app), "10/6/6");
}

#[test]
#[cfg(feature = "slider")]
fn seeded_slider_discards_a_drag_on_replacement_resize_or_escape() {
    let source = LEVEL.replace("  view:", "  action reset:\n    level = 4\n  view:")
        + "      button \"Reset\" press=reset aria-keyshortcuts=\"F5\"\n";
    let mut app = Display::boot(contract::compile(&source).unwrap(), (320, 240), 96).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Expose, show).unwrap();
    for cancel in [
        Stroke("F5", Held::default(), false),
        Resize((340, 240), 96),
        Stroke("Escape", Held::default(), false),
    ] {
        for input in [Down(30, 24), Drag(180), cancel, Up(210, 24)] {
            app.dispatch(input, show).unwrap();
        }
        assert!(!app.host.pointer_pressed());
        assert_eq!(app.host.text("readout").as_deref(), Some("4/0/0"));
    }
    let disabled = LEVEL.replace("step=2", "step=2 disabled=true");
    let mut app = Display::boot(contract::compile(&disabled).unwrap(), (320, 240), 96).unwrap();
    for input in [
        Expose,
        Down(30, 24),
        Up(200, 24),
        Stroke("End", Held::default(), false),
    ] {
        app.dispatch(input, show).unwrap();
    }
    assert_eq!(app.host.text("readout").as_deref(), Some("2/0/0"));
}

/// Use the same path for explicit range values and the keyboard. No
/// adjustment may usurp an active pointer preview or move focus.
#[test]
#[cfg(feature = "slider")]
fn seeded_slider_value_refuses_invalid_or_competing_edits_without_a_press() {
    let mut app = Display::boot(contract::compile(LEVEL).unwrap(), (640, 480), 192).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Expose, show).unwrap();
    let node = app.host.find("level").unwrap();
    let focus = app.host.focus();
    let level = app.host.slider_value(node).unwrap();
    assert_eq!((level.min, level.max, level.value), (2., 10., 2.));
    assert_eq!((level.small_change, level.large_change), (2., 2.));
    for invalid in [f64::NAN, f64::NEG_INFINITY, 1.999, 10.001, f64::INFINITY] {
        assert!(!app.host.set_slider_value(node, invalid).unwrap());
    }
    assert!(app.host.set_slider_value(node, 5.8).unwrap());
    assert_eq!(app.host.focus(), focus);
    assert!(!app.host.set_slider_value(node, 8.).unwrap());
    app.dispatch(Expose, show).unwrap();
    assert_eq!(app.host.text("readout").unwrap(), "6/1/1");
    assert_eq!(app.host.slider_value(node).unwrap().value, 6.);
    app.dispatch(Down(60, 46), show).unwrap();
    app.dispatch(Drag(408), show).unwrap();
    assert_eq!(app.host.slider_value(node).unwrap().value, 6.);
    assert!(!app.host.set_slider_value(node, 10.).unwrap());
    app.dispatch(Up(408, 46), show).unwrap();
    assert_eq!(app.host.text("readout").unwrap(), "10/2/2");

    let disabled = LEVEL.replace("step=2", "step=2 disabled=true");
    let mut app = Display::boot(contract::compile(&disabled).unwrap(), (320, 240), 96).unwrap();
    app.dispatch(Expose, show).unwrap();
    let node = app.host.find("level").unwrap();
    assert_eq!(app.host.slider_value(node).unwrap().value, 2.);
    assert!(!app.host.set_slider_value(node, 8.).unwrap());
    let text = app.host.find("readout").unwrap();
    assert!(app.host.slider_value(text).is_none());
    assert!(!app.host.set_slider_value(text, 8.).unwrap());
    assert_eq!(app.host.text("readout").unwrap(), "2/0/0");
}

#[test]
#[cfg(feature = "slider")]
fn seeded_slider_value_requires_a_visible_presented_control() {
    let source = LEVEL.replace(
        "column padding=10:",
        "column height=60 overflow=\"scroll\":\n      text \"Above\" height=100 flex-shrink=0",
    );
    let mut app = Display::boot(contract::compile(&source).unwrap(), (320, 240), 96).unwrap();
    let show = |frame, _| Ok(frame);
    let node = app.host.find("level").unwrap();
    assert!(!app.host.set_slider_value(node, 4.).unwrap());
    app.dispatch(Expose, show).unwrap();
    assert_eq!(app.host.slider_value(node).unwrap().value, 2.);
    assert!(!app.host.set_slider_value(node, 4.).unwrap());
    assert_eq!(app.host.text("readout").unwrap(), "2/0/0");
}
