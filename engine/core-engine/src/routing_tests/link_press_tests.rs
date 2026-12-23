use super::*;

#[test]
fn an_invalid_window_url_refuses_the_link_or_the_whole_command_turn() {
    let plan = contract::compile(
        r#"routes nav:
  home "/"
  item "/item/:id" window=reuse
component App:
  state url = "/item/1?a=1&a=2"
  action visit:
    nav = push(nav, "/item/2")
    openWindow(url)
  view:
    column:
      link "Link" href=url window="auto" testId="link"
      button "Command" press=visit testId="command"
"#,
    )
    .unwrap();
    let (mut h, _) = host(&plan);
    for (id, verdict) in [
        ("link", Verdict::AppRefused),
        ("command", Verdict::CommitRefused),
    ] {
        let node = h.node(id);
        assert_eq!(h.engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(h.engine.run(), verdict, "{id}");
        assert_eq!(h.engine.url(), "/");
        assert!(h.engine.take_window_intents().is_empty());
    }
}

#[test]
fn pressing_an_internal_link_uses_the_nearest_navigate_handler_or_the_router() {
    let open = |target_id: Option<&str>, reuse| {
        Some(WindowIntent::Open {
            url: "/item/1".into(),
            target_id: target_id.map(str::to_owned),
            reuse,
            issued_epoch: 0,
        })
    };
    let named = |in_place| {
        if cfg!(exact_host_appkit) {
            ("/", open(Some("exact:window:editor"), true))
        } else {
            (in_place, None)
        }
    };
    for (binding, target, (expected, window)) in [
        ("", "", ("/item/1", None)),
        ("navigate=follow", r#"target="_self""#, ("/item/2", None)),
        (
            "navigate=follow",
            r#"target="_blank""#,
            ("/", open(None, false)),
        ),
        ("", r#"target="_TOP""#, ("/item/1", None)),
        ("navigate=follow", r#"target="_parent""#, ("/item/2", None)),
        ("", r#"target="editor""#, named("/item/1")),
        ("navigate=follow", r#"target="editor""#, named("/item/2")),
        ("", "target=editor", named("/item/1")),
        ("", "target=reserved", ("/item/1", None)),
    ] {
        let plan = contract::compile(&format!(
            r#"routes nav:
  home "/"
  item "/item/:id"
component App:
  state editor = "editor"
  state reserved = "window-2"
  action follow(url: string):
    nav = push(nav, "/item/2")
  view:
    main navigationKey=`${{top(nav).id}}` {binding}:
      link "Item" href="/item/1" testId="item" {target}
"#
        ))
        .unwrap();
        let (mut h, _) = host(&plan);
        let node = h.node("item");
        let case = format!("{binding} {target}");
        assert_eq!(h.engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(h.engine.run(), Verdict::Accepted, "{case}");
        assert_eq!(h.engine.url(), expected, "{case}");
        assert_eq!(h.engine.take_window_intents(), window.as_slice(), "{case}");
    }
}

/// The build decides from the plan whether this host may open another window. That answer
/// must match what a link does here (LLP 1212.003 D2).
#[cfg(exact_native)]
#[test]
fn a_plan_opens_windows_by_link_only_when_a_followed_link_requests_one() {
    use exact_core_plan::native_tables::{plan_uses_scene_links, plan_uses_window_links};
    use exact_scene::{NativeEvent, Target};
    let mut opened = 0;
    for navigate in ["", "navigate=follow"] {
        for target in [
            "",
            r#"target="""#,
            r#"target="_self""#,
            r#"target="_PARENT""#,
            r#"target="_top""#,
            r#"target="_blank""#,
            r#"target="_BLANK""#,
            r#"target="editor""#,
            r#"window="auto""#,
            r#"window="reuse""#,
            r#"window="new""#,
        ] {
            let link = format!(r#"link "Item" href="/item/1" testId="item" {target}"#);
            // A component used twice has one declaration, with no parent in the plan.
            for (view, shared) in [
                (link.clone(), String::new()),
                (
                    "Shared()\n      Shared(id=\"item\")".into(),
                    format!(
                        "component Shared(id: string = \"other\"):\n  view:\n    {}\n",
                        link.replace(r#"testId="item""#, "testId=id")
                    ),
                ),
            ] {
                let plan = contract::compile(&format!(
                    r#"routes nav:
  home "/"
  item "/item/:id"
component App:
  action follow(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=`${{top(nav).id}}` {navigate}:
      {view}
{shared}"#
                ))
                .unwrap();
                let (mut h, _) = host(&plan);
                let node = h.node("item");
                let generation = h.scene.item(node).unwrap().node.generation;
                let event = Event::Native {
                    target: Target::new(h.scene.header.revision, node, generation),
                    kind: NativeEvent::Navigate,
                    request: 0,
                    value: "/item/1".into(),
                };
                let case = format!("{navigate} {target} {view}");
                assert_eq!(h.engine.post(event), Verdict::Queued, "{case}");
                assert_eq!(h.engine.run(), Verdict::Accepted, "{case}");
                let opens = !h.engine.take_window_intents().is_empty();
                let predicted = if cfg!(exact_host_appkit) {
                    plan_uses_window_links(&plan)
                } else {
                    plan_uses_scene_links(&plan)
                };
                assert_eq!(predicted, opens, "{case}");
                opened += usize::from(opens);
            }
        }
    }
    assert!(opened > 0);
}
