use super::*;

fn emit(growing_textarea: bool, markdown: bool) -> String {
    let mut hooks = String::new();
    SwiftHooks {
        field: true,
        textarea: true,
        growing_textarea,
        markdown,
        ..SwiftHooks::default()
    }
    .emit(&mut hooks);
    hooks
}

#[test]
fn only_a_textarea_with_a_dismissal_mode_selects_the_adapter() {
    for (attr, selected) in [("", false), ("keyboardDismissMode=mode", true)] {
        let plan = contract::compile(&format!(
            r#"component App:
  state mode = "interactive"
  view:
    scroll height=240 keyboardDismissMode=mode:
      textarea aria-label="Note" {attr}
"#
        ))
        .unwrap();
        assert_eq!(crate::selection::textarea_dismissal(&plan), selected);
    }
}

#[test]
fn only_content_sizing_selects_the_growing_editor() {
    for enabled in [false, true] {
        let hooks = emit(enabled, false);
        assert_eq!(hooks.contains("GrowingTextArea.self"), enabled);
    }
}

#[test]
fn markdown_menu_links_only_for_source_editors() {
    for (props, expected) in [
        ("", false),
        (r#" markup="none" bind=body"#, false),
        (r#" markup="markdown" bind=body readonly=true"#, false),
        (r#" markup="markdown" value=body"#, false),
        (r#" markup="markdown" value="Preview" readonly=true"#, false),
        (
            " markup=\"markdown\" readonly=true\n      textarea bind=body aria-label=\"Plain\"",
            false,
        ),
        (r#" markup="markdown" bind=body disabled=true"#, false),
        (r#" markup="markdown" bind=body inert=true"#, false),
        (r#" markup="markdown" bind=body"#, true),
        (r#" markup="markdown""#, true),
        (r#" markup="markdown" value="Draft""#, true),
        (r#" markup="markdown" readonly=false"#, true),
        (r#" markup="markdown" readonly=styled bind=body"#, true),
        (r#" markup=(styled ? "markdown" : "none") bind=body"#, true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state styled = true\n  state body = \"\"\n  view\n    column\n      textarea aria-label=\"Body\"{props}\n"
        ))
        .unwrap();
        let textarea = crate::selection::textarea(&plan);
        let selected = markdown_source(&plan, textarea, false);
        assert!(markdown_source(&plan, textarea, true));
        assert!(!markdown_source(&plan, false, true));
        let (mut sources, mut header) = (Vec::new(), String::new());
        link_markdown(selected, &mut sources, &mut header);
        for (growing, base) in [(false, "SceneTextArea"), (true, "GrowingTextArea")] {
            let hooks = emit(growing, selected);
            assert_eq!(hooks.contains("MarkdownTextArea.self"), expected);
            let alias =
                format!("typealias MarkdownTextAreaBase = {base}\n@MainActor func installEditor");
            assert_eq!(hooks.contains(&alias), expected);
        }
        for file in ["MarkdownMenu.swift", "MarkdownEdit.swift"] {
            assert_eq!(
                sources.iter().any(|p| p.ends_with(file)),
                expected,
                "{props}"
            );
        }
        assert_eq!(header.contains("exact_mac_markdown("), expected);
    }
}

#[test]
fn a_control_description_links_just_the_hint_reader() {
    let reader = |element: &str, reloadable| {
        let plan = contract::compile(&format!("component App:\n  view:\n    {element}\n")).unwrap();
        assert!(!crate::selection::native_hints(&plan));
        if element.starts_with("button") {
            assert!(!crate::selection::accessibility(&plan));
        } else {
            assert!(crate::selection::switch_control(&plan, false, false));
        }
        let mut hooks = super::super::SwiftHooks::default();
        hooks.configure_window_hosts(&plan, false, false, false, false, reloadable);
        let mut source = String::new();
        hooks.emit(&mut source);
        source.contains(".accessibilityHint =")
    };
    let toggle = r#"input type="checkbox" switch aria-label="Daily reminder""#;
    assert!(reader(
        &format!(r#"{toggle} aria-description="Uses the default time""#),
        false
    ));
    assert!(!reader(toggle, false));
    assert!(reader(
        r#"button "Favorites" aria-description="Shows only favorites""#,
        false
    ));
    assert!(reader(r#"button "Favorites""#, true));
    assert!(!reader(r#"button "Favorites""#, false));
    assert!(!reader(r#"button "Favorites" title="Favorites""#, false));
}

#[test]
fn hint_hooks_require_both_descriptions_and_the_corresponding_host() {
    for mask in 0..16 {
        let hooks = super::super::SwiftHooks {
            native_tab_bar: mask & 1 != 0,
            accessibility: mask & 2 != 0,
            row_recycle: mask & 4 != 0,
            button_hints: mask & 8 != 0,
            ..Default::default()
        };
        let mut source = String::new();
        hooks.emit(&mut source);
        for (name, selected) in [
            ("func withTabHints(", hooks.native_tab_bar),
            ("accessObjects[node.node]?.1", hooks.accessibility),
            ("view.accessibilityHint = nil", hooks.row_recycle),
        ] {
            assert_eq!(
                source.contains(name),
                selected && hooks.button_hints,
                "{name} at {mask}"
            );
        }
    }
}
