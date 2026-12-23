use super::*;

fn emit(clock: bool, selection: LinkSelection) -> (String, String) {
    let (mut header, mut swift) = (String::new(), String::new());
    CapturedInputs { clock, shown: true }.emit(&mut header, &mut swift, selection);
    (header, swift)
}

fn drive_links((header, swift): &(String, String)) -> (bool, bool) {
    (
        header.lines().any(|line| line.contains("_drive(")),
        swift
            .lines()
            .any(|line| line.starts_with("let exact_session_drive = ")),
    )
}

#[test]
fn viewport_updates_follow_the_publisher_that_queued_the_press() {
    for (companion, prefix) in [
        (true, "exact_images_clock_shown_"),
        (false, "exact_clock_shown_"),
    ] {
        let (header, swift) = emit(
            true,
            LinkSelection {
                native: true,
                navigation: true,
                companion,
                ..Default::default()
            },
        );
        for entry in [
            "press",
            "update_owner",
            "update_owner_with_keyboard",
            "update_controller",
            "update_controller_regions",
            "update_controller_chain",
            "update_controller_native",
            "resize_with_insets",
            "resize_with_sample",
            "resize_placed",
            "resize_placed_chain",
            "resize_native",
            "keyboard_settled",
        ] {
            assert!(header.contains(&format!(" {prefix}{entry}(")), "{entry}");
            assert!(
                swift.contains(&format!("let exact_session_{entry} = {prefix}{entry}\n")),
                "{entry}"
            );
        }
        assert!(
            swift.contains("let exact_session_viewport_cover = exact_clock_shown_viewport_cover\n")
        );
    }
}

#[test]
fn image_take_selects_paired_only_when_reports_selected() {
    for (reports, accessible, expected) in [
        (false, false, "exact_images_clock_shown_take"),
        (false, true, "exact_images_clock_shown_take_accessible"),
        (true, false, "exact_images_clock_shown_take_paired"),
        (
            true,
            true,
            "exact_images_clock_shown_take_accessible_paired",
        ),
    ] {
        let (_, swift) = emit(
            true,
            LinkSelection {
                reports,
                companion: true,
                accessible,
                ..Default::default()
            },
        );
        assert!(
            swift.contains(&format!("let exact_session_take = {expected}\n")),
            "reports={reports} accessible={accessible}: {swift}"
        );
    }
}

#[test]
fn captured_products_select_turn_record_inspection_only_outside_device_release() {
    for clock in [false, true] {
        for companion in [false, true] {
            for (simulator, development) in [(false, false), (true, false), (false, true)] {
                let selected = emit(
                    clock,
                    LinkSelection {
                        native: true,
                        reports: companion,
                        development,
                        inspect: simulator,
                        companion,
                        accessible: companion,
                        ..Default::default()
                    },
                );
                let (header, swift) = &selected;
                assert!(header.contains("_open(") && swift.contains("let exact_session_open = "));
                assert_eq!(header.contains("_deadline("), clock);
                assert_eq!(swift.contains("let exact_images_sizes = "), companion);
                let wanted = simulator || development;
                assert_eq!(swift.contains("let exact_session_keep_turns = "), wanted);
                assert_eq!(
                    drive_links(&selected),
                    (wanted, wanted),
                    "drive declaration and Swift binding: clock={clock}, companion={companion}, simulator={simulator}, development={development}"
                );
            }
        }
    }
}

#[test]
fn canvas_clock_links_do_not_emit_a_turn_record_reader() {
    use super::super::canvas::{self, Configuration};

    for clock in [false, true] {
        let canvas = Configuration {
            clock,
            ..Default::default()
        };
        let mut header = canvas::header();
        let mut swift = String::new();
        canvas.emit_clock(&mut header, &mut swift);
        assert!(header.contains("#define ExactCanvas"));
        assert_eq!(header.contains("exact_canvas_deadline("), clock);
        assert_eq!(swift.contains("let exact_session_deadline = "), clock);
        assert_eq!(drive_links(&(header, swift)), (false, false));
    }
}

#[test]
fn captured_dialog_links_measure_only_sheets_and_named_panels_without_navigation() {
    let plan = |role: &str| {
        contract::compile(&format!(
            r#"component App:
  view:
    dialog id="sample" {role}:
      text "Content"
      button "Close" commandfor="sample" command="close"
"#
        ))
        .unwrap()
    };
    let links = |plan: &exact_plan::Plan| {
        emit(
            true,
            LinkSelection {
                native: true,
                dialog_owner: crate::selection::dialog_sheet(plan)
                    || exact_apple_stamp::popovers::has_panel(plan),
                ..Default::default()
            },
        )
        .1
    };
    let sheet = links(&plan(""));
    assert!(sheet.contains("exact_session_update_controller ="));
    assert!(sheet.contains("exact_session_update_owner ="));
    assert!(!sheet.contains("exact_session_set_modal_bounds"));
    assert!(!links(&plan("role=\"alertdialog\"")).contains("exact_session_update_owner"));
    let panel = |role: &str| {
        contract::compile(&format!(
            r#"component App:
  view:
    column:
      button "Open" popovertarget="details"
      column id="details" popover="auto" {role}:
        button "Done" role="menuitem" popovertarget="details" popovertargetaction="hide"
"#
        ))
        .unwrap()
    };
    let adaptive = panel("navigationDetent=\"medium large\"");
    assert!(crate::selection::alerts(&adaptive));
    assert!(!crate::selection::dialog_sheet(&adaptive));
    assert_eq!(links(&adaptive), sheet);
    assert_eq!(links(&panel("")), sheet);
    assert!(!links(&panel("role=\"menu\"")).contains("exact_session_update_owner"));
}

