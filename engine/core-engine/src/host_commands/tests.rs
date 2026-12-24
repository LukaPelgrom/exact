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

#[cfg(not(exact_host_appkit))]
mod modal_blur {
    use super::*;
    use crate::failure_tests::{Host, Op};
    #[cfg(exact_native)]
    use exact_engine_api::DialogCommands;

    fn open(action: &str) -> Host {
        let plan = contract::compile(&format!(
            r#"source fetch() -> number:
  url "https://data.example/value"

component App:
  state requested = false
  resource value = fetch() when requested as shape number else empty()
  task ready when current(value):
    after(1, pick)
  action load:
    requested = true
  mutation result as shape number then pick
  action request:
    send result = fetch()
  action pick:
    {action}
  task later mount:
    after(16, pick)
  view:
    column:
      input id="query" aria-label="Query" testId="query"
      button "Open" testId="open" press=pick
      button "Load" testId="load" press=load
      button "Request" testId="request" press=request
      dialog id="pick" testId="pick":
        text "Pick"
"#
        ))
        .unwrap();
        let mut inputs = crate::failure_tests::test_host(Viewport {
            width: 320.,
            height: 640.,
            font: 16.,
        });
        inputs.column = exact_core_plan::StyleColumn::Ios;
        let mut links = exact_core_link::dynamic(inputs.column);
        links.native = Some(&exact_core_plan::native_tables::NativeTables::UIKIT_TEST);
        let mut host = Host {
            engine: CoreEngine::selected(&plan, 1, inputs, links).unwrap(),
            scene: Default::default(),
            last: None,
        };
        #[cfg(exact_native)]
        assert!(host.engine.select_dialog_commands().unwrap());
        host.engine.open("/").unwrap();
        #[cfg(not(exact_native))]
        host.engine
            .session
            .as_mut()
            .unwrap()
            .select_dialog_commands(&links);
        assert!(host.apply(&Op::Present).starts_with("taken"));
        host
    }

    #[cfg(exact_native)]
    fn commands(host: &mut Host) -> Vec<HostCommand> {
        let target = host.node("pick");
        let h = host
            .engine
            .take_revision()
            .unwrap()
            .expect("modal frame")
            .header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        let dialogs = host.engine.acknowledge_dialogs(ack).unwrap();
        assert_eq!(dialogs.len(), 1);
        assert_eq!(dialogs[0].target, target);
        host.engine.take_acknowledged_host_commands(ack)
    }

    #[cfg(not(exact_native))]
    fn commands(host: &mut Host) -> Vec<HostCommand> {
        host.engine.take_host_commands()
    }

    const PICK: &str = "blur()\n    showModal(\"pick\")";

    #[test]
    fn timer() {
        let mut host = open(PICK);
        assert_eq!(host.engine.clock_due(Some(16.)), Some(Verdict::Accepted));
        let target = host.node("pick");
        assert_eq!(commands(&mut host), [BlurBeforeModal(target)]);
    }

    #[test]
    fn reply() {
        for button in ["request", "load"] {
            let mut host = open(PICK);
            host.apply(&Op::Press(button));
            let work = host.engine.take_work();
            assert_eq!(work.len(), 1);
            assert_eq!(
                host.engine.deliver(
                    &work[0].capability,
                    Reply::Response {
                        status: 200,
                        headers: vec![],
                        body: b"1".to_vec(),
                    }
                ),
                Verdict::Accepted
            );
            if button == "load" {
                assert_eq!(host.engine.clock_due(Some(1.)), Some(Verdict::Accepted));
            }
            let target = host.node("pick");
            assert_eq!(commands(&mut host), [BlurBeforeModal(target)]);
        }
    }

    #[test]
    fn press_pairs_only_the_last_blur_before_the_modal() {
        let mut host = open("blur()\n    blur()\n    showModal(\"pick\")\n    blur()");
        host.apply(&Op::Press("open"));
        let target = host.node("pick");
        assert_eq!(commands(&mut host), [Blur, BlurBeforeModal(target), Blur]);
    }

    #[test]
    fn window_focus_and_selection_do_not_refocus_a_blurred_editor() {
        for call in ["focus()", r#"setSelectionRange("query", 0, 1)"#] {
            let mut host = open(&format!("blur()\n    {call}\n    showModal(\"pick\")"));
            host.apply(&Op::Press("open"));
            let target = host.node("pick");
            let result = commands(&mut host);
            assert_eq!(result[0], BlurBeforeModal(target), "{call}: {result:?}");
        }
    }

    #[test]
    fn intervening_editor_command() {
        for call in [
            r#"focus("query")"#,
            r#"selectText("query")"#,
            r#"setRangeText("query", "x")"#,
        ] {
            let mut host = open(&format!("blur()\n    {call}\n    showModal(\"pick\")"));
            host.apply(&Op::Press("open"));
            let result = commands(&mut host);
            assert_eq!(result[0], Blur, "{call}: {result:?}");
            assert_eq!(result.len(), 2);
        }
    }
}
