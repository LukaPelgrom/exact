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
