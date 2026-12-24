use super::*;

const BAR_MENU: &str = r#"routes nav:
  home "/"
component App:
  state checked = false
  action toggle:
    checked = !checked
  view:
    main:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Page"
            row role="group":
              button popovertarget="choices" testId="open":
                text "Collections"
          column id="choices" popover="auto" role="menu" testId="menu":
            for i in ["Lake", "City"] key=i:
              button role="menuitemcheckbox" aria-checked=checked press=toggle popovertarget="choices" popovertargetaction="hide" testId=i:
                text i
"#;

fn call_orders(mut plan: Plan) -> impl Iterator<Item = (bool, Plan)> {
    [false, true].into_iter().map(move |reversed| {
        if reversed {
            plan.component_uses.reverse();
            for frame in &mut plan.component_use_frames {
                frame.use_id.0 = plan.component_uses.len() as u32 - 1 - frame.use_id.0;
            }
        }
        (reversed, Plan::decode(&plan.encode()).unwrap())
    })
}

#[test]
fn bar_menu_checks_the_header_of_a_route_shared_by_two_parents() {
    // The compiler inlines routes. A decoded plan can share one route
    // between an outer panel's fill and a second, direct caller.
    let source = BAR_MENU
        .replace(
            "for e in stack(nav) key=e.id:",
            "column:\n        Panel():\n          Screen()\n      column:\n        Screen()\n      if checked:",
        )
        .replace("`${e.id}`", "\"page\"")
        .replace(
            "button popovertarget=",
            "Panel()\n              button popovertarget=",
        )
        + "\ncomponent Screen:\n  slot\n  view:\n    column:\n      children\ncomponent Panel:\n  slot\n  view:\n    column:\n      children\n";
    for nested in [false, true] {
        let fixture = if nested {
            source.replacen("Screen()", "Screen():\n            Screen()", 1)
        } else {
            source.clone()
        };
        let (dir, mut plan) = compile_ios_plan(&fixture);
        let route = plan
            .nodes
            .iter()
            .find(|n| last_prop(&plan, n, PropId::Popover).is_some())
            .unwrap()
            .parent
            .unwrap();
        let header = plan
            .nodes
            .iter()
            .position(|n| n.parent == Some(route) && n.order == 0)
            .unwrap();
        let header = NodesId(header as u32);
        let arm = plan.node(route).arm.unwrap();
        let panel = plan
            .component_uses
            .iter()
            .find(|u| u.arm == Some(arm))
            .unwrap()
            .def;
        let screen = plan
            .component_uses
            .iter()
            .find(|u| u.def != panel)
            .unwrap()
            .def;
        // Keep the old body in a component region so it cannot mount as a conditional.
        plan.component_defs.push(plan.component_def(screen).clone());
        plan.component_defs[screen.0 as usize].arm = arm;
        let region = plan.arm(arm).region;
        plan.regions[region.0 as usize].parent = None;
        let slot = plan
            .component_slots
            .iter_mut()
            .find(|s| s.def == screen)
            .unwrap();
        slot.parent = Some(header);
        slot.arm = Some(arm);
        for (_, wire) in call_orders(plan) {
            let mut parents = BTreeSet::new();
            let mut index = exact_core_plan::ComponentCache::default();
            let mounts = exact_core_plan::Mounts::<{ u32::MAX }>::new(&wire, &mut index);
            mounts.visit_child_sites(|child, parent, _| {
                if child == route {
                    parents.insert(parent);
                }
            });
            assert_eq!(parents.len(), if nested { 3 } else { 2 });
            assert_eq!(parents.contains(&header), nested);
            let session = exact_core_link::boot(
                &wire,
                1,
                Default::default(),
                exact_core_plan::StyleColumn::Ios,
            )
            .unwrap();
            let reader = session.reader();
            assert_eq!(
                (0..reader.len())
                    .filter(|&i| reader.node_at(i).unwrap().text == "Collections")
                    .count(),
                parents.len()
            );
            let stamp = popovers::inspect(&wire, |_, _| false);
            assert_eq!(stamp.refused.is_empty(), !nested, "{:?}", stamp.refused);
            for origin in [false, true] {
                let admitted = admit_ios_plan(&wire, dir.path(), origin);
                if nested {
                    assert!(admitted
                        .unwrap_err()
                        .iter()
                        .any(|r| r.key.as_deref() == Some("host.ios.unpresented-popover")));
                } else {
                    admitted.unwrap();
                }
            }
        }
    }
}

