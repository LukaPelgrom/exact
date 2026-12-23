use super::*;

const ROUTE_SCROLL: &str = r#"
routes nav:
  home "/"
style Flush:
  padding-right=0
style Ordinary:
  background-color="white"
component App:
  state custom = false
  action toggle:
    custom = !custom
  view:
    main navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationScroll="photos" position="absolute" inset=0 testId="owner":
          scroll id="photos" testId="port" width="100%" height=300 class=(custom ? Flush : Ordinary):
            column padding-left=26 padding-right=26:
              view testId="cards" height=500
          scroll id="other" testId="other" height=80:
            view width=900 height=60
          button "Toggle" testId="toggle" press=toggle
"#;

fn as_list(source: &str, style: &str) -> String {
    source
        .replace(
            "scroll id=\"photos\"",
            &format!(r#"list listStyle="{style}" id="photos""#),
        )
        .replace("column padding-left=26 padding-right=26:", "section:")
        .replace("view testId=", "row testId=")
}

#[test]
fn dynamic_fit_keeps_primary_and_grouped_documents_inside_the_same_safe_width() {
    let source = ROUTE_SCROLL
        .replace(
            r#"viewport-fit="cover""#,
            r#"viewport-fit=(custom ? "cover" : "auto")"#,
        )
        .replace("class=(custom ? Flush : Ordinary)", "padding-top=9");
    let grouped = as_list(&source, "plain");
    for (source, column) in [
        (&source, Column::Web),
        (&source, Column::Ios),
        (&grouped, Column::Ios),
    ] {
        let plan = compile(source);
        let mut inputs = host(sample_at(412., 678.).viewport());
        inputs.column = column;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let port = node_id(&mut engine, "port");
        for (index, cover) in [0, 1, 0, 1].into_iter().enumerate() {
            if index > 0 {
                press_toggle(&mut engine);
                sync_snapshot(&mut engine, &mut scene);
            }
            let mut sample = OwnerSample {
                width: 412.,
                height: 678.,
                cover,
                safe_area: SafeAreaInsets::default(),
            };
            sample.safe_area.left = 17.;
            sample.safe_area.right = 13.;
            assert!(matches!(
                engine.update_owner(owner, Some(sample)),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            let p = engine
                .scroll_clearance(scene.header.revision, port)
                .unwrap();
            let sides = if cover == 1 { [17., 13.] } else { [0., 0.] };
            assert_eq!([p.credit.left, p.credit.right], sides);
            assert_eq!([p.padding.left, p.padding.right], sides);
            assert_eq!(p.padding.top, 9.);
            assert_eq!(
                node_frame(&mut engine, &scene, "port").2 - sides[0] - sides[1],
                382.
            );
        }
    }
}

#[test]
fn named_route_scroll_pays_local_sides_without_widening_the_document() {
    let plan = compile(ROUTE_SCROLL);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(636., 440.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let port = node_id(&mut engine, "port");
    let other = node_id(&mut engine, "other");
    for (left, right, toggle, paid) in [
        (0., 62., false, 62.),
        (0., 62., true, 0.),
        (18., 42., false, 0.),
        (18., 42., true, 42.),
        (0., 0., false, 0.),
    ] {
        if toggle {
            press_toggle(&mut engine);
        } else {
            let sample = OwnerSample {
                width: 636.,
                height: 440.,
                cover: 1,
                safe_area: SafeAreaInsets {
                    left,
                    right,
                    top: 78.,
                    bottom: 21.,
                },
            };
            assert!(matches!(
                engine.update_owner(owner, Some(sample)),
                Verdict::Accepted | Verdict::Idle
            ));
        }
        sync_snapshot(&mut engine, &mut scene);
        let clearance = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap();
        assert_eq!(
            [clearance.credit.left, clearance.credit.right],
            [left, paid]
        );
        assert_eq!([clearance.padding.top, clearance.padding.bottom], [0., 0.]);
        assert_eq!(node_frame(&mut engine, &scene, "port").2, 636.);
        assert_eq!(
            node_frame(&mut engine, &scene, "cards").2,
            636. - 52. - left - paid
        );
        let secondary = engine
            .scroll_clearance(scene.header.revision, other)
            .unwrap();
        assert_eq!([secondary.padding.left, secondary.padding.right], [0., 0.]);
    }
}

#[test]
fn named_route_scroll_keeps_vertical_overflow_and_leaves_other_policies_to_the_app() {
    let plain = ROUTE_SCROLL.replace("class=(custom ? Flush : Ordinary)", "EXTRA");
    let scroll = |attrs: &str| plain.replace("EXTRA", attrs);
    let local = |policy: &str, attrs: &str| {
        scroll(attrs)
            .replace(r#"viewport-fit="cover""#, "")
            .replace(r#"testId="owner""#, &format!(r#"testId="owner" {policy}"#))
    };
    for (source, expected) in [
        (scroll(""), [30., 62.]),
        (scroll("padding-top=7 padding-bottom=13"), [30., 62.]),
        (scroll("padding-left=5"), [5., 62.]),
        (scroll("padding-inline=9"), [9., 9.]),
        (scroll(r#"overflow-x="hidden""#), [30., 62.]),
        (scroll(r#"overflow-x="clip" overflow-y="auto""#), [30., 62.]),
        (scroll(r#"overflow="hidden auto""#), [30., 62.]),
        (scroll(r#"overflow-y="auto""#), [30., 62.]),
        (
            scroll("class=Ordinary")
                .replace(r#"background-color="white""#, r#"overflow-x="hidden""#),
            [30., 62.],
        ),
        (
            scroll(r#"class=Ordinary overflow-x="hidden""#)
                .replace(r#"background-color="white""#, r#"overflow="auto""#),
            [30., 62.],
        ),
        (
            ROUTE_SCROLL.replace(
                "class=(custom ? Flush : Ordinary)",
                r#"overflow-x="hidden" class=(custom ? Flush : Ordinary)"#,
            ),
            [30., 62.],
        ),
        (scroll(r#"overflow-x="scroll""#), [0., 0.]),
        (scroll(r#"overflow="auto""#), [0., 0.]),
        (
            scroll("class=Ordinary").replace(r#"background-color="white""#, r#"overflow-x="auto""#),
            [0., 0.],
        ),
        (
            local(
                r#"-exact-safe-area-ignore="container left right""#,
                "padding-right=0",
            ),
            [30., 0.],
        ),
        (local(r#"-exact-safe-area="none""#, ""), [30., 62.]),
        (local(r#"-exact-safe-area-ignore="none""#, ""), [0., 0.]),
        (local(r#"-exact-safe-area-ignore="keyboard""#, ""), [0., 0.]),
        (scroll("").replace(r#"viewport-fit="cover""#, ""), [0., 0.]),
        (
            scroll("").replace(
                r#"navigationScroll="photos""#,
                r#"navigationScroll="other""#,
            ),
            [0., 0.],
        ),
    ] {
        let plan = compile(&source);
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(636., 440.).viewport())).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let sample = OwnerSample {
            width: 636.,
            height: 440.,
            cover: 1,
            safe_area: SafeAreaInsets {
                left: 30.,
                right: 62.,
                top: 78.,
                bottom: 21.,
            },
        };
        assert!(matches!(
            engine.update_owner(owner, Some(sample)),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        let port = node_id(&mut engine, "port");
        let p = engine
            .scroll_clearance(scene.header.revision, port)
            .unwrap()
            .padding;
        assert_eq!([p.left, p.right], expected, "{source}");
        if source.contains("padding-top=7") {
            assert_eq!([p.top, p.bottom], [7., 13.]);
            assert_eq!(node_frame(&mut engine, &scene, "port").3, 300.);
        }
    }
}

#[test]
fn route_can_cover_its_own_sides_in_an_automatic_window() {
    let source = ROUTE_SCROLL
        .replace(r#"viewport-fit="cover""#, "")
        .replace(
            r#"testId="owner""#,
            r#"testId="owner" -exact-safe-area-ignore=(custom ? "none" : "container left right")"#,
        )
        .replace("class=(custom ? Flush : Ordinary)", "");
    let grouped = as_list(&source, "inset-grouped");
    for (source, gutter) in [(grouped, 20.), (source, 26.)] {
        let plan = compile(&source);
        let mut engine = uikit(&plan, host(sample_at(364., 669.).viewport()));
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let port = node_id(&mut engine, "port");
        let sample = OwnerSample {
            width: 364.,
            height: 669.,
            cover: 0,
            safe_area: SafeAreaInsets {
                right: 84.,
                ..Default::default()
            },
        };
        assert_eq!(
            engine.update_controller(owner, sample, None, [20., 20.]),
            Verdict::Accepted
        );
        for (step, right) in [84., 0., 84.].into_iter().enumerate() {
            if step != 0 {
                press_toggle(&mut engine);
            }
            sync_snapshot(&mut engine, &mut scene);
            let p = engine
                .scroll_clearance(scene.header.revision, port)
                .unwrap();
            assert_eq!(node_frame(&mut engine, &scene, "port").2, 280. + right);
            assert_eq!([p.padding.right, p.credit.right], [right; 2]);
            assert_eq!(
                node_frame(&mut engine, &scene, "cards").2,
                280. - 2. * gutter
            );
        }
    }
}

#[test]
fn extending_a_nested_panel_credits_only_the_exposed_side_of_its_list() {
    let source = r#"
routes nav:
  home "/"
style Results:
  -exact-safe-area-ignore="container right"
component App:
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` navigationScroll="results" position="absolute" inset=0 testId="owner" -exact-safe-area-ignore="keyboard":
          column flex=1 class=Results:
            column flex=1:
              list id="results" listStyle="inset-grouped" flex=1 min-height=0 testId="port":
                section:
                  row height=52 testId="card"
          list listStyle="inset-grouped" height=120 testId="sibling":
            section:
              row height=52 testId="other"
"#;
    let plan = compile(source);
    let mut engine = uikit(&plan, host(sample_at(400., 669.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let original = node_frame(&mut engine, &scene, "card");
    for (left, right) in [(36., 84.), (120., 0.), (0., 120.)] {
        let sample = OwnerSample {
            width: 400.,
            height: 669.,
            cover: 0,
            safe_area: SafeAreaInsets {
                left,
                right,
                ..Default::default()
            },
        };
        assert_eq!(
            engine.update_controller(owner, sample, None, [20., 20.]),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            engine.update_controller(owner, sample, None, [20., 20.]),
            Verdict::Idle
        );
        for (port, row, paid) in [("port", "card", right), ("sibling", "other", 0.)] {
            let id = node_id(&mut engine, port);
            let p = engine.scroll_clearance(scene.header.revision, id).unwrap();
            assert_eq!(node_frame(&mut engine, &scene, port).2, 280. + paid);
            assert_eq!(
                [p.padding.left, p.padding.right, p.credit.right],
                [0., paid, paid]
            );
            assert_eq!(node_frame(&mut engine, &scene, row).2, 240.);
        }
    }
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_frame(&mut engine, &scene, "card"), original);
    let port = node_id(&mut engine, "port");
    let p = engine
        .scroll_clearance(scene.header.revision, port)
        .unwrap();
    assert_eq!([p.padding.right, p.credit.right], [0.; 2]);
}

#[test]
fn only_the_primary_grouped_list_takes_the_title_gap() {
    for (binding, lead, initial, toggled) in [
        ("", "", [0., 35.], [0., 35.]),
        ("", "view height=12", [35., 35.], [35., 35.]),
        #[cfg(exact_native)]
        (
            "",
            "header:\n            text \"Places\" role=\"heading\" aria-level=1",
            [0., 35.],
            [0., 35.],
        ),
        #[cfg(exact_native)]
        (
            r#"navigationScroll=(custom ? "left" : "right")"#,
            "",
            [35., 0.],
            [0., 35.],
        ),
    ] {
        let source = r#"
routes nav:
  home "/"
component App:
  state custom = false
  action toggle:
    custom = !custom
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` BIND position="absolute" inset=0 testId="owner":
          LEAD
          column height=220:
            list id="left" listStyle="inset-grouped" height=200 testId="left":
              section testId="a":
                row height=52
          list id="right" listStyle="grouped" height=200 testId="right":
            section testId="b":
              row height=52
          button "Toggle" testId="toggle" press=toggle
"#;
        let plan = compile(&source.replace("BIND", binding).replace("LEAD", lead));
        let mut engine = uikit(&plan, host(sample_at(400., 669.).viewport()));
        engine.set_grouped_card_floor(8.).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "owner");
        let report = OwnerSample {
            width: 400.,
            height: 669.,
            cover: 1,
            ..Default::default()
        };
        assert_eq!(
            engine.update_controller(owner, report, None, [20., 20.]),
            Verdict::Accepted
        );
        for (step, expected) in [initial, toggled, initial].into_iter().enumerate() {
            if step != 0 {
                press_toggle(&mut engine);
            }
            sync_snapshot(&mut engine, &mut scene);
            #[cfg(exact_native)]
            if !binding.is_empty() {
                let name = if step == 1 { "left" } else { "right" };
                assert_eq!(
                    scene
                        .row::<exact_scene::Chrome>(owner.node)
                        .unwrap()
                        .0
                        .scroll,
                    node_id(&mut engine, name)
                );
            }
            let gaps = [("left", "a"), ("right", "b")].map(|(list, section)| {
                scene.window_frame(node_id(&mut engine, section)).unwrap().1
                    - scene.window_frame(node_id(&mut engine, list)).unwrap().1
            });
            assert_eq!(gaps, expected, "{binding} {lead} step {step}");
            let pass = engine.viewport_layout_pass();
            assert_eq!(
                engine.update_controller(owner, report, None, [20., 20.]),
                Verdict::Idle
            );
            assert_eq!(engine.viewport_layout_pass(), pass);
        }
    }
}

#[test]
fn opening_gap_follows_the_first_visible_section() {
    let source = r#"
routes nav:
  home "/"
component App:
  state custom = false
  action toggle:
    custom = !custom
  view:
    main navigationKey=`${top(nav).id}` width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner":
          list listStyle="grouped" height=400 testId="list":
            section display="none":
              row height=52
            if custom:
              section testId="lead":
                row height=52
            for k in range(64) key=k:
              section testId=`place-${k}`:
                row height=52 testId=`row-${k}`
            section testId="tail" margin-top=46:
              row height=52
          button "Toggle" testId="toggle" press=toggle
"#;
    let plan = compile(source);
    let mut engine = uikit(&plan, host(sample_at(400., 669.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let mut report = OwnerSample {
        width: 400.,
        height: 669.,
        safe_area: SafeAreaInsets {
            top: 106.,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        engine.update_controller(owner, report, None, [20., 20.]),
        Verdict::Accepted
    );
    for step in 0..3 {
        if step != 0 {
            press_toggle(&mut engine);
        }
        sync_snapshot(&mut engine, &mut scene);
        let row = node_id(&mut engine, "row-0");
        let card = scene.parent(row).unwrap();
        let paint = scene.row::<exact_scene::Paint>(card).unwrap().0;
        assert_eq!([paint.top, paint.bottom], [1.; 2]);
        assert_eq!(scene.window_frame(row), scene.window_frame(card));
        let mut y = node_frame(&mut engine, &scene, "list").1;
        if step == 1 {
            let (_, top, _, height) = node_frame(&mut engine, &scene, "lead");
            assert_eq!(top, y);
            y += height + 35.;
        }
        for k in 0..64 {
            let (_, top, _, height) = node_frame(&mut engine, &scene, &format!("place-{k}"));
            assert_eq!(
                top - y,
                if k == 0 { 0. } else { 35. },
                "step {step} row {k}"
            );
            y = top + height;
        }
        let tail = node_frame(&mut engine, &scene, "tail").1;
        assert_eq!(tail - y, 46.);
        let pass = engine.viewport_layout_pass();
        assert_eq!(
            engine.update_controller(owner, report, None, [20., 20.]),
            Verdict::Idle
        );
        assert_eq!(engine.viewport_layout_pass(), pass);
        report.safe_area.top -= 8.;
        assert_eq!(
            engine.update_controller(owner, report, None, [20., 20.]),
            Verdict::Accepted
        );
        let work = engine.work().unwrap().1;
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "tail").1, tail);
        assert_eq!(work.host_measurements, 0);
        assert!(work.child_visits <= 4, "{} visits", work.child_visits);
    }
}

#[test]
fn grouped_list_closes_after_the_last_section() {
    let choice = "class=(flush ? Flush : Normal)";
    let computed = "class=(flush ? Partial : Normal)";
    for (column, style, attrs, footer, stops) in [
        (Column::Ios, "grouped", "", "", &[37.33][..]),
        (Column::Ios, "inset-grouped", "", "", &[37.33]),
        (
            Column::Ios,
            "grouped",
            "",
            "footer:\n              text \"Last\"",
            &[20.],
        ),
        (Column::Ios, "plain", "", "", &[0.]),
        (Column::Ios, "grouped", "padding-bottom=4", "", &[21.33]),
        (Column::Ios, "grouped", "padding=6", "", &[23.33]),
        (Column::Ios, "grouped", "class=Flush", "", &[17.33]),
        (Column::Ios, "grouped", choice, "", &[37.33, 17.33, 37.33]),
        (Column::Ios, "grouped", computed, "", &[37.33, 29.33, 37.33]),
        (Column::Mac, "grouped", computed, "", &[10., 22., 10.]),
        (Column::Web, "grouped", "", "", &[17.33]),
        (Column::Mac, "grouped", "", "", &[10.]),
    ] {
        let source = format!(
            r#"
style Flush:
  padding-bottom=0
style Normal:
  background-color="white"
style Partial = Normal with:
  padding-bottom=(6 + 6)
component App:
  state flush = false
  action toggle:
    flush = !flush
  view:
    column:
      list listStyle="{style}" height=200 testId="list" {attrs}:
        for k in range(6) key=k:
          section testId=`card-${{k}}`:
            row height=52
            {footer}
      button "Toggle" testId="toggle" press=toggle
"#
        );
        let plan = compile(&source);
        let mut inputs = host(sample_at(375., 667.).viewport());
        inputs.column = column;
        // The shared loader parses literals. Exercise the column-aware parser
        // for bound values and check the Apple products in tier2_selected.
        let mut engine = if column == Column::Ios && stops.len() == 1 {
            uikit(&plan, inputs)
        } else {
            CoreEngine::new(&plan, 1, inputs).unwrap()
        };
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for (step, &expected) in stops.iter().enumerate() {
            if step != 0 {
                press_toggle(&mut engine);
            }
            sync_snapshot(&mut engine, &mut scene);
            let list = node_id(&mut engine, "list");
            let (extent, _) = scene.row::<exact_scene::ScrollExtent>(list).unwrap();
            let start = node_frame(&mut engine, &scene, "list").1;
            let (_, last, _, size) = node_frame(&mut engine, &scene, "card-5");
            let gap = extent.height - (last + size - start);
            assert!(
                (gap - expected).abs() < 0.01,
                "{style} {attrs} {footer} {gap} expected {expected}"
            );
        }
    }
}

#[cfg(exact_native)]
#[test]
fn controller_bottom_policy_survives_a_stationary_route_and_keeps_minimum_margins() {
    use exact_scene::ControllerMargins;
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  state take = false
  action change
    take = !take
  view
    main width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` height=240 testId="page" -exact-respects-system-minimum-layout-margins="false" -exact-safe-area-ignore=(take ? "container bottom" : "keyboard bottom")
          button "Change" press=change testId="change" -exact-safe-area-ignore="container bottom"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = node_id(&mut engine, "page");
    let node = node_id(&mut engine, "change");
    let frame = node_frame(&mut engine, &scene, "page");
    for expected in [0, 1, 0] {
        let policy = scene.row::<ControllerMargins>(page).unwrap().0;
        assert_eq!((policy.minimum, policy.ignores_bottom), (2, expected));
        assert!(scene.row::<ControllerMargins>(node).is_none());
        assert_eq!(node_frame(&mut engine, &scene, "page"), frame);
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
    }
}
