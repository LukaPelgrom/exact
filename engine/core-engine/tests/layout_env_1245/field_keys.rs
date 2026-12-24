use super::*;

#[test]
fn multiline_fields_offer_a_newline_unless_the_author_selects_another_key() {
    let plan = compile(
        r#"component App
  view
    column
      input aria-label="Title" testId="title"
      textarea aria-label="Body" testId="body"
      textarea aria-label="Message" enterkeyhint="send" testId="message"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
    engine.open("/").unwrap();
    let revision = engine.take_revision().unwrap().unwrap();
    for (id, key) in [("title", "done"), ("body", "enter"), ("message", "send")] {
        let node = node_id(&mut engine, id);
        let row = revision.fields.iter().find(|row| row.node == node).unwrap();
        assert_eq!(
            row.returnkey,
            exact_scene::field_returnkey(key).unwrap(),
            "{id}"
        );
    }
}

#[test]
fn header_search_carries_keyboard_overrides_and_the_resolved_sticky_edge() {
    let source = r#"
routes nav:
  home "/"
component App:
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Library"
            input type="search" PLACEHOLDER aria-label="Find" testId="find"
          text "Results"
"#;
    for (attrs, flags) in [
        ("", 0),
        (r#"position="sticky" top=0"#, 256),
        (r#"position="sticky" top=0 margin-top=8"#, 256),
        (r#"position="sticky" top=0 margin-bottom=8"#, 256),
        (r#"position="sticky" top=0 margin=8"#, 256),
        (r#"position="sticky" top=0 left=0"#, 256),
        (r#"position="sticky" top=0 right=0"#, 256),
        (r#"position="sticky" inset=0"#, 256),
        (r#"position="sticky" top="0%""#, 256),
        (r#"position="sticky" top="0rem""#, 256),
        (r#"position="sticky" top="0em""#, 256),
        (r#"position="sticky" top="calc(0px + 0%)""#, 256),
        (r#"position="sticky" top="1%""#, 0),
        (r#"position="sticky" top="1rem""#, 0),
        (r#"position="sticky""#, 0),
        (r#"position="sticky" top=12"#, 0),
        (r#"position="static" top=0"#, 0),
        (r#"inputmode="search""#, 8),
        (r#"autocorrect="on""#, 16),
        (r#"autocorrect="off" inputmode="text""#, 24),
    ] {
        let plan = compile(&source.replace("PLACEHOLDER", attrs));
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
        engine.open("/").unwrap();
        let revision = engine.take_revision().unwrap().unwrap();
        let id = node_id(&mut engine, "find");
        let item = revision
            .chrome_items
            .iter()
            .find(|row| row.node == id)
            .unwrap();
        assert_eq!(item.flags, flags, "{attrs}");
        let hints = revision.fields.iter().find(|row| row.node == id).unwrap();
        assert_eq!(
            hints.returnkey,
            exact_scene::field_returnkey("search").unwrap()
        );
    }
}

#[test]
fn header_search_updates_the_same_field_through_style_and_structure_changes() {
    let source = r#"
routes nav:
  home "/"
component App:
  state pinned = false
  state shifted = false
  action pin:
    pinned = !pinned
  action shift:
    shifted = !shifted
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Library"
            input type="search" position=(pinned ? "sticky" : "static") top=(shifted ? 12 : 0) margin=8 aria-label="Find" testId="find"
          button "Pin" press=pin testId="pin"
          button "Shift" press=shift testId="shift"
          if CONDITION:
            text "Results"
"#;
    // Each action changes the field alone in one run and also adds or removes a row in the other.
    for condition in ["pinned", "shifted"] {
        let plan = compile(&source.replace("CONDITION", condition));
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let field = node_id(&mut engine, "find");
        for (action, pinned) in [
            ("pin", true),
            ("shift", false),
            ("shift", true),
            ("pin", false),
        ] {
            let node = node_id(&mut engine, action);
            assert_eq!(
                engine.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            let item = &scene.row::<exact_scene::ChromeItem>(field).unwrap().0;
            assert_eq!(
                item.flags & 256 != 0,
                pinned,
                "{action} with if {condition}"
            );
        }
    }
}
