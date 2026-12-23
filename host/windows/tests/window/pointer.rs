use super::*;

#[cfg(feature = "text-drag")]
#[path = "transfer.rs"]
mod transfer;

#[test]
fn pointer_and_keyboard_reach_the_visible_controls() {
    let mut display = boot();
    let mut frames = Vec::new();
    let mut show = |frame: Frame, _| {
        frames.push(frame.clone());
        Ok(frame)
    };
    display.dispatch(Expose, &mut show).unwrap();
    let button = display.host.presented().unwrap().controls[0].rect;
    let (x, y) = (button.x + 8, button.y + 8);
    let targets = display.targets();
    let pressed = targets.capture(Down(x, y));
    let released = targets.capture(Up(x, y));
    display.deliver(pressed, &mut show).unwrap();
    display.deliver(released, &mut show).unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    let added = display.host.presented().unwrap().frame.clone();
    display
        .dispatch(Stroke("Enter", Held::default(), true), &mut show)
        .unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 1"));
    display
        .dispatch(Stroke("Tab", Held::default(), false), &mut show)
        .unwrap();
    display
        .dispatch(Stroke("Enter", Held::default(), false), &mut show)
        .unwrap();
    assert_eq!(display.host.text("total").as_deref(), Some("Total: 0"));
    display.dispatch(Resize((640, 300), 96), &mut show).unwrap();
    assert_eq!(frames.last().unwrap().width, 640);
    assert_ne!(frames[0], added);
}

#[test]
fn seeded_mouse_record_uses_the_release_in_layout_pixels_and_expires() {
    let source = r#"component App:
  state result = ""
  action choose(id: number, e: MouseEvent):
    result = `${id} ${e.clientX} ${e.clientY} ${e.shiftKey} ${e.ctrlKey} ${e.altKey} ${e.metaKey}`
  view:
    column:
      button "Open" height=48 press=choose(9)
      button "Disabled" disabled=true height=48 press=choose(2)
      text result testId="result"
"#;
    let mut app = Display::boot(contract::compile(source).unwrap(), (640, 480), 192).unwrap();
    let show = |frame, _| Ok(frame);
    app.dispatch(Expose, show).unwrap();
    let rect = app.host.presented().unwrap().controls[0].rect;
    let (x, y) = (rect.x + 12, rect.y + 18);
    let down = Down(2 * x - 4, 2 * y);
    app.dispatch(down, show).unwrap();
    app.dispatch(Up(2 * x, 2 * y), show).unwrap();
    assert_eq!(
        app.host.text("result"),
        Some(format!("9 {x} {y} false false false false"))
    );
    let held = Held {
        shift: true,
        alt: true,
        ..Held::default()
    };
    let up = MouseUp(2 * x, 2 * y, held);
    let stale = app.targets().capture(up);
    app.dispatch(down, show).unwrap();
    app.dispatch(Cancel, show).unwrap();
    app.dispatch(up, show).unwrap();
    app.dispatch(down, show).unwrap();
    app.dispatch(MouseUp(2 * x, 2 * y + 96, held), show)
        .unwrap();
    app.dispatch(Down(2 * x, 2 * y + 96), show).unwrap();
    app.dispatch(MouseUp(2 * x, 2 * y + 96, held), show)
        .unwrap();
    assert_eq!(
        app.host.text("result"),
        Some(format!("9 {x} {y} false false false false"))
    );
    app.dispatch(down, show).unwrap();
    app.dispatch(up, show).unwrap();
    assert_eq!(
        app.host.text("result"),
        Some(format!("9 {x} {y} true false true false"))
    );
    app.dispatch(Stroke("Enter", Held::default(), false), show)
        .unwrap();
    assert_eq!(
        app.host.text("result").as_deref(),
        Some("9 0 0 false false false false")
    );

    app.dispatch(Resize((640, 480), 120), show).unwrap();
    app.dispatch(Down(10, 15), show).unwrap();
    app.deliver(stale, show).unwrap();
    let held = Held {
        control: true,
        meta: true,
        ..Held::default()
    };
    app.dispatch(MouseUp(15, 20, held), show).unwrap();
    assert_eq!(
        app.host.text("result").as_deref(),
        Some("9 0 0 false false false false")
    );
    app.dispatch(Down(10, 15), show).unwrap();
    app.dispatch(MouseUp(15, 20, held), show).unwrap();
    assert_eq!(
        app.host.text("result").as_deref(),
        Some("9 12 16 false true false true")
    );
}

#[cfg(feature = "button-access")]
#[test]
fn seeded_command_access_alone_keeps_scrolling_content_private() {
    struct Toolbar;
    impl exact_windows::Calls for Toolbar {
        fn call(&mut self, _: &str, _: &[exact_plan::Value], _: exact_windows::Answer) {
            panic!("no calls")
        }
    }
    impl exact_windows::Sources for Toolbar {
        const NAMES: &'static [&'static str] = &[];
        const COMMAND_BUTTONS: bool = true;
    }
    let source = r#"component App:
  state picked = ""
  action pick(label: string):
    picked = label
  view:
    column:
      button "Clear" press=pick("") height=36
      scroll height=60:
        button "Private title" press=pick("title") height=40
        button "Second" press=pick("second") height=40
      text picked
"#;
    let plan = contract::compile(source).unwrap();
    let mut app = Display::with_calls(plan, Toolbar, (640, 480), 96, || {}).unwrap();
    let buttons = app.targets().watch_buttons();
    app.dispatch(Expose, |f, _| Ok(f)).unwrap();
    assert_eq!(buttons.current().len(), 1);
    assert_eq!(buttons.current()[0].name, "Clear");
    #[cfg(feature = "slider")]
    {
        let source = source.replace(
            "      text picked",
            r#"      input type="range" value=5 aria-label="Level" testId="level""#,
        );
        let mut app = Display::with_calls(
            contract::compile(&source).unwrap(),
            Toolbar,
            (640, 480),
            96,
            || {},
        )
        .unwrap();
        let buttons = app.targets().watch_buttons();
        app.dispatch(Expose, |f, _| Ok(f)).unwrap();
        let node = app.host.find("level").unwrap();
        assert!(app.host.slider_value(node).is_some());
        assert!(buttons.sliders().is_empty());
        assert_eq!(buttons.current().len(), 1);
    }
}

#[test]
fn seeded_drag_offer_needs_a_native_transfer_presenter() {
    let source = r#"component App:
  state active = false
  action hide:
    active = false
  view:
    column:
      if active:
        link href="" draggable=true dataTransfer=DataTransfer(text="Harbor"):
          text "Drag text"
"#;
    let plain = source.replace(
        r#" draggable=true dataTransfer=DataTransfer(text="Harbor")"#,
        "",
    );
    let open = |s| Display::boot(contract::compile(s).unwrap(), (320, 240), 96);
    open(&plain).unwrap();
    let target = plain.replace(
        r#"link href="""#,
        r#"row dropAccept="x-exact/item" drop=hide"#,
    );
    for invalid in [source, &target] {
        assert!(open(invalid).err().unwrap().contains("drag and drop"));
    }
}
