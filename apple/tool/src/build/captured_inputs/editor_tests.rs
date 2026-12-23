use super::*;

fn links(entries: FieldEntries) -> (Vec<PathBuf>, String, String) {
    let (mut sources, mut header, mut swift) = (Vec::new(), String::new(), String::new());
    emit_field_entries(&mut sources, &mut header, &mut swift, entries);
    (sources, header, swift)
}

#[test]
fn only_a_submit_pad_with_a_possible_next_hint_needs_the_title() {
    let numeric = r#"inputmode="numeric""#;
    let next = r#"enterkeyhint="next" submit=advance"#;
    let decimal = r#"inputmode="decimal""#;
    let changing_hint = r#"enterkeyhint=(last ? "done" : "next") submit=advance"#;
    let changing_code = r#"autocomplete=(last ? "off" : "one-time-code")"#;
    let qualified_code = r#"autocomplete="section-pin ONE-TIME-CODE webauthn""#;
    for (field, hints, autocomplete, expected) in [
        (numeric, next, "", true),
        (decimal, changing_hint, "", true),
        (r#"type="number""#, next, "", true),
        (numeric, r#"enterkeyhint="done" submit=advance"#, "", false),
        (numeric, r#"enterkeyhint="next""#, "", false),
        ("", next, "", false),
        (numeric, next, r#"autocomplete="one-time-code""#, false),
        (decimal, next, qualified_code, false),
        (numeric, next, changing_code, true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state last = false
  action advance:
    last = true
  view:
    column:
      input aria-label="Quantity" {field} {hints} {autocomplete}
      input aria-label="Total" inputmode="decimal" submit=advance
"#
        ))
        .unwrap();
        let selected = crate::selection::next_on_pad(&plan);
        assert_eq!(selected, expected, "{field} {hints} {autocomplete}");
    }
}

#[test]
fn uikit_focus_commands_bind_only_the_core_turn_and_revision_drains() {
    for (action, attribute, expected) in [
        ("focus(\"search\")", "", true),
        ("selectText(\"search\")", "", true),
        ("setSelectionRange(\"search\", 1, 3)", "", true),
        ("blur()", "", true),
        ("setScheme(\"dark\")", "", false),
        ("saved = \"done\"", "", false),
        ("saved = \"done\"", "autofocus=true", false),
        ("blur()", "autofocus=true", true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state saved = \"\"\n  action edit\n    {action}\n  view\n    column\n      input id=\"search\" value=saved aria-label=\"Editor\" {attribute}\n      button press=edit\n        text \"Go\"\n"
        )).unwrap();
        let (sources, header, swift) = links(FieldEntries {
            selected: CapturedInputs::for_plan(&plan, false, false, false, false),
            companion: true,
            commands: exact_core_link::plan_uses_field_commands(&plan),
            autofocus: crate::selection::autofocus(&plan),
            shown: true,
            ..Default::default()
        });
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldAutofocus.swift")),
            !attribute.is_empty()
        );
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldFocus.swift")),
            expected || !attribute.is_empty()
        );
        for symbol in [
            "exact_clock_shown_take_host_commands",
            "exact_images_clock_shown_acknowledge_host_commands",
        ] {
            assert_eq!(header.contains(symbol), expected, "{action}: {header}");
            assert_eq!(swift.contains(symbol), expected, "{action}: {swift}");
        }
        assert_eq!(
            sources.iter().any(|p| p.ends_with("FieldCommands.swift")),
            expected
        );
    }
}

#[test]
fn secure_edits_and_submit_share_the_post_prefix() {
    for (canvas, companion, prefix) in [
        (false, false, "exact_clock_shown_"),
        (false, true, "exact_images_clock_shown_"),
        (true, false, "exact_canvas_post_"),
    ] {
        let (_, header, swift) = links(FieldEntries {
            canvas,
            companion,
            selected: Some(CapturedInputs {
                clock: true,
                shown: true,
            }),
            shown: true,
            submit: true,
            secure: true,
            ..Default::default()
        });
        for symbol in ["text_with_capture", "submit"] {
            let name = format!("{prefix}{symbol}");
            assert!(header.contains(&format!("bool {name}(")), "{name}");
            assert!(swift.contains(&name), "{name}");
        }
    }
}

#[test]
fn secure_field_text_links_follow_the_compiled_type() {
    for (kind, secure) in [
        ("\"text\"", false),
        ("\"password\"", true),
        ("(revealed ? \"text\" : \"password\")", true),
    ] {
        for (content, symbol) in [
            ("", "exact_clock_shown_text_with_capture"),
            (
                "      image \"symbol:star\"\n",
                "exact_images_clock_shown_text_with_capture",
            ),
        ] {
            let plan = contract::compile(&format!(
                "component App\n  state revealed = false\n  state saved = \"\"\n  action save(value: string)\n    saved = value\n  view\n    column\n      input type={kind} value=saved change=save aria-label=\"Editor\"\n{content}"
            ))
            .unwrap();
            let (_, header, swift) = links(FieldEntries {
                selected: CapturedInputs::for_plan(&plan, false, false, false, false),
                companion: crate::selection::native(&plan, "Image"),
                secure: crate::selection::secure_field_text(&plan),
                shown: true,
                ..Default::default()
            });
            assert_eq!(header.contains(symbol), secure, "{kind}: {header}");
            assert_eq!(swift.contains(symbol), secure, "{kind}: {swift}");
        }
    }
    let plan = contract::compile(
        "component App\n  view\n    text \"exact_clock_shown_text_with_capture\"\n",
    )
    .unwrap();
    assert!(!crate::selection::secure_field_text(&plan));
}

#[test]
fn canvas_capture_requires_the_secure_field_and_shown_text() {
    for (secure, shown) in [(false, false), (true, false), (false, true), (true, true)] {
        let (_, header, swift) = links(FieldEntries {
            canvas: true,
            secure,
            shown,
            ..Default::default()
        });
        let symbol = "exact_canvas_post_text_with_capture";
        assert_eq!(header.contains(symbol), secure && shown);
        assert_eq!(swift.contains(symbol), secure && shown);
        assert_eq!(swift.contains("func postFieldText"), shown);
        assert_eq!(swift.contains("var isSecure = false"), secure && shown);
        assert_eq!(
            swift.contains("var capture = FieldCapture()"),
            secure && shown
        );
    }
}

#[test]
fn date_picker_in_a_scroll_without_handlers_needs_shown_input() {
    let plan = contract::compile(
        "component App:\n  view:\n    scroll height=120:\n      input type=\"date\" aria-label=\"Due\"\n",
    )
    .unwrap();
    let scroll = crate::selection::native(&plan, "Scroll");
    assert!(scroll && plan.handlers.is_empty());
    let captured = CapturedInputs::for_plan(&plan, false, scroll, false, false).unwrap();
    assert!(captured.shown);
}
