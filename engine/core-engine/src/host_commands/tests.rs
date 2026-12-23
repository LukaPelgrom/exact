use super::*;

#[test]
fn page_zoom_bounds_and_menu_steps_preserve_custom_factors() {
    for (value, expected) in [
        (f64::MIN_POSITIVE, 0.25),
        (0.75, 0.75),
        (1.0, 1.0),
        (1.25, 1.25),
        (1. + 9e-10, 1.),
        (1. - 2e-9, 1. - 2e-9),
        (1.15 - 1e-12, 1.15),
        (f64::MAX, 5.0),
    ] {
        assert_eq!(f64::from_bits(page_zoom(value)), expected);
    }
    for invalid in [0., -1., f64::INFINITY, f64::NAN] {
        assert!(f64::from_bits(page_zoom(invalid)).is_nan());
    }
}

#[test]
fn only_sharing_requires_a_unique_command_target() {
    use crate::failure_tests::{Host, Op};
    let plan = contract::compile(
        r#"component App
  view
    column
      button id="shared" testId="first"
        text "First"
      button id="shared" testId="second"
        text "Second"
      image "symbol:star" id="anchor" testId="anchor"
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.apply(&Op::Open("/"));
    host.apply(&Op::Present);
    let position = RevealPosition::Align {
        block: 0,
        inline: 0,
        smooth: false,
    };
    let first = host.node("first");
    let anchor = host.node("anchor");
    let share = |id: &str| {
        HostCommand::Share(Some(Box::new(ShareRequest {
            origin: None,
            title: String::new(),
            text: "item".into(),
            url: None,
            pictures: vec![id.into()],
        })))
    };
    host.engine.window.pending_host_commands.extend([
        HostCommand::Focus("shared".into()),
        Reveal(RevealTarget::Element("shared".into()), position),
        share("shared"),
        share("anchor"),
    ]);
    let commands = host.engine.take_host_commands();
    assert_eq!(commands.len(), 4);
    assert_eq!(commands[0], HostCommand::Focus(first));
    assert_eq!(commands[1], Reveal(first, position));
    assert_eq!(commands[2], HostCommand::Share(None));
    assert!(matches!(&commands[3], HostCommand::Share(Some(item)) if item.pictures == [anchor]));
}

#[test]
fn seeded_text_export_checks_the_overload_name_and_utf8_byte_limit() {
    let export = |name: &str, body: &str| {
        text_export(&[
            Value::str("copy"),
            Value::Option(None),
            Value::str(name),
            Value::str(body),
        ])
    };
    let full = "🍵".repeat(16 * 1024);
    for name in ["Tea.tsv", "Read.md", "Tea.TXT", "茶.json"] {
        let result = export(name, &full).unwrap();
        assert_eq!(result.0, name);
        assert_eq!(result.1.as_bytes(), full.as_bytes());
    }
    for bad in [
        "dir/name.txt",
        "app:/a.md",
        ".tsv",
        "a\0.txt",
        "a.pdf",
        "file",
        "a\\b.md",
        "playlist.m3u8",
    ] {
        assert!(export(bad, "x").is_none(), "{bad:?}");
    }
    assert!(export("Tea.txt", "").is_some());
    assert!(export("Tea.txt", "x\0y").is_none());
    assert!(export("Tea.txt", &(full + "!")).is_none());
    assert!(text_export(&[
        Value::str("copy"),
        Value::str("app:/a.md"),
        Value::str("a.md"),
        Value::str("data")
    ])
    .is_none());
}
