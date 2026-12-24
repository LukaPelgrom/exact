use super::{command_refusal, emit, emit_drain, uses_share, CapturedInputs, Commands};
use exact_core_plan::AdmissionHost;
use exact_plan::Plan;
use std::path::PathBuf;

fn assert_sources(sources: &[PathBuf], expected: &[&str]) {
    assert_eq!(sources.len(), expected.len(), "{sources:?}");
    for name in expected {
        assert!(sources.iter().any(|p| p.ends_with(name)), "{sources:?}");
    }
}

fn check_editor(plan: &Plan, key: &str, files: &[&str]) {
    exact_core_link::admit_ios(plan, false).unwrap();
    assert!(exact_core_link::plan_uses_field_commands(plan));
    assert!(exact_core_link::plan_uses_host_commands(plan));
    assert_eq!(command_refusal(plan, false, false), None);
    for (canvas, origin) in [(true, false), (false, true)] {
        assert_eq!(command_refusal(plan, canvas, origin).unwrap().0, key);
    }
    for host in [
        AdmissionHost::AppKit,
        AdmissionHost::UIKit,
        AdmissionHost::Portable,
        AdmissionHost::AndroidCanvas,
    ] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, plan, |_, _| {})
            .unwrap();
        assert_eq!(
            report.missing.contains_key(key),
            !matches!(host, AdmissionHost::AppKit | AdmissionHost::UIKit),
            "{:?}",
            report.missing
        );
    }
    assert_sources(&command_sources(plan), files);
}

fn command_sources(plan: &Plan) -> Vec<PathBuf> {
    let commands = super::select(plan, false, false, false).unwrap();
    assert!(commands.field && commands.field_drain);
    let mut sources = Vec::new();
    commands.link_modal_blur(
        exact_core_plan::dialog_commands_required(plan),
        &mut sources,
    );
    emit(
        None,
        commands,
        &mut sources,
        &mut String::new(),
        &mut String::new(),
    );
    sources
}

#[test]
fn seeded_capture_keys_select_editor_commands_in_order() {
    let plan = contract::compile(
        r#"component App:
  state text = "Draft"
  action edit(value: string):
    text = value
  action find(key: string):
    if key=="f":
      selectText("query")
      setRangeText("query", "New")
      setSelectionRange("query", 1, 2)
  view:
    column keycapture=find:
      input id="query" aria-label="Search" value=text input=edit
"#,
    )
    .unwrap();
    assert!(crate::selection::window_keys(&plan));
    let plain = contract::compile("component App:\n  view:\n    text \"Ready\"\n").unwrap();
    let expected = [
        "apple/selection/TextReplacement.swift",
        "apple/swift/ReplaceText.swift",
        "apple/swift/SelectEditorText.swift",
        "apple/swift/FieldRangeUIKit.swift",
    ];
    assert_eq!(
        command_sources(&plan),
        expected.map(|file| crate::root().join(file))
    );
    for plan in [&plan, &plain] {
        let commands = super::select(plan, false, false, true).unwrap();
        assert!(commands.field && commands.field_drain);
        assert_eq!(commands.editor_sources, expected);
        let mut sources = Vec::new();
        assert!(!commands.link_modal_blur(false, &mut sources));
        assert!(sources.is_empty());
        assert!(commands.link_modal_blur(true, &mut sources));
        assert_sources(&sources, &["ModalBlur.swift"]);
    }
    let plain = super::select(&plain, false, false, false).unwrap();
    assert!(!plain.field && !plain.field_drain && plain.editor_sources.is_empty());
}

#[test]
fn seeded_editor_commands_need_a_field_even_when_a_button_sends_them() {
    for (command, key) in [
        (r#"selectText("query")"#, "command.selectText"),
        (r#"setRangeText("query", "New")"#, "command.setRangeText"),
        (
            r#"setSelectionRange("query", 1, 2)"#,
            "command.setSelectionRange",
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  action find:\n    {command}\n  view:\n    button \"Find\" press=find\n"
        ))
        .unwrap();
        let errors = crate::admit::admit_ios_plan(&plan, &crate::root(), false).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|error| error.key.as_deref() == Some(key) && error.message.contains("field")),
            "{errors:?}"
        );
    }
}

#[test]
fn selecting_an_editor_requires_the_captured_uikit_session() {
    let plan = contract::compile(
        r#"component App:
  action find:
    selectText("query")
  view:
    column:
      input id="query" value="Soup" aria-label="Search"
      button press=find:
        text "Find"
"#,
    )
    .unwrap();
    check_editor(&plan, "command.selectText", &["SelectEditorText.swift"]);
}

#[test]
fn range_text_selects_the_apple_editor_and_ordered_drain_only_on_apple() {
    for arguments in [
        r#""note", "a""#,
        r#""note", "b", 1, 3"#,
        r#""note", "", 0, 2, "end""#,
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state draft = "text"
  action edit(value: string):
    draft = value
  action replace:
    setRangeText({arguments})
  view:
    column:
      textarea id="note" aria-label="Note" value=draft input=edit
      button "Replace" press=replace
"#
        ))
        .unwrap();
        check_editor(
            &plan,
            "command.setRangeText",
            &["TextReplacement.swift", "ReplaceText.swift"],
        );
    }
}

