use super::*;

#[test]
fn seeded_image_result_must_match_the_mounted_source() {
    let plan = contract::compile(
        r#"component App:
  state status = "waiting"
  action loaded:
    status = "ready"
  action failed(reason: string):
    status = reason
  view:
    column:
      image "assets/current.png" width=40 height=20 load=loaded error=failed
      text status testId="status"
"#,
    )
    .unwrap();
    let mut host: Host = Host::boot_product(
        plan,
        "/",
        (),
        (),
        (360, 240),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let row = host.engine.image_and_vector_rows().unwrap().0.remove(0);
    assert!(row.observes_result);
    let generation = host.engine.node_generation(row.node).unwrap();
    let mut stale = row.clone();
    stale.source = "assets/old.png".into();
    host.engine
        .terminal_image_result(&stale, generation, true)
        .unwrap();
    host.engine
        .terminal_image_result(&row, generation.wrapping_add(1), false)
        .unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("waiting"));
    host.engine
        .terminal_image_result(&row, generation, false)
        .unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("error"));
}

// A field posts its whole value on each edit, even before the next frame.
#[test]
fn edits_keep_only_the_last_turn_while_a_frame_waits() {
    use exact_engine_api::Engine;
    let source = r#"component App
  state name = ""
  action rename(v: string)
    name = v
  view
    column
      input value=name input=rename testId="name" aria-label="Name"
      text name testId="shown"
"#;
    let mut host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (250, 200)).unwrap();
    host.frame().unwrap();
    let field = host.find("name").unwrap();
    for text in ["A", "A🦊", "A🦊B", "A🦊"] {
        let before = host.engine.next_turn_index();
        host.enter(field, text.into()).unwrap();
        assert!(host.engine.next_turn_index() > before);
        assert_eq!(host.engine.turns(0).len(), 1);
        assert_eq!(host.field_text(field), text);
    }
    assert_eq!(host.text("shown").as_deref(), Some("A"));
    host.frame().unwrap();
    assert_eq!(host.text("shown").as_deref(), Some("A🦊"));
}

#[test]
fn split_hidden_column_does_not_paint_or_take_clicks_in_the_hinge() {
    let source = r##"routes nav:
  home "/" split Left width=240:
    middle "/mid" split Mid width=300:
      right "/mid/right" Right
component App:
  view:
    main width="100%" height="100%":
      outlet
component Left:
  action open:
    nav = push(nav, "/mid")
  view:
    column position="absolute" inset=0 background-color="#aa2200":
      scroll width="100%" height=120:
        button "Left" testId="left" press=open width="100%" height=44
        text "More" height=240
component Mid:
  view:
    column position="absolute" inset=0 background-color="#003399"
component Right:
  view:
    column position="absolute" inset=0 background-color="#00aa00"
"##;
    let plan = contract::compile(source).unwrap();
    let mut host = Host::boot(plan, "/mid/right", (), (), (1024, 200)).unwrap();
    host.frame().unwrap();
    host.engine.set_fold_geometry(true, 480, 32);
    host.settle().unwrap();
    let frame = host.frame().unwrap();
    assert_eq!(frame.pixel(500, 150), Some(0xffffffff));
    assert_eq!(frame.pixel(479, 150), Some(0xff003399));
    assert_eq!(frame.pixel(512, 150), Some(0xff00aa00));
    host.pointer_down(500., 20.).unwrap();
    assert_eq!(host.focus(), None);
    host.pointer_up(500., 20.).unwrap();
    host.frame().unwrap();
    assert_eq!(host.url(), "/mid/right");

    let left = host.find("left").unwrap();
    host.stroke("Tab", Default::default(), false).unwrap();
    host.frame().unwrap();
    assert_eq!(host.focus(), None);
    assert!(!host.snapshot().reading_order().contains(&left));
    assert!(host.presented().unwrap().scrollers.is_empty());
    host.wheel(500., 80., 30.).unwrap();
    host.frame().unwrap();

    host.engine.set_fold_geometry(false, 0, 0);
    host.settle().unwrap();
    assert_eq!(host.frame().unwrap().pixel(100, 150), Some(0xffaa2200));
    assert_eq!(host.presented().unwrap().scrollers[0].offset, 0.);
    assert!(host.snapshot().reading_order().contains(&left));
    host.stroke("Tab", Default::default(), false).unwrap();
    assert_eq!(host.focus(), Some(left));

    // Removing the hinge and collapsing in one frame leaves the detail on top.
    host.engine.set_fold_geometry(true, 480, 32);
    host.settle().unwrap();
    host.frame().unwrap();
    host.engine.set_fold_geometry(false, 0, 0);
    host.resize((599, 200)).unwrap();
    assert_eq!(host.frame().unwrap().pixel(100, 150), Some(0xff00aa00));
    assert!(host.snapshot().inert(left));
}

#[cfg(feature = "list-seek")]
#[test]
fn seeded_measured_seek_retires_when_the_reader_moves() {
    let plan = contract::compile(
        r#"component Feed:
  view:
    column:
      button "Exit" id="exit" height=32
      list id="feed" virtualized=true estimated-item-height=40 width=200 height=120:
        for row in [1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20] key=`item-${row}`:
          button `Row ${row}` id=`item-${row}` height=40
"#,
    )
    .unwrap();
    let mut host = Host::boot(plan, "/", (), (), (240, 240)).unwrap();
    host.frame().unwrap();
    let feed = host.find("feed").unwrap();
    let args = [
        Value::str("feed"),
        Value::str("item-18"),
        Value::str("start"),
        Value::Option(None),
        Value::Option(None),
        Value::Option(None),
        Value::Number(0.),
    ];
    let mut nearby = args.clone();
    nearby[1] = Value::str("item-2");
    let row = host.find("item-2").unwrap();
    let (lo, hi) = host.scroll_quiet_interval(feed).unwrap();
    assert!((lo..hi).contains(&40.));
    host.command("scrollIntoView", &nearby);
    host.command("focus", &nearby[1..2]);
    host.apply_aims();
    assert_eq!(host.offset(feed), 40.);
    assert_eq!(host.focus(), Some(row));
    assert!(host.aimed.is_empty());
    host.set_focus(None);

    let reveal = |host: &mut Host, id: &str| {
        assert!(host.find("item-18").is_none());
        host.command("scrollIntoView", &args);
        host.command("focus", &[Value::str(id)]);
        host.apply_aims();
    };
    reveal(&mut host, "item-18");
    assert_eq!(host.offset(feed), 680.);
    assert_eq!(host.aimed.len(), 1);
    host.user_scroll(feed, 120., 680.);
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.offset(feed), 120.);
    assert!(host.aimed.is_empty());
    assert!(host.focus().is_none());

    let exit = host.find("exit").unwrap();
    for (id, other_focus) in [("item-19", None), ("item-18", Some(exit))] {
        reveal(&mut host, id);
        host.set_focus(other_focus);
        host.settle().unwrap();
        host.frame().unwrap();
        assert!(host.find(id).is_some());
        assert_eq!(host.focus(), other_focus);
        host.user_scroll(feed, 0., 680.);
        host.settle().unwrap();
        host.frame().unwrap();
    }
    reveal(&mut host, "item-18");
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.focus(), Some(host.find("item-18").unwrap()));
    assert!(host.aimed.is_empty());
}
