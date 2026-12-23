use super::*;

#[test]
fn tier2_hooks_keep_standalone_glyph_text_interactive_and_control_labels_non_interactive() {
    let mut plain = String::new();
    swift_hooks::SwiftHooks::default().emit(&mut plain);
    assert!(
        plain.contains("func isNonInteractiveTextView(_ view: UIView) -> Bool { view is UILabel }")
    );
    assert!(plain.contains("func hasMenuInteraction(_ view: UIView) -> Bool { false }"));
    assert!(
        !plain.contains("UIContextMenuInteraction") && !plain.contains("UIEditMenuInteraction")
    );

    let mut tier2 = String::new();
    swift_hooks::SwiftHooks {
        tier2_text: true,
        ..Default::default()
    }
    .emit(&mut tier2);
    assert!(tier2.contains("if view is UILabel { return true }"));
    assert!(tier2.contains("guard view is GlyphTextView else { return false }"));
    assert!(tier2.contains("if ancestor is UIControl { return true }"));
    assert!(tier2.contains("if ancestor === self { return false }"));
    assert!(
        !tier2.contains("UIContextMenuInteraction") && !tier2.contains("UIEditMenuInteraction")
    );
}

#[test]
fn menu_interaction_predicate_only_scans_when_a_provider_is_selected() {
    let plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    for tier2 in [false, true] {
        let mut plain = String::new();
        let mut sources = Vec::new();
        let mut hooks = swift_hooks::SwiftHooks {
            tier2_text: tier2,
            ..Default::default()
        };
        let mut no_menus = String::new();
        hooks.select_menus(&mut no_menus, &mut sources, true, false, false, false);
        assert!(sources.is_empty() && !no_menus.contains("settleBarSelection"));
        assert!(no_menus.contains("func bindButtonMenu"));
        hooks.select_menus(&mut plain, &mut sources, false, true, false, false);
        assert!(!plain.contains("BarPop"));
        assert_eq!(
            sources,
            [crate::root().join("apple/swift/ButtonMenu.swift")]
        );
        let mut routed = String::new();
        sources.clear();
        hooks.select_menus(&mut routed, &mut sources, true, true, false, true);
        assert!(routed.contains("host.buttonSymbol"));
        assert!(!plain.contains("host.buttonSymbol"));
        assert!(routed.contains("BarPop.settle(host, accepted)"));
        for file in ["BarMenu.swift", "BarSelection.swift", "ButtonMenu.swift"] {
            assert!(sources.iter().any(|s| s.ends_with(file)), "{file}");
        }
        hooks.emit(&mut plain);
        assert!(plain.contains("func hasMenuInteraction(_ view: UIView) -> Bool { false }"));
        assert!(
            !plain.contains("UIContextMenuInteraction") && !plain.contains("UIEditMenuInteraction")
        );
        assert!(!plain.contains("view.interactions.contains"));

        let cases: &[(&str, fn(&mut swift_hooks::SwiftHooks, &exact_plan::Plan))] = &[
            ("native_views", |h, _| h.native_views = true),
            ("app_modules", |h, _| h.app_modules = true),
            ("worlds", |h, _| h.worlds = true),
            ("resident", |h, _| h.resident = true),
            ("dynamic_core", |h, p| {
                h.configure_window_hosts(p, false, false, false, false, true);
            }),
            ("context_menus", |h, _| {
                let mut reg = String::new();
                let mut srcs = Vec::new();
                h.select_menus(&mut reg, &mut srcs, false, true, true, false);
            }),
        ];
        for (name, enable) in cases {
            let mut out = String::new();
            let mut hooks = swift_hooks::SwiftHooks {
                tier2_text: tier2,
                ..Default::default()
            };
            enable(&mut hooks, &plan);
            hooks.emit(&mut out);
            assert!(
                out.contains("@MainActor func hasMenuInteraction(_ view: UIView) -> Bool { view.interactions.contains { $0 is UIContextMenuInteraction || $0 is UIEditMenuInteraction } }"),
                "{name} (tier2={tier2}):\n{out}"
            );
            let expected = if tier2 {
                "if view is UILabel { return !hasMenuInteraction(view) }"
            } else {
                "func isNonInteractiveTextView(_ view: UIView) -> Bool { view is UILabel && !hasMenuInteraction(view) }"
            };
            assert!(out.contains(expected), "{name} (tier2={tier2}):\n{out}");
        }
    }
}

#[test]
fn link_menus_use_drag_parameters_only_with_an_offer() {
    for menu_interactions in [false, true] {
        for drag_links in [false, true] {
            let mut links = String::new();
            swift_hooks::SwiftHooks {
                hrefs: true,
                menu_interactions,
                drag_links,
                ..Default::default()
            }
            .emit(&mut links);
            assert_eq!(
                links.matches("func linkLiftParameters(").count(),
                usize::from(menu_interactions || drag_links)
            );
            assert_eq!(links.contains("UIDragPreviewParameters"), drag_links);
        }
    }
}

#[test]
fn filled_button_without_effects_omits_visual_style_and_disabled_styled_selects_it() {
    let plain = contract::compile(
        "component App:\n  view:\n    button buttonStyle=\"filled\":\n      text \"Save\"\n",
    )
    .unwrap();
    let styled_disabled = contract::compile(
        "component App:\n  view:\n    button buttonStyle=\"filled\" disabled=true opacity=1:\n      text \"Save\"\n",
    )
    .unwrap();
    assert!(!crate::selection::visual_effects(&plain));
    assert!(crate::selection::visual_effects(&styled_disabled));
}

#[test]
fn invoker_code_is_selected_independently_of_dialogs() {
    for (button, target, selected) in [
        ("", "dialog", false),
        (r#"commandfor="m""#, "dialog", true),
        (r#"popovertarget="m""#, r#"column popover="auto""#, true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  view:
    column:
      button "Go" {button}
      {target} id="m":
        text "Contents"
"#
        ))
        .unwrap();
        let mut archive = CoreArchivePlan {
            target: "aarch64-apple-ios".into(),
            catalogue: "rust-native".into(),
            piece: "session".into(),
            ..Default::default()
        };
        archive
            .emit_links(&plan, false, Some(true), false, &mut Default::default())
            .unwrap();
        let args = core_archive_recipe("out", &archive, Some("links.rs")).unwrap();
        assert_eq!(
            args.iter().any(|s| s.contains("exact_invokers")),
            selected,
            "{button}"
        );
    }
}
