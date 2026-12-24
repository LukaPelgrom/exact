use super::*;

#[test]
fn reader_policy_and_height_follow_the_shown_frame() {
    use exact_scene::Target;
    let plan = contract::compile(
        "component App:\n  view:\n    iframe \"/message.html\" sandbox=\"\" width=240\n",
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 12, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    let node = scene.tables().roots[0];
    let row = scene.item(node).unwrap().node;
    let target = Target::new(scene.header.revision, node, row.generation);
    let resource = engine.webview_policy(12, target).unwrap();
    assert_eq!(resource, 1);
    #[cfg(exact_native)]
    {
        assert!(engine.webview_source_matches(12, target, "/message.html"));
        assert!(!engine.webview_source_matches(12, target, "/old.html"));
    }
    assert_eq!(engine.webview_policy(13, target), None);
    for stale in [
        Target::new(target.revision, node, row.generation + 1),
        Target::new(0, node, row.generation),
    ] {
        assert_eq!(engine.webview_policy(12, stale), None);
        assert!(!engine.webview_size(12, stale, resource, 240., 600.));
    }
    assert!(!engine.webview_size(12, target, resource + 1, 240., 600.));
    assert!(!engine.webview_size(12, target, resource, 140., 600.));
    assert!(!engine.webview_size(12, target, resource, 240., f32::NAN));
    assert!(engine.take_revision().unwrap().is_none());
    for height in [410., 92.] {
        assert!(engine.webview_size(12, target, resource, 240., height));
        let shown = received(&mut engine, &mut scene);
        assert_eq!(scene.item(node).unwrap().node.height, height);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    }
}

#[cfg(feature = "document-reader")]
#[test]
fn seeded_reader_size_cannot_follow_a_replaced_source_at_the_same_width() {
    let plan = contract::compile(
        r#"component App:
  state message = "data:text/html,First"
  action replace:
    message = "data:text/html,Other"
  view:
    column width=240:
      button "Replace" press=replace
      iframe src=message sandbox="" width=240
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 12, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    let row = scene.item(scene.tables().roots[0]).unwrap();
    let (button, node) = (row.children[0], row.children[1]);
    assert!(engine.webview_grant(button).is_none());
    let (before, resource, first) = engine.webview_grant(node).unwrap();
    assert_eq!(&*first, "data:text/html,First");
    assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(!engine.webview_size_for_source(12, before, resource, &first, 240., 350.));
    // A source-only change can leave the painted revision untouched.
    if let Some(revision) = engine.take_revision().unwrap() {
        scene.apply(&revision).unwrap();
        assert_eq!(
            engine.acknowledge(receipt(revision.header)),
            Verdict::Accepted
        );
    }
    let (now, same, next) = engine.webview_grant(node).unwrap();
    assert_eq!(resource, same);
    assert_eq!(&*next, "data:text/html,Other");
    assert!(!engine.webview_size_for_source(12, now, resource, &first, 240., 350.));
    assert!(engine.webview_size_for_source(12, now, resource, &next, 240., 120.));
    let _ = received(&mut engine, &mut scene);
    assert_eq!(scene.item(node).unwrap().node.height, 120.);
}

#[cfg(feature = "document-reader")]
#[test]
fn seeded_reader_messages_require_the_live_source_and_fit_the_byte_limit() {
    let plan = contract::compile(
        r#"component App:
  state label = "Initial"
  action received(payload):
    label = payload
  view:
    column:
      text label
      iframe src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=received width=240
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 12, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    let root = scene.item(scene.tables().roots[0]).unwrap();
    let (label, page) = (root.children[0], root.children[1]);
    let (target, site, source) = engine.webview_grant(page).unwrap();
    let boundary = "é".repeat(2048);
    for (session, key, src, value) in [
        (13, site, &*source, "Session"),
        (12, site + 1, &*source, "Site"),
        (12, site, "/other/index.html", "Source"),
        (12, site, &*source, &format!("{boundary}x")),
    ] {
        engine
            .webview_message(session, target, key, src, value)
            .unwrap();
        assert!(
            engine.take_revision().unwrap().is_none(),
            "session {session}, site {key}, src {src}, {} bytes",
            value.len()
        );
    }
    engine
        .webview_message(12, target, site, &source, &boundary)
        .unwrap();
    let _ = received(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(label).unwrap().1, boundary);
}

#[cfg(all(exact_native, exact_host_appkit))]
#[test]
fn reader_link_reports_the_destination_without_navigating_the_app() {
    use exact_engine_api::ShownInputs;
    use exact_scene::NativeEvent;
    let plan = contract::compile(
        r#"component App
  state last = ""
  state message = "data:text/html,Hello"
  action replace
    message = "data:text/html,Other"
  action went(e: FrameNavigation)
    last = `${e.url}|${e.destination}|${e.navigationId}|${e.navigationType}|${e.loading}|${e.partitioned}`
    preventDefault()
    openURL(e.destination)
  view
    column
      iframe src=message sandbox="" navigate=went width="100%"
      text last
      button "Next" press=replace
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 12, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    let row = scene.item(scene.tables().roots[0]).unwrap();
    let (page, label, button) = (row.children[0], row.children[1], row.children[2]);
    let (target, _, _) = engine.webview_grant(page).unwrap();
    let url = "https://example.com/mail?q=1#reply";
    let event = |target| Event::Native {
        target,
        kind: NativeEvent::Navigate,
        request: 7,
        value: url.into(),
    };
    let identity = engine.shown_identity();
    assert_eq!(
        engine.post_shown(identity, target.revision, target.generation, event(target)),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let shown = received(&mut engine, &mut scene);
    assert_eq!(
        scene.row::<Text>(label).unwrap().1,
        format!("about:blank|{url}|7|push|false|false")
    );
    assert_eq!(engine.url(), "/");
    assert!(engine.take_host_commands().is_empty());
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    assert_eq!(
        engine.take_acknowledged_host_commands(shown),
        [exact_core_engine::HostCommand::OpenUrl(url.into())]
    );
    // The delegate still displays the first document while the next one awaits projection.
    let (target, _, _) = engine.webview_grant(page).unwrap();
    assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(
        engine.post_shown(identity, target.revision, target.generation, event(target)),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Dropped);
    assert!(engine.take_host_commands().is_empty());
}