#[test]
fn an_inline_heading_alone_can_select_navigation_chrome() {
    let source = r#"routes nav:
  home "/"
component App:
  view:
    main:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Notes" text-align="start"
"#;
    let (dir, plan) = compile_ios_plan(source);
    assert!(!crate::selection::navigation_chrome(&plan));
    assert!(crate::selection::leading_titles(&plan));
    assert!(crate::selection::uikit_navigation_chrome(&plan));
    admit_ios_plan(&plan, dir.path(), false).unwrap();
    let selects = |header: &str| {
        let fixture = source.replace("header:\n            h2", header);
        let (_, plan) = compile_ios_plan(&fixture);
        crate::selection::uikit_navigation_chrome(&plan)
    };
    assert!(selects(
        "head title=\"History\"\n          header:\n            h2"
    ));
    assert!(selects(
        "if e.name == \"home\":\n            header:\n              h2"
    ));
    let other = ["column", "dialog id=\"sheet\""]
        .map(|parent| selects(&format!("{parent}:\n            header:\n              h2")));
    assert_eq!(other, [false, false]);
    assert!(!selects("text \"Body\"\n          header:\n            h2"));
}

#[test]
fn bar_menu_needs_a_local_target_and_actionable_rows() {
    let source = BAR_MENU;
    let (dir, plan) = compile_ios_plan(source);
    admit_ios_plan(&plan, dir.path(), false).unwrap();
    let entry = dir.path().join("app.contract");
    let compile = |source: &str| {
        contract::compile_path_source_mapped(&entry, source)
            .unwrap()
            .0
    };
    let history = source.replace("header:", "head title=\"History\"\n          header:");
    let conditional = source.replace(
        "h2 \"Page\"",
        "if checked:\n              head title=\"Checked\"\n            h2 \"Page\"",
    );
    let search = source.replace(
        "h2 \"Page\"",
        "h2 \"Page\"\n            if checked:\n              input type=\"search\" aria-label=\"Search\"",
    );
    let rich = source
        .replace("for i in", "hr\n            for i in")
        .replace(
            "text i",
            "image (checked ? \"symbol:heart\" : \"symbol:star\")\n                text i\n                text \"Details\"",
        );
    assert!(!crate::selection::leading_titles(&plan));
    let large = source.replace("h2 ", r#"h1 text-align="start" "#);
    assert!(!crate::selection::leading_titles(&compile(&large)));
    for (attr, selected) in [
        (r#""left""#, true),
        (r#"(checked ? "start" : "center")"#, true),
        (r#""right""#, false),
    ] {
        let fixture = source.replace("h2 ", &format!("h2 text-align={attr} "));
        assert_eq!(
            crate::selection::leading_titles(&compile(&fixture)),
            selected,
            "{attr}"
        );
    }
    let empty = source.split_once("for i in").unwrap().0.to_owned() + "hr\n";
    assert!(admit_ios_plan(&compile(&empty), dir.path(), false).is_err());
    for fixture in [history, conditional, search, rich] {
        let plan = compile(&fixture);
        admit_ios_plan(&plan, dir.path(), false).unwrap();
    }
    let radio = source.replace("menuitemcheckbox", "menuitemradio");
    let plan = compile(&radio);
    admit_ios_plan(&plan, dir.path(), false).unwrap();
    for invalid in [
        radio.replace("aria-checked=checked ", ""),
        radio.replace(
            "role=\"menu\"",
            "role=\"group\" position-area=\"right span-bottom\"",
        ),
        radio.replace("action=\"hide\"", "action=\"show\""),
    ] {
        let plan = compile(&invalid);
        assert!(admit_ios_plan(&plan, dir.path(), false).is_err());
    }
    for (from, to) in [
        ("popover=\"auto\"", "popover=\"manual\""),
        ("press=toggle ", ""),
        (
            "popovertarget=\"choices\" testId",
            "popovertarget=\"other\" testId",
        ),
        ("action=\"hide\"", "action=\"show\""),
        ("header:", "column:"),
        ("h2 \"Page\"", "h2 \"Page\"\n            h2 \"More\" display=(checked ? \"flex\" : \"none\")"),
        ("h2 \"Page\"", "for name in [\"Lake\", \"City\"] key=name:\n              h2 name"),
        ("h2 \"Page\"", "h2 \"Page\"\n            h2 \"Second\""),
        ("main:", "main:\n      column contextmenu=toggle contextPopover=\"choices\":\n        text \"Context\""),
        ("navigationKey=", "navigationBar=\"none\" navigationKey="),
        ("header:", "header display=\"none\":"),
        (
            "button popovertarget=",
            "button press=toggle popovertarget=",
        ),
        ("text i", "text i\n                text i\n                text i"),
    ] {
        let plan = compile(&source.replace(from, to));
        assert!(
            admit_ios_plan(&plan, dir.path(), false).is_err(),
            "{from} -> {to}"
        );
    }
}

#[test]
fn bar_menu_checks_retained_spacers_and_slot_fills() {
    let source = BAR_MENU;
    let (dir, _) = compile_ios_plan(source);
    let entry = dir.path().join("app.contract");
    let compile = |source: &str| {
        contract::compile_path_source_mapped(&entry, source)
            .unwrap()
            .0
    };
    let untitled = source.replace(
        r#"role="menu" testId"#,
        r#"role="menu" position-area="right span-bottom" testId"#,
    );
    let header = |spacer: &str| untitled.replace(r#"h2 "Page""#, spacer);
    let menu = header("view");
    let check_mounts = |fixture: &str, count, legal| {
        let plan = compile(fixture);
        assert_eq!(plan.component_uses.len(), count);
        for (reversed, wire) in call_orders(plan) {
            let stamped = exact_apple_stamp::popovers::inspect(&wire, |_, _| false);
            let admitted = admit_ios_plan(&wire, dir.path(), false);
            assert_eq!(
                (stamped.refused.is_empty(), admitted.is_ok()),
                (legal, legal),
                "{fixture}, reversed {reversed}: {admitted:?}"
            );
            if !legal {
                assert!(admitted
                    .unwrap_err()
                    .iter()
                    .any(|r| r.key.as_deref() == Some("host.ios.unpresented-popover")));
            }
        }
    };
    let (root, route) = menu.split_once("key=e.id:\n").unwrap();
    for (visibility, legal) in [(" visibility=\"hidden\"", true), ("", false)] {
        let body = route.replace(
            "button popovertarget=",
            &format!("Panel():\n                text \"Space\"{visibility}\n              button popovertarget="),
        );
        let nested: String = body.lines().map(|s| format!("    {s}\n")).collect();
        let fixture = format!(
            "{root}key=e.id:\n        column:\n          Panel():\n{nested}component Panel:\n  slot\n  view:\n    column:\n      children\n"
        );
        check_mounts(&fixture, 2, legal);
    }
    let space = "\ncomponent Space:\n  view:\n    text \"Space\" visibility=\"hidden\"\n";
    for (place, legal) in [("header:", false), ("column id=", true)] {
        for calls in [
            "Space()\n          Space()",
            "if true:\n            Space()\n            Space()",
        ] {
            let fixture = menu.replace(place, &format!("{calls}\n          {place}")) + space;
            check_mounts(&fixture, 2, legal);
        }
    }
    let both = menu
        .replace("header:", "Space()\n          header:")
        .replace("column id=", "Space()\n          column id=")
        + space;
    check_mounts(&both, 2, false);
    check_mounts(
        &header("column visibility=\"hidden\":\n              text \"Space\""),
        0,
        true,
    );
    let hidden = header(r#"text "Space" visibility="hidden""#);
    for child in [
        "text \"Visible\"",
        "if false:\n                text \"Later\"",
    ] {
        let invalid = header(&format!(
            "text \"Space\" visibility=\"hidden\":\n              {child}"
        ));
        let plan = compile(&invalid);
        let popovers = exact_apple_stamp::popovers::inspect(&plan, |_, _| false);
        assert!(
            popovers.menus.is_empty() && !popovers.refused.is_empty(),
            "{child}"
        );
        for refused in [
            exact_apple_stamp::classify::uikit_style_refusals(&plan),
            crate::selection::style_refusals(&plan),
        ] {
            assert!(
                refused.iter().any(|&(_, key)| key == "visibility"),
                "{refused:?}"
            );
        }
        for origin in [false, true] {
            assert!(admit_ios_plan(&plan, dir.path(), origin).is_err());
        }
    }
    let two_parents = hidden
        .replace(
            "button popovertarget=",
            "Note()\n              button popovertarget=",
        )
        .replace(
            "column id=",
            "column:\n            Note()\n          column id=",
        );
    for (note, legal) in [
        (r#"text "Note""#, false),
        (r#"text "Note" visibility="hidden""#, true),
        ("column:\n      text \"Note\" visibility=\"hidden\"", true),
        ("column:\n      text \"Note\"", false),
        (
            "column:\n      text \"Note\" visibility=\"hidden\"\n      text \"Visible\"",
            false,
        ),
    ] {
        let fixture = format!("{two_parents}\ncomponent Note:\n  view:\n    {note}\n");
        check_mounts(&fixture, 2, legal);
    }
    for page in ["Panel()", "Panel():\n              text \"Page\""] {
        let calls = two_parents
            .replacen("Note()", "Panel()", 1)
            .replace("Note()", page);
        check_mounts(
            &format!("{calls}\ncomponent Panel:\n  slot\n  view:\n    column:\n      children\n"),
            2,
            true,
        );
    }
    let hidden_note = r#"text "Note" visibility="hidden""#;
    let visible_note = r#"text "Note""#;
    for (bar, page, legal) in [
        (hidden_note, visible_note, true),
        (visible_note, hidden_note, false),
    ] {
        for (page, count) in [
            (page.to_owned(), 2),
            (format!("Panel():\n                {page}"), 3),
        ] {
            let calls = two_parents
                .replacen("Note()", &format!("Panel():\n                {bar}"), 1)
                .replace("Note()", &format!("Panel():\n              {page}"));
            for outlet in ["children", "view:\n        children"] {
                let fixture = format!(
                    "{calls}\ncomponent Panel:\n  slot\n  view:\n    column:\n      {outlet}\n"
                );
                check_mounts(&fixture, count, legal);
            }
        }
    }
    let nested = hidden.replace(
        "button popovertarget=",
        "Panel():\n                Panel():\n                  text \"Note\"\n              button popovertarget=",
    ) + "\ncomponent Panel:\n  slot\n  view:\n    column:\n      children\n";
    for fixture in [
        nested.clone(),
        nested.replace(r#"text "Note""#, r#"text "Note" visibility="hidden""#),
    ] {
        let plan = compile(&fixture);
        assert_eq!(plan.component_uses.len(), 2);
        let panel = plan.component_slots[0].parent.unwrap();
        let mut parents = std::collections::BTreeSet::new();
        let mut index = exact_core_plan::ComponentCache::default();
        let mounts = exact_core_plan::Mounts::<{ u32::MAX }>::new(&plan, &mut index);
        mounts.visit_child_sites(|child, parent, _| {
            if child == panel {
                parents.insert(parent);
            }
        });
        assert!(parents.len() > 1 && parents.contains(&panel));
        assert!(exact_apple_stamp::popovers::inspect(&plan, |_, _| false)
            .menus
            .is_empty());
        assert!(admit_ios_plan(&plan, dir.path(), false)
            .unwrap_err()
            .iter()
            .any(|r| r.key.as_deref() == Some("host.ios.unpresented-popover")));
    }
    let calls = header("").replace(
        r#"row role="group":"#,
        "row role=\"group\":\n              Space()\n              Space()",
    );
    let spaces = |body: &str| format!("{calls}\ncomponent Space:\n  view:\n    {body}\n");
    let label = r#"text "Space" visibility="hidden""#;
    let shared = spaces(label);
    for (href, item, group) in [
        (r#""""#, false, true),
        (r#""/""#, true, false),
        (r#"(checked ? "/" : "/detail")"#, true, false),
        (r#"(checked ? "" : "/")"#, false, false),
    ] {
        let link = shared.replace(
            "header:",
            &format!("header:\n            text \"Note\" href={href}"),
        );
        let row = shared.replace(r#"row role="group""#, &format!("row href={href}"));
        check_mounts(&link, 2, item);
        check_mounts(&row, 2, group);
    }
    let target = r#"(checked ? "/" : "")"#;
    let titled = shared.replace("header:", "header:\n            h2 \"Page\"");
    let note = format!("row href={target}:\n              text \"Note\"");
    let sibling = titled.replace("column id=", &format!("  {note}\n          column id="));
    check_mounts(&sibling, 2, true);
    let group = format!("row href={target}");
    check_mounts(&titled.replace(r#"row role="group""#, &group), 2, false);
    let heading = shared.replace(
        r#"row role="group":"#,
        &format!("{group}:\n              h2 \"Page\""),
    );
    check_mounts(&heading, 2, true);
    let boxed = spaces(&format!("column:\n      {label}"));
    let nested_boxes = spaces(&format!("column:\n      view:\n        {label}"));
    let sibling = spaces(&format!("column:\n      view height=4\n      {label}"));
    for extra in [
        "text \"Note\"",
        "button \"Action\" popovertarget=\"choices\"",
        "view tabindex=0",
        "view autofocus=true",
    ] {
        check_mounts(&format!("{boxed}      {extra}\n"), 2, false);
    }
    // A decoded spacer can carry an observer even though Contract only
    // accepts selectionchange on text and fields.
    let mut observed = compile(&boxed);
    let arm = observed.component_defs[0].arm;
    let spacer = observed
        .nodes
        .to_mut()
        .iter_mut()
        .find(|n| n.arm == Some(arm) && n.parent.is_none())
        .unwrap();
    spacer.handlers = exact_plan::HandlersRange {
        start: observed.handlers.len() as u32,
        len: 1,
    };
    let mut observer = observed.handlers[0].clone();
    observer.event = exact_plan::EventKind::Selectionchange;
    observed.handlers.push(observer);
    let wire = Plan::decode(&observed.encode()).unwrap();
    assert!(popovers::inspect(&wire, |_, _| false).menus.is_empty());
    for (fixture, calls) in [
        (hidden, 0),
        (shared, 2),
        (boxed, 2),
        (sibling, 2),
        (nested_boxes, 2),
    ] {
        let plan = compile(&fixture);
        assert_eq!(plan.component_uses.len(), calls);
        let refused = crate::selection::style_refusals(&plan);
        assert!(refused.is_empty(), "{refused:?}");
        assert!(exact_apple_stamp::popovers::inspect(&plan, |_, _| false)
            .refused
            .is_empty());
        for origin in [false, true] {
            admit_ios_plan(&plan, dir.path(), origin).unwrap();
        }
    }
    for shown in [r#"text "Space""#, r#"text "Space" visibility="visible""#] {
        let plan = compile(&header(shown));
        assert!(exact_apple_stamp::popovers::inspect(&plan, |_, _| false)
            .menus
            .is_empty());
        assert!(admit_ios_plan(&plan, dir.path(), false)
            .unwrap_err()
            .iter()
            .any(|r| r.key.as_deref() == Some("host.ios.unpresented-popover")));
    }
}
