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
