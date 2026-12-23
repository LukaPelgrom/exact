#[test]
fn bar_menu_projects_checked_rows_and_routes_the_selected_press() {
    use crate::failure_tests::{Host, Op};
    let source = r#"routes nav:
  home "/"
  detail "/detail"
component App:
  state checked = false
  action toggle:
    checked = !checked
  action next:
    nav = push(nav, "/detail")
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
          button press=next testId="next":
            text "Next"
"#;
    let menu = source.replace(r#"h2 "Page""#, "view");
    let check = |fixture: String, count, legal| {
        let mut plan = contract::compile(&fixture).unwrap();
        assert_eq!(plan.component_uses.len(), count);
        for reversed in [false, true] {
            if reversed {
                plan.component_uses.reverse();
                for frame in &mut plan.component_use_frames {
                    frame.use_id.0 = count as u32 - 1 - frame.use_id.0;
                }
            }
            let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
            let mut host = Host::new(&wire);
            let opened = host.apply(&Op::Open("/"));
            let taken = host.apply(&Op::Present);
            if legal {
                assert!(
                    taken.starts_with("taken"),
                    "{fixture}, reversed {reversed}: {opened}, {taken}"
                );
                let button = host.node("open");
                let menu = host.node("menu");
                assert!(host.scene.row::<exact_scene::ChromeItem>(button).is_some());
                assert_eq!(
                    host.scene
                        .row::<exact_scene::Invocation>(button)
                        .unwrap()
                        .0
                        .target,
                    menu
                );
            } else {
                assert!(
                    format!("{opened}, {taken}").contains(super::POPOVER_ERR),
                    "{fixture}, reversed {reversed}: {opened}, {taken}"
                );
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
        check(fixture, 2, legal);
    }
    let space = "\ncomponent Space:\n  view:\n    text \"Space\" visibility=\"hidden\"\n";
    for (place, legal) in [("header:", false), ("column id=", true)] {
        let fixture = menu.replace(
            place,
            &format!("Space()\n          Space()\n          {place}"),
        ) + space;
        check(fixture, 2, legal);
    }
    let both = menu
        .replace("header:", "Space()\n          header:")
        .replace("column id=", "Space()\n          column id=")
        + space;
    check(both, 2, false);
    for (href, item) in [(r#""""#, false), (r#""/""#, true)] {
        let calls = menu.replace(
            "button popovertarget=",
            "Space()\n              Space()\n              button popovertarget=",
        ) + space;
        let link = calls.replace(
            "header:",
            &format!("header:\n            text \"Note\" href={href}"),
        );
        let row = calls.replace(r#"row role="group""#, &format!("row href={href}"));
        check(link, 2, item);
        check(row, 2, !item);
    }
    let shared = menu
        .replace(
            "button popovertarget=",
            "Space()\n              button popovertarget=",
        )
        .replace(
            "column id=",
            "column:\n            Space()\n          column id=",
        );
    for (visibility, legal) in [("", false), (r#" visibility="hidden""#, true)] {
        check(format!("{shared}\ncomponent Space:\n  view:\n    column:\n      text \"Space\"{visibility}\n"), 2, legal);
    }
    let hidden = r#"text "Note" visibility="hidden""#;
    check(
        format!("{shared}\ncomponent Space:\n  view:\n    column:\n      view height=4\n      {hidden}\n"),
        2,
        true,
    );
    for page in ["Panel()", "Panel():\n              text \"Page\""] {
        let calls = shared
            .replacen("Space()", "Panel()", 1)
            .replace("Space()", page);
        check(
            format!("{calls}\ncomponent Panel:\n  slot\n  view:\n    column:\n      children\n"),
            2,
            true,
        );
    }
    let visible = r#"text "Note""#;
    for (bar, page, legal) in [(hidden, visible, true), (visible, hidden, false)] {
        for (page, count) in [
            (page.to_owned(), 2),
            (format!("Panel():\n                {page}"), 3),
        ] {
            let calls = shared
                .replacen("Space()", &format!("Panel():\n                {bar}"), 1)
                .replace("Space()", &format!("Panel():\n              {page}"));
            check(
                format!(
                    "{calls}\ncomponent Panel:\n  slot\n  view:\n    column:\n      children\n"
                ),
                count,
                legal,
            );
        }
    }
    let sibling = source.replace(
        "column id=",
        "  row href=(checked ? \"/\" : \"\") testId=\"note\":\n              text \"Note\"\n          column id=",
    );
    let plan = contract::compile(&sibling).unwrap();
    let mut h = Host::new(&plan);
    let opened = h.apply(&Op::Open("/"));
    let taken = h.apply(&Op::Present);
    assert!(taken.starts_with("taken"), "{opened}, {taken}");
    let button = h.node("open");
    let menu = h.node("menu");
    let lake = h.node("Lake");
    for checked in [false, true] {
        let note = h.node("note");
        assert_eq!(
            h.scene.row::<exact_scene::ChromeItem>(note).is_some(),
            checked
        );
        let chrome = h
            .scene
            .all_reading_order()
            .into_iter()
            .find_map(|id| h.scene.row::<exact_scene::Chrome>(id))
            .unwrap()
            .0;
        assert_eq!(
            h.scene
                .row::<exact_scene::Text>(chrome.subtitle)
                .map(|(_, value)| value.as_str()),
            (!checked).then_some("Note")
        );
        assert!(h.scene.row::<exact_scene::ChromeItem>(button).is_some());
        assert!(h.scene.accepts_target(&exact_scene::Target::new(
            h.scene.header.revision,
            button,
            h.scene.item(button).unwrap().node.generation
        )));
        assert_eq!(
            h.scene
                .row::<exact_scene::Invocation>(button)
                .unwrap()
                .0
                .target,
            menu
        );
        assert_eq!(
            h.scene
                .row::<exact_scene::DialogPart>(lake)
                .unwrap()
                .0
                .owner,
            menu
        );
        assert_eq!(
            h.scene.row::<exact_scene::Authored>(lake).unwrap().0.state
                & exact_scene::state::CHECKED
                != 0,
            checked
        );
        assert!(h.scene.accepts_target(&exact_scene::Target::new(
            h.scene.header.revision,
            lake,
            h.scene.item(lake).unwrap().node.generation
        )));
        h.apply(&Op::Press("Lake"));
        assert!(h.apply(&Op::Present).starts_with("taken"));
    }

    h.apply(&Op::Press("next"));
    assert!(h.apply(&Op::Present).starts_with("taken"));
    let pairs: Vec<_> = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| {
            let bar = h.scene.row::<exact_scene::ChromeItem>(id)?.0;
            let target = h.scene.row::<exact_scene::Invocation>(id)?.0.target;
            assert_eq!(h.scene.parent(target), Some(bar.route));
            Some((bar.route, target))
        })
        .collect();
    assert_eq!(pairs.len(), 2);
    assert_ne!(pairs[0].1, pairs[1].1);
}

#[test]
fn context_menu_aims_before_reading_nested_checks() {
    use crate::failure_tests::{Host, Op};
    use exact_engine_api::*;
    use exact_scene::{Authored, ContextMenu, Invocation, NativeEvent, Target};
    let source = r#"routes nav:
  home "/"
component App:
  state aimed = ""
  state saved = ""
  action aim(item: string):
    aimed = item
  action save:
    saved = aimed
  view:
    main:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          for item in ["Lake", "City"] key=item:
            link href="/" contextmenu=aim(item) contextPopover=`card-${e.id}` testId=item:
              text item
          column id=`card-${e.id}` popover="auto" role="menu" testId="root":
            button press=save popovertarget=`card-${e.id}` popovertargetaction="hide":
              image "symbol:heart"
              text "Save"
            button popovertarget=`inner-${e.id}` testId="opener":
              text "Collections"
            column id=`inner-${e.id}` popover="auto" role="menu" testId="inner":
              button role="menuitemcheckbox" aria-checked=(saved == aimed) press=save popovertarget=`inner-${e.id}` popovertargetaction="hide" testId="Trip":
                text "Trip"
"#;
    for mutation in [
        source.replace(
            "contextPopover=`card-${e.id}`",
            "contextPopover=`other-${e.id}`",
        ),
        source.replace(
            "button popovertarget=`inner-${e.id}`",
            "button popovertarget=`card-${e.id}`",
        ),
        source.replace("action=\"hide\"", "action=\"show\""),
    ] {
        let plan = contract::compile(&mutation).unwrap();
        let mut h = Host::new(&plan);
        h.apply(&Op::Open("/"));
        assert!(h.apply(&Op::Present).contains("UIKit requires"));
    }
    let plan = contract::compile(source).unwrap();
    let mut h = Host::new(&plan);
    let opened = h.apply(&Op::Open("/"));
    let taken = h.apply(&Op::Present);
    assert!(taken.starts_with("taken"), "{opened}, {taken}");
    let root = h.node("root");
    let opener = h.node("opener");
    let inner = h.node("inner");
    let trip = h.node("Trip");
    for (card, saved) in [
        ("Lake", false),
        ("Lake", true),
        ("City", false),
        ("Lake", true),
    ] {
        let id = h.node(card);
        assert_eq!(h.scene.row::<ContextMenu>(id).unwrap().0.target, root);
        assert_eq!(h.scene.row::<Invocation>(opener).unwrap().0.target, inner);
        let target = Target::new(
            h.scene.header.revision,
            id,
            h.scene.item(id).unwrap().node.generation,
        );
        assert_eq!(
            h.engine.post(Event::Native {
                target,
                kind: NativeEvent::Contextmenu,
                request: 0,
                value: String::new()
            }),
            Verdict::Queued
        );
        assert_eq!(h.engine.run(), Verdict::Accepted);
        let before = h.scene.header.revision;
        let applied = h.apply(&Op::Present);
        // A repeated aim needs no revision. The host still presents the menu.
        if h.scene.header.revision == before {
            assert_eq!(applied, "Ok(None) None");
            assert!(saved);
        } else {
            assert!(applied.starts_with("taken"), "{card} {saved} {applied}");
        }
        assert_eq!(
            h.scene.row::<Authored>(trip).unwrap().0.state & exact_scene::state::CHECKED != 0,
            saved
        );
        if card == "Lake" && !saved {
            h.apply(&Op::Press("Trip"));
            assert!(h.apply(&Op::Present).starts_with("taken"));
        }
    }
}

#[test]
fn bar_menu_resolves_sibling_radio_groups_in_the_opening_visit() {
    use crate::failure_tests::{Host, Op};
    let source = r#"routes nav:
  home "/"
  detail "/detail"
component App:
  state selected = "automatic"
  action choose(value: string):
    selected = value
  action next:
    nav = push(nav, "/detail")
  view:
    main:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Page"
            button popovertarget=`options-${e.id}` testId="open":
              text "Options"
          column id=`options-${e.id}` popover="auto" role="menu" testId="menu":
            button popovertarget=`scroll-${e.id}` role="menuitem" aria-haspopup="menu" testId="scroll":
              text "Scroll"
              text "›" aria-hidden=true
            button popovertarget=`area-${e.id}` role="menuitem" aria-haspopup="menu" testId="area":
              text "Safe area"
          column id=`scroll-${e.id}` popover="auto" role="menu" testId="scroll-menu":
            button press=choose("primary") popovertarget=`options-${e.id}` popovertargetaction="hide" role="menuitemradio" aria-checked=(selected == "primary") testId="primary":
              text "Primary"
          column id=`area-${e.id}` popover="auto" role="menu" testId="area-menu":
            button press=choose("enabled") popovertarget=`options-${e.id}` popovertargetaction="hide" role="menuitemradio" aria-checked=(selected == "enabled") testId="enabled":
              text "Enabled"
          button press=next testId="next":
            text "Next"
"#;
    for invalid in [
        source.replace(
            "button popovertarget=`area-",
            "button popovertarget=`scroll-",
        ),
        source.replace("id=`area-", "id=`options-"),
        source.replace(
            "popovertarget=`options-${e.id}` popovertargetaction",
            "popovertarget=`scroll-${e.id}` popovertargetaction",
        ),
        source.replace(
            "button popovertarget=`area-",
            "button popovertarget=`options-",
        ),
    ] {
        let plan = contract::compile(&invalid).unwrap();
        let mut h = Host::new(&plan);
        h.apply(&Op::Open("/"));
        assert!(h.apply(&Op::Present).contains("UIKit requires"));
    }
    let plan = contract::compile(source).unwrap();
    let mut h = Host::new(&plan);
    let opened = h.apply(&Op::Open("/"));
    let taken = h.apply(&Op::Present);
    assert!(taken.starts_with("taken"), "{opened}, {taken}");
    for (button, menu) in [
        ("open", "menu"),
        ("scroll", "scroll-menu"),
        ("area", "area-menu"),
    ] {
        let id = h.node(button);
        let target = h.node(menu);
        assert_eq!(
            h.scene.row::<exact_scene::Invocation>(id).unwrap().0.target,
            target
        );
    }
    let enabled = h.node("enabled");
    for expected in [false, true] {
        let state = h
            .scene
            .row::<exact_scene::Authored>(enabled)
            .unwrap()
            .0
            .state;
        assert_eq!(state & exact_scene::state::CHECKED != 0, expected);
        if !expected {
            h.apply(&Op::Press("enabled"));
            assert!(h.apply(&Op::Present).starts_with("taken"));
        }
    }
    h.apply(&Op::Press("next"));
    assert!(h.apply(&Op::Present).starts_with("taken"));
    let mut children = 0;
    for id in h.scene.all_reading_order() {
        if let Some((part, _)) = h.scene.row::<exact_scene::DialogPart>(id) {
            if let Some((binding, _)) = h.scene.row::<exact_scene::Invocation>(id) {
                assert_eq!(h.scene.parent(part.owner), h.scene.parent(binding.target));
                children += 1;
            }
        }
    }
    assert_eq!(children, 4);
}

#[test]
fn button_invocations_open_and_dismiss_an_ordinary_uikit_popover() {
    use crate::failure_tests::{Host, Op};
    let plan = contract::compile(
        r#"component App:
  view:
    main:
      button "Open" popovertarget="details" testId="open"
      column id="details" popover="auto" width=240 height=120 testId="details":
        text "Details"
        button "Done" popovertarget="details" popovertargetaction="hide" testId="close"
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    let opened = host.apply(&Op::Open("/"));
    let taken = host.apply(&Op::Present);
    assert!(taken.starts_with("taken"), "{opened}, {taken}");
    let details = host.node("details");
    assert_eq!(
        host.scene
            .row::<exact_scene::Dialog>(details)
            .unwrap()
            .0
            .kind,
        3
    );
    for (id, command) in [("open", "toggle-popover"), ("close", "hide-popover")] {
        let button = host.node(id);
        let row = host.scene.row::<exact_scene::Invocation>(button).unwrap().0;
        assert_eq!(row.target, details);
        assert_eq!(row.command, exact_scene::native_command(command).unwrap());
    }
}

#[test]
fn page_button_opens_the_menu_beside_it_and_routes_the_choice() {
    use crate::failure_tests::{Host, Op};
    use exact_engine_api::*;
    use exact_scene::{Authored, DialogPart, Invocation, NativeEvent, Role, Target};
    let source = r#"component App:
  state picked = "First"
  action pick(value: string):
    picked = value
  view:
    main:
      row:
        button popovertarget="picker" testId="open":
          text "Choose"
        column id="picker" popover="auto" role="menu" testId="menu":
          for a in ["First", "Second"] key=a:
            button press=pick(a) popovertarget="picker" popovertargetaction="hide" role="menuitemradio" aria-checked=(a == picked) testId=a:
              text a
      text picked testId="picked"
"#;
    for invalid in [
        source.replace(
            "        button popovertarget=",
            "        button \"More\" popovertarget=\"picker\"\n        button popovertarget=",
        ),
        source.replace("        column id=", "      row:\n        column id="),
        source.replace("action=\"hide\"", "action=\"show\""),
    ] {
        let plan = contract::compile(&invalid).unwrap();
        let mut h = Host::new(&plan);
        h.apply(&Op::Open("/"));
        assert!(
            h.apply(&Op::Present).contains("UIKit requires"),
            "{invalid}"
        );
    }
    let plan = contract::compile(source).unwrap();
    let mut h = Host::new(&plan);
    let opened = h.apply(&Op::Open("/"));
    let taken = h.apply(&Op::Present);
    assert!(taken.starts_with("taken"), "{opened}, {taken}");
    let (open, menu, second) = (h.node("open"), h.node("menu"), h.node("Second"));
    let invocation = h.scene.row::<Invocation>(open).unwrap().0;
    assert_eq!(invocation.target, menu);
    assert_eq!(
        invocation.command,
        exact_scene::native_command("toggle-popover").unwrap()
    );
    assert_eq!(h.scene.role(menu), Some(Role::Menu));
    let target = |id| {
        Target::new(
            h.scene.header.revision,
            id,
            h.scene.item(id).unwrap().node.generation,
        )
    };
    assert!(h.scene.accepts_target(&target(open)));
    assert_eq!(h.scene.row::<DialogPart>(second).unwrap().0.owner, menu);
    let checked = |h: &Host| {
        h.scene.row::<Authored>(second).unwrap().0.state & exact_scene::state::CHECKED != 0
    };
    assert!(!checked(&h));
    assert_eq!(
        h.engine.post(Event::Native {
            target: target(second),
            kind: NativeEvent::Activate,
            request: 0,
            value: String::new(),
        }),
        Verdict::Queued
    );
    assert_eq!(h.engine.run(), Verdict::Accepted);
    assert!(h.apply(&Op::Present).starts_with("taken"));
    assert!(checked(&h));
}

#[test]
fn removing_the_last_action_leaves_a_live_page_with_an_empty_menu() {
    use crate::failure_tests::{Host, Op};
    let plan = contract::compile(
        r#"component App:
  state done = false
  action finish:
    done = true
  view:
    main:
      button "More" popovertarget="choices"
      column id="choices" popover="auto" role="menu":
        view role="separator" testId="line"
        if !done:
          button role="menuitem" press=finish popovertarget="choices" popovertargetaction="hide" testId="last" aria-label="Finish":
            image "symbol:checkmark"
            text "Done"
            text "Save changes"
        hr testId="rule"
      hr testId="outside"
      text (done ? "Saved" : "Ready") testId="status"
"#,
    ).unwrap();
    let mut h = Host::new(&plan);
    h.apply(&Op::Open("/"));
    let first = h.apply(&Op::Present);
    assert!(first.starts_with("taken"), "{first}");
    for line in ["line", "rule"] {
        let node = h.node(line);
        assert_eq!(h.scene.role(node), Some(exact_scene::Role::Separator));
    }
    let outside = h.node("outside");
    assert!(h.scene.row::<exact_scene::Authored>(outside).is_none());
    let last = h.node("last");
    assert_eq!(h.scene.name(last).as_deref(), Some("Finish"));
    h.apply(&Op::Press("last"));
    assert!(h.apply(&Op::Present).starts_with("taken"));
    let status = h.node("status");
    assert_eq!(h.scene.row::<exact_scene::Text>(status).unwrap().1, "Saved");
}
