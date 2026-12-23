use super::*;

#[test]
fn native_panes_default_to_automatic_and_can_return_to_authored_layout() {
    for (options, native) in [
        ("", true),
        (r#"data-safe-area-adjustment="automatic""#, true),
        (r#"data-pane-layout="automatic""#, true),
        (r#"data-pane-layout="css""#, false),
        (r#"data-pane-layout="unsupported""#, false),
    ] {
        let source = r#"
routes nav:
  home "/"
component App:
  view:
    main navigationKey=`${top(nav).id}` viewport-fit="auto":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          column hatch="arranged-panes" OPTIONS testId="pair":
            scroll flex=1 min-height=0:
              text "First"
            scroll flex=1 min-height=0:
              text "Second"
"#;
        let plan = compile(&source.replace("OPTIONS", options));
        let mut e = CoreEngine::new(&plan, 1, host(sample_at(951., 669.).viewport())).unwrap();
        e.open("/").unwrap();
        let mut s = Snapshot::default();
        sync_snapshot(&mut e, &mut s);
        let binding = s.row::<exact_scene::NativeViewData>(node_id(&mut e, "pair"));
        assert_eq!(binding.is_some(), native, "{options:?}");
    }
}

#[test]
fn measured_pane_starts_in_its_own_controller_below_a_toolbar() {
    let plan = compile(
        r#"
routes nav:
  home "/"
component App:
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigationBack="goBack" viewport-fit="cover" interactive-widget="resizes-visual" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 padding-left=24:
          column height=138
          column hatch="arranged-panes" data-pane-layout="split" testId="pair" flex=1 min-height=0 display="flex" flex-direction="row":
            scroll testId="pane" flex=1 min-width=0:
              text "First"
            scroll testId="peer" position="absolute" top=0 left=0 width=464 height=531 box-sizing="border-box":
              text "Second"
"#,
    );
    let window = sample_at(951., 669.);
    let mut e = CoreEngine::new(&plan, 1, host(window.viewport())).unwrap();
    e.open("/").unwrap();
    let mut s = Snapshot::default();
    sync_snapshot(&mut e, &mut s);
    let pane = mounted(&mut e, &s, "pane");
    let before = node_frame(&mut e, &s, "pane");
    let report = OwnerSample {
        width: 464.,
        height: 531.,
        cover: 1,
        safe_area: SafeAreaInsets {
            left: 16.,
            bottom: 34.,
            ..Default::default()
        },
    };
    for (overlap, expected) in [
        (0., Verdict::Accepted),
        (264., Verdict::Idle),
        (0., Verdict::Idle),
    ] {
        assert_eq!(
            e.update_owner_with_keyboard(pane, Some(report), overlap),
            expected
        );
        sync_snapshot(&mut e, &mut s);
        assert_eq!(node_frame(&mut e, &s, "pair"), (24., 138., 927., 531.));
        assert_eq!(node_frame(&mut e, &s, "pane"), (0., 0., 464., 531.));
        assert_eq!(e.local_safe_area(pane).unwrap().bottom, 34.);
        let terms = e.scroll_terms(s.header.revision, pane.node).unwrap();
        assert_eq!(terms.keyboard.bottom, overlap);
    }
    assert_eq!(e.update_owner(pane, None), Verdict::Accepted);
    sync_snapshot(&mut e, &mut s);
    assert_eq!(node_frame(&mut e, &s, "pane"), before);

    // The solver can reuse the peer's entire box when only its owner changes.
    let peer = mounted(&mut e, &s, "peer");
    let authored = (-24., -138., 464., 531.);
    assert_eq!(node_frame(&mut e, &s, "peer"), authored);
    for (sample, frame) in [(Some(report), (0., 0., 464., 531.)), (None, authored)] {
        assert_eq!(e.update_owner(peer, sample), Verdict::Accepted);
        sync_snapshot(&mut e, &mut s);
        assert_eq!(node_frame(&mut e, &s, "peer"), frame);
    }
}

#[test]
fn duo_fitted_pane_measures_content_independently_of_the_allocation() {
    let (mut e, mut s) = panes();
    let mut viewport = sample_at(466., 678.);
    viewport.preferences = 1 << 31;
    assert_eq!(e.resize_with_sample(viewport), Verdict::Accepted);
    e.open("/safe-areas/panes").unwrap();
    sync_snapshot(&mut e, &mut s);
    let container = node_id(&mut e, "panes-arrangement");
    let payload = &s.row::<exact_scene::NativeViewData>(container).unwrap().1;
    assert!(payload.contains(r#""pane-layout":"vertical-fit""#));
    let pane = mounted(&mut e, &s, "panes-bottom");
    // Start with an equal split, then resize the child before UIKit can
    // report its next allocation. Only the content should constrain the fit.
    for (press, requested, allocated) in [
        (false, 200, 339.),
        (false, 200, 234.),
        (true, 250, 234.),
        (false, 250, 284.),
        (true, 200, 284.),
        (false, 200, 234.),
    ] {
        let report = OwnerSample {
            width: 466.,
            height: allocated,
            cover: 1,
            safe_area: SafeAreaInsets {
                right: 84.,
                bottom: 34.,
                ..Default::default()
            },
        };
        assert!(matches!(
            e.update_owner(pane, Some(report)),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut e, &mut s);
        if press {
            let node = node_id(&mut e, &format!("panes-{requested}"));
            assert_eq!(
                e.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(e.run(), Verdict::Accepted);
            sync_snapshot(&mut e, &mut s);
        }
        assert_eq!(node_frame(&mut e, &s, "panes-bottom").3, allocated);
        assert_eq!(
            node_frame(&mut e, &s, "panes-bottom-content"),
            (0., 0., 382., requested as f32)
        );
        assert_eq!(e.update_owner(pane, Some(report)), Verdict::Idle);
    }
}