#[test]
fn captured_navigation_products_link_window_and_in_app_abi_only_when_selected() {
    let links = |navigation, styled, live_routes| {
        emit(
            true,
            LinkSelection {
                native: true,
                navigation,
                live_routes,
                core_in_app: navigation,
                styled,
                ..Default::default()
            },
        )
    };
    let (plain_h, plain_s) = links(false, false, false);
    assert!(!plain_h.contains("take_window_intent"));
    assert!(!plain_h.contains("update_owner"));
    assert!(!plain_s.contains("exact_session_create_in_app"));

    let (nav_h, nav_s) = links(true, false, false);
    for sym in [
        "exact_session_target_id",
        "exact_session_set_modal_bounds",
        "exact_session_update_owner",
        "exact_session_update_owner_with_keyboard",
        "exact_session_update_controller",
        "exact_session_update_controller_regions",
        "exact_session_update_controller_chain",
        "exact_session_next_view_geometry",
        "exact_session_update_view_geometry",
        "exact_session_next_scroll_sample",
        "exact_session_update_scroll_geometry",
        "exact_session_scroll_terms",
        "exact_session_scroll_padding",
        "exact_session_scroll_clearance",
        "exact_session_navigation_clearance",
        "exact_session_take_window_intent",
        "exact_session_sync_auth_fence",
        "exact_session_export_nav",
        "exact_session_restore_nav",
        "exact_session_create_in_app",
    ] {
        assert!(nav_s.contains(sym), "missing Swift alias {sym}");
    }
    assert!(nav_h.contains("exact_clock_shown_create_in_app("));
    assert!(nav_h.contains("exact_clock_shown_take_window_intent("));

    let (live_h, live_s) = links(true, false, true);
    for reader in ["inset_readers", "sheet_preferences", "route_stops"] {
        assert!(!nav_h.contains(reader) && !nav_s.contains(reader));
        assert!(live_h.contains(&format!("exact_clock_shown_{reader}(")));
        assert!(live_s.contains(&format!(
            "let exact_session_{reader} = exact_clock_shown_{reader}"
        )));
    }

    let (styled_h, styled_s) = links(true, true, false);
    assert!(styled_s.contains("exact_session_create_styled_in_app"));
    assert!(styled_h.contains("exact_clock_shown_create_styled_in_app("));
}

#[test]
fn dialog_products_select_their_constructor_and_acknowledgement_together() {
    let compile = |path| contract::compile_path(&crate::root().join(path)).unwrap();
    let ordinary = compile("apple/tool/tests/navigation_forms/dialog_commands.contract");
    let forms = compile("apps/navigation-forms/app.contract");
    let hello = compile("apps/hello/app.contract");
    assert!(DialogEntries::for_plan(&hello, false, false, false).is_none());
    assert!(DialogEntries::for_plan(&forms, true, false, false).is_none());
    assert!(crate::selection::native(&forms, "Image"));
    assert!(!crate::selection::native(&ordinary, "Image"));
    for (plan, companion, prefix) in [
        (&ordinary, false, "exact_clock_shown_"),
        (&forms, true, "exact_images_clock_shown_"),
    ] {
        let dialogs = DialogEntries::for_plan(plan, false, false, companion)
            .expect("each publication selects its own dialog acknowledgement");
        let mut create = format!("{prefix}create_styled_inputs");
        let mut header = String::new();
        let mut swift = String::new();
        dialogs.emit(&mut create, &mut header, &mut swift);
        assert_eq!(create, format!("{prefix}create_styled_inputs_dialogs"));
        assert!(header.contains(&format!("{prefix}acknowledge_dialogs")));
        assert!(header.contains(&format!("{prefix}set_presented_dialogs")));
        assert_eq!(
            swift,
            format!(
                "let takeDialogCommands = {prefix}acknowledge_dialogs\n\
                     let publishDialogStack = {prefix}set_presented_dialogs\n"
            )
        );
    }
}

#[test]
fn back_guard_products_use_the_ordinary_acknowledgement() {
    let plan = contract::compile(include_str!(
        "../../tests/navigation_forms/guard_only.contract"
    ))
    .unwrap();
    for (companion, prefix) in [
        (false, "exact_clock_shown_"),
        (true, "exact_images_clock_shown_"),
    ] {
        let selected = DialogEntries::for_plan(&plan, false, false, companion).unwrap();
        assert!(selected.guards && !selected.commands);
        for kind in [
            "create",
            "create_styled",
            "create_inputs",
            "create_styled_inputs",
        ] {
            let mut constructor = format!("{prefix}{kind}");
            let mut header = String::new();
            let mut swift = String::new();
            selected.emit(&mut constructor, &mut header, &mut swift);
            assert_eq!(constructor, format!("{prefix}{kind}_back_guards"));
            assert!(header.is_empty() && swift.is_empty());
        }
    }
}

#[test]
fn compile_clock_check_refuses_divergent_flags_and_archives() {
    let flags = crate::strings(&["-D", "CLOCK", "-D", "CAPTURED_CLOCK"]);
    let inputs = Some(CapturedInputs {
        clock: true,
        shown: true,
    });
    assert!(check_clock(true, inputs, "inputs", &flags).is_ok());
    let wrong_swift = check_clock(true, inputs, "inputs", &flags[..2]).unwrap_err();
    assert!(wrong_swift
        .to_string()
        .contains("disagree with the plan clock selection"));
    let wrong_archive = check_clock(true, inputs, "shown", &flags).unwrap_err();
    assert!(wrong_archive
        .to_string()
        .contains("disagree with the plan clock selection"));
    assert!(check_clock(false, None, "images_shown", &[]).is_ok());
    assert!(check_clock(false, None, "vectors", &[])
        .unwrap_err()
        .to_string()
        .contains("disagree with the plan clock selection"));
}