fn selection_source(direction: &str) -> String {
    format!(
        r#"component App:
  action move:
    setSelectionRange("query", 1, 3{direction})
  view:
    column:
      textarea id="query" value="Blue" aria-label="Colors"
      button press=move:
        text "Move"
"#
    )
}

#[test]
fn resident_editors_refuse_direction_before_stamping() {
    let app = tempfile::tempdir().unwrap();
    std::fs::copy(
        crate::root().join("apps/hello/app.json"),
        app.path().join("app.json"),
    )
    .unwrap();
    let preflight = |direction| {
        std::fs::write(app.path().join("app.contract"), selection_source(direction)).unwrap();
        super::super::resident::Resident::preflight("range", app.path())
    };
    preflight("").unwrap();
    let error = preflight(r#", "backward""#).unwrap_err().to_string();
    assert!(error.contains("setSelectionRange"), "{error}");
}

#[test]
fn uikit_accepts_only_the_undirected_range() {
    let simple = contract::compile(&selection_source("")).unwrap();
    let backward = contract::compile(&selection_source(r#", "backward""#)).unwrap();
    for host in [AdmissionHost::UIKit, AdmissionHost::AppKit] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, &backward, |_, _| {})
            .unwrap();
        assert_eq!(
            report
                .missing
                .contains_key("command.setSelectionRange.direction"),
            host == AdmissionHost::UIKit
        );
        assert!(!report.missing.contains_key("command.setSelectionRange"));
    }
    check_editor(
        &simple,
        "command.setSelectionRange",
        &["FieldRangeUIKit.swift"],
    );
}

#[test]
fn a_share_without_a_field_selects_one_acknowledged_command_drain() {
    let plan = contract::compile(
        r#"component App:
  action send:
    share(text="Hello")
  task ready mount:
    after(100, send)
  view:
    text "Share"
"#,
    )
    .unwrap();
    assert!(uses_share(&plan));
    let inputs = CapturedInputs::for_plan(&plan, true, false, false, false).unwrap();
    assert!(inputs.shown);
    for (field_drain, companion) in [(true, true), (false, true), (true, false), (false, false)] {
        let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
        if field_drain {
            emit_drain(
                Some(inputs),
                companion,
                &mut sources,
                &mut header,
                &mut registry,
            );
        }
        emit(
            Some(inputs),
            Commands {
                companion,
                field_drain,
                share: true,
                reveal: true,
                scheme: true,
                open_url: true,
                ..Default::default()
            },
            &mut sources,
            &mut header,
            &mut registry,
        );
        assert_sources(
            &sources,
            &[
                "FieldCommands.swift",
                "ShareRequest.swift",
                "Share.swift",
                "Reveal.swift",
                "OpenURL.swift",
            ],
        );
        for name in ["take_host_commands", "acknowledge_host_commands"] {
            assert_eq!(header.matches(name).count(), 1);
            assert_eq!(registry.matches(name).count(), 1);
        }
        let receipt = if companion {
            "exact_images_clock_shown_acknowledge_host_commands"
        } else {
            "exact_clock_shown_acknowledge_host_commands"
        };
        for output in [&header, &registry] {
            assert!(output.contains("exact_clock_shown_take_host_commands"));
            assert!(output.contains(receipt));
        }
        assert_eq!(registry.matches("func applyWindowScheme(").count(), 1);
    }
}

#[test]
fn a_reveal_without_fields_or_sharing_selects_the_session_drain() {
    let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
    emit(
        None,
        Commands {
            reveal: true,
            ..Default::default()
        },
        &mut sources,
        &mut header,
        &mut registry,
    );
    assert!(!registry.contains("applyWindowScheme"));
    assert_sources(&sources, &["Reveal.swift", "FieldCommands.swift"]);
    assert!(header.contains("exact_session_take_host_commands"));
    assert!(registry.contains("exact_session_acknowledge_host_commands"));
}

#[test]
fn modal_blur_checks_command_order_inside_an_action() {
    for (body, selected) in [
        ("blur()", false),
        ("focus(\"query\")\n    showModal(\"pick\")", false),
        ("showModal(\"pick\")\n    blur()", false),
        ("blur()\n  action other:\n    showModal(\"pick\")", false),
        ("blur()\n    showModal(\"pick\")", true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  action open:
    {body}
  view:
    column:
      input id="query" aria-label="Query"
      button "Open" press=open
      dialog id="pick":
        text "Pick"
"#
        ))
        .unwrap();
        let sources = command_sources(&plan);
        let origin = super::select(&plan, false, true, false).unwrap();
        assert!(!origin.link_modal_blur(true, &mut Vec::new()));
        assert_eq!(
            sources.iter().any(|p| p.ends_with("swift/ModalBlur.swift")),
            selected,
            "{body}"
        );
    }
}

#[test]
fn modal_blur_across_action_props() {
    let plan = contract::compile(include_str!("../../tests/fields/focus.contract")).unwrap();
    assert!(plan.actions.iter().any(|action| {
        exact_plan::bytecode::instructions_of(plan.code_at(action.body))
            .flatten()
            .filter(|step| step.op == exact_plan::Opcode::CallActionProp)
            .count()
            == 2
    }));
    assert!(command_sources(&plan)
        .iter()
        .any(|p| p.ends_with("ModalBlur.swift")));
}
