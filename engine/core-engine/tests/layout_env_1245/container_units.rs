use super::*;

const APP: &str = r#"
routes nav
  home "/"
    detail "/detail" modal detents="large"
component App
  state pull = 0
  action stretch
    pull = 24
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            column width="50cqw" height="50cqh" testId="library"
        else
          column navigationKey=`${e.id}` position="absolute" inset=0 testId="detail"
            scroll height=210 width=240
              column width=200
                column width="calc(100% - 10cqw)" height=`calc(50cqh - env(safe-area-inset-top) / 2 + ${pull}px)` testId="hero"
                column width="25cqi" height="25cqb" testId="relative"
                column width="10cqmin" height="10cqmax" testId="extremes"
                column width="25vw" height="25vh" testId="screen"
                button testId="stretch" press=stretch "Pull"
"#;

#[test]
fn photo_uses_the_allocated_pane_across_a_scroll_boundary() {
    let plan = compile(APP);
    let mut sample = sample_at(800., 900.);
    sample.safe_area.top = 62.;
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/detail").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    engine.resize_with_sample(sample);
    sync_snapshot(&mut engine, &mut scene);
    let detail = mounted(&mut engine, &scene, "detail");
    let group = scene
        .entries()
        .into_iter()
        .find(|(e, _)| e.node == detail.node)
        .unwrap()
        .0
        .modal_group;
    let check = |engine: &mut CoreEngine, scene: &Snapshot, w: f32, h: f32, pull: f32| {
        for (id, width, height) in [
            ("library", 400., 450.),
            ("hero", 200. - w / 10., h / 2. - 31. + pull),
            ("relative", w / 4., h / 4.),
            ("extremes", w.min(h) / 10., w.max(h) / 10.),
            ("screen", 200., 225.),
        ] {
            let (_, _, actual_w, actual_h) = node_frame(engine, scene, id);
            assert_eq!((actual_w, actual_h), (width, height), "{id}");
        }
    };
    engine.set_modal_container_bounds(group, 440., 560.);
    sync_snapshot(&mut engine, &mut scene);
    check(&mut engine, &scene, 440., 560., 0.);
    let node = node_id(&mut engine, "stretch");
    engine.post(exact_engine_api::Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    for (top, cover, width, height, w, h) in [
        (106., 0, 390., 840., 360., 700.),
        (46., 0, 390., 840., 360., 760.),
        (46., 1, 660., 380., 660., 380.),
    ] {
        let report = OwnerSample {
            width,
            height,
            cover,
            safe_area: SafeAreaInsets {
                top,
                right: 10.,
                bottom: 34.,
                left: 20.,
            },
        };
        assert_eq!(engine.update_owner(detail, Some(report)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        check(&mut engine, &scene, w, h, 24.);
        assert_eq!(engine.update_owner(detail, Some(report)), Verdict::Idle);
    }
    let report = OwnerSample {
        width: 390.,
        height: 840.,
        cover: 0,
        safe_area: SafeAreaInsets {
            top: 106.,
            right: 10.,
            bottom: 34.,
            left: 20.,
        },
    };
    for (keys, content) in [(284., 450.), (0., 700.)] {
        assert_eq!(
            engine.update_owner_with_keyboard(detail, Some(report), keys),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        check(&mut engine, &scene, 360., content, 24.);
    }
    assert_eq!(engine.update_owner(detail, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    check(&mut engine, &scene, 440., 560., 24.);
}

#[test]
fn fitted_height_looks_past_the_sheet_but_width_is_fixed() {
    let plan = compile(&APP.replace("detents=\"large\"", "detents=\"fit-content,large\""));
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(800., 900.).viewport())).unwrap();
    engine.open("/detail").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let detail = mounted(&mut engine, &scene, "detail");
    for height in [650., 310.] {
        let report = OwnerSample {
            width: 400.,
            height,
            cover: 0,
            safe_area: SafeAreaInsets::default(),
        };
        assert_eq!(
            engine.update_owner(detail, Some(report)),
            if height == 650. {
                Verdict::Accepted
            } else {
                Verdict::Idle
            }
        );
        sync_snapshot(&mut engine, &mut scene);
        let (_, _, w, h) = node_frame(&mut engine, &scene, "relative");
        assert_eq!((w, h), (100., 225.));
    }
}

#[test]
fn the_projected_split_supplies_the_inline_axis_before_a_host_report() {
    let plan = compile(SPLIT);
    let wide = sample_at(900., 680.);
    let mut engine = CoreEngine::new(&plan, 1, host(wide.viewport())).unwrap();
    engine.open("/item").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (sample, widths) in [
        (wide, [160., 290.]),
        (sample_at(402., 874.), [201., 201.]),
        (duo_poses().0, [228., 227.5]),
        (wide, [160., 290.]),
    ] {
        engine.resize_with_sample(sample);
        sync_snapshot(&mut engine, &mut scene);
        for (id, width) in ["list-photo", "detail-photo"].into_iter().zip(widths) {
            assert_eq!(node_frame(&mut engine, &scene, id).2, width, "{id}");
        }
    }
}

const SPLIT: &str = r#"
routes nav:
  home "/" split:
    item "/item"
component App:
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            column width="50cqw" height=10 testId="list-photo"
        if e.name == "item":
          column testId="detail" navigationKey=`${e.id}` position="absolute" inset=0:
            column width="50cqw" height=10 testId="detail-photo"
"#;

#[test]
fn compact_split_reads_a_constrained_outlet_until_the_host_takes_over() {
    for width in ["600", "\"50%\"", "\"100%\" max-width=600"] {
        let source = SPLIT
            .replace("split:", "split width=320 minWidth=1400:")
            .replace(
                "width=\"100%\" height=\"100%\"",
                &format!("width={width} height=550 position=\"relative\""),
            );
        let plan = compile(&source);
        let mut engine =
            CoreEngine::new(&plan, 1, host(sample_at(1200., 800.).viewport())).unwrap();
        engine.open("/item").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let photo = mounted(&mut engine, &scene, "detail-photo");
        assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, 300.);
        let detail = mounted(&mut engine, &scene, "detail");
        let report = OwnerSample {
            width: 440.,
            height: 480.,
            safe_area: SafeAreaInsets::default(),
            cover: 0,
        };
        for (allocation, width) in [(Some(report), 220.), (None, 300.)] {
            assert_eq!(engine.update_owner(detail, allocation), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, width);
            assert_eq!(
                mounted(&mut engine, &scene, "detail-photo").node,
                photo.node
            );
        }
        for (viewport, expected) in [(800., 200.), (1., 0.25), (1200., 300.)] {
            assert!(matches!(
                engine.resize_with_sample(sample_at(viewport, 800.)),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                node_frame(&mut engine, &scene, "detail-photo").2,
                match width {
                    "600" => 300.,
                    "\"50%\"" => expected,
                    _ => viewport.min(600.) / 2.,
                },
                "outlet {width}, viewport {viewport}"
            );
        }
    }
}

#[test]
fn zero_width_is_a_fixed_axis_and_reopening_uses_the_same_reader() {
    let photo_row = r#"            column width="50cqw" height=10 testId="detail-photo""#;
    let src = SPLIT
        .replace("split:", "split width=320 minWidth=1400:")
        .replace(
            "component App:",
            "component App:\n  state collapsed = false\n  action toggle:\n    collapsed = !collapsed",
        )
        .replace(
            r#"width="100%" height="100%""#,
            r#"width=(collapsed ? 0 : 600) height=500 position="relative""#,
        )
        .replace(
            photo_row,
            &format!("{photo_row}\n            button testId=\"toggle\" press=toggle \"Toggle\""),
        );
    let plan = compile(&src);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(800., 800.).viewport())).unwrap();
    engine.open("/item").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "toggle");
    let photo = mounted(&mut engine, &scene, "detail-photo");
    assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, 300.);
    for expected in [0., 300.] {
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "detail-photo").2, expected);
        let retained = mounted(&mut engine, &scene, "detail-photo");
        assert_eq!(
            (retained.node, retained.generation),
            (photo.node, photo.generation)
        );
    }
}

#[test]
fn an_intrinsic_outlet_cannot_feed_its_photo_back_into_the_next_turn() {
    let plan = compile(
        r#"
routes nav:
  home "/" split width=320 minWidth=1400:
    item "/item"
component App:
  view:
    main navigationKey=`${top(nav).id}` navigationBack="back" position="absolute" top=0 left=0 max-width=700 testId="outlet":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          if e.name == "item":
            column width="50cqw" height=10 testId="photo"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(800., 800.).viewport())).unwrap();
    engine.open("/item").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for height in [801., 802., 803., 800.] {
        engine.resize_with_sample(sample_at(800., height));
        sync_snapshot(&mut engine, &mut scene);
        for id in ["photo", "outlet"] {
            assert_eq!(node_frame(&mut engine, &scene, id).2, 400., "{id}");
        }
    }
}

#[test]
fn scrollbar_width_changes_only_the_native_indicators() {
    use exact_scene::flag::{SCROLLBARHIDDEN, SCROLLBARTHIN};
    let plan = compile(
        r#"
component App
  state hide = false
  action toggle
    hide = !hide
  view
    column
      button testId="toggle" press=toggle "Toggle"
      scroll testId="outer" height=240 scrollbar-width=(hide ? "none" : "auto")
        column testId="hero" height="calc(50cqh - env(safe-area-inset-top) / 2)"
        list testId="inner" height=100 scrollbar-width="thin"
          text "Nested"
      scroll testId="sibling" height=100
        text "Default"
"#,
    );
    let mut sample = sample_at(400., 800.);
    sample.safe_area.top = 62.;
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    engine.resize_with_sample(sample);
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "toggle");
    let outer = mounted(&mut engine, &scene, "outer");
    let flags = |scene: &Snapshot, id| scene.item(id).unwrap().node.flags;
    let initial = flags(&scene, outer.node);
    let mask = SCROLLBARHIDDEN | SCROLLBARTHIN;
    assert_eq!(initial & mask, 0);
    assert_ne!(initial & exact_scene::flag::SCROLLS, 0);
    for expected in [SCROLLBARHIDDEN, 0, SCROLLBARHIDDEN, 0] {
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(mounted(&mut engine, &scene, "outer"), outer);
        assert_eq!(flags(&scene, outer.node), initial | expected);
        assert_eq!(
            flags(&scene, node_id(&mut engine, "inner")) & mask,
            SCROLLBARTHIN
        );
        assert_eq!(flags(&scene, node_id(&mut engine, "sibling")) & mask, 0);
        assert_eq!(node_frame(&mut engine, &scene, "hero").3, 369.);
    }
}

#[test]
fn split_readers_and_scroll_ports_use_the_displayed_column() {
    let source = SPLIT.replace("main navigationKey", r#"main viewport-fit="cover" navigationKey"#)
        .replace(r#"column width="50cqw" height=10 testId="detail-photo""#,r#"scroll testId="port" position="absolute" inset=0:
              column height=1200
            column testId="overlay" position="absolute" inset=0 padding-left="var(--exact-safe-area-inset-left)" padding-right="var(--exact-safe-area-inset-right)":
              column height=10 testId="inside""#);
    for rtl in [false, true] {
        let source = if rtl {
            source.replace("main viewport-fit", r#"main direction="rtl" viewport-fit"#)
        } else {
            source.clone()
        };
        let plan = compile(&source);
        let mut wide = sample_at(990., 688.);
        wide.safe_area.left = 31.;
        wide.safe_area.right = 68.;
        let mut compact = sample_at(390., 844.);
        compact.safe_area = wide.safe_area;
        let mut engine = CoreEngine::new(&plan, 1, host(wide.viewport())).unwrap();
        engine.open("/item").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let pane = mounted(&mut engine, &scene, "detail");
        let port = node_id(&mut engine, "port");
        let check = |engine: &mut CoreEngine, scene: &mut Snapshot, x, width, left, right| {
            sync_snapshot(engine, scene);
            let r = node_frame(engine, scene, "detail");
            assert_eq!((r.0, r.2), (x, width), "pane, rtl={rtl}");
            let inside = node_frame(engine, scene, "inside");
            assert_eq!(
                (inside.0, inside.2),
                (left, width - left - right),
                "overlay, rtl={rtl}"
            );
            let band = engine
                .scroll_terms(scene.header.revision, port)
                .unwrap()
                .overlap;
            assert_eq!((band.left, band.right), (left, right), "scroll, rtl={rtl}");
        };
        for sample in [wide, compact, wide] {
            engine.resize_with_sample(sample);
            let (x, w, l, r) = if sample.width == 390. {
                (0., 390., 31., 68.)
            } else if !cfg!(exact_host_appkit) || rtl {
                (0., 670., 31., 0.)
            } else {
                (320., 670., 0., 68.)
            };
            check(&mut engine, &mut scene, x, w, l, r);
        }
        engine.update_owner(
            pane,
            Some(OwnerSample {
                width: 488.,
                height: 412.,
                cover: 1,
                safe_area: SafeAreaInsets {
                    left: 17.,
                    right: 19.,
                    ..Default::default()
                },
            }),
        );
        check(&mut engine, &mut scene, 0., 488., 17., 19.);
        engine.update_owner(pane, None);
        if cfg!(exact_host_appkit) && !rtl {
            check(&mut engine, &mut scene, 320., 670., 0., 68.);
        } else {
            check(&mut engine, &mut scene, 0., 670., 31., 0.);
        }

        let constrained = source.replace(
            r#"width="100%" height="100%""#,
            r#"position="absolute" left=40 width=928 height=600"#,
        );
        let plan = compile(&constrained);
        let mut engine = CoreEngine::new(&plan, 1, host(wide.viewport())).unwrap();
        engine.open("/item").unwrap();
        engine.resize_with_sample(wide);
        let mut scene = Snapshot::default();
        // The outlet already clears the left band and 22 points of the right one.
        if cfg!(exact_host_appkit) && !rtl {
            check(&mut engine, &mut scene, 320., 608., 0., 46.);
        } else {
            check(&mut engine, &mut scene, 0., 608., 0., 0.);
        }
    }
}

#[test]
fn duo_geometry_follows_the_route_while_the_screen_stays_fixed() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  view
    main width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner"
          column width="50cqw" height="10cqh" testId="box"
          column width="50vw" height="10vh" testId="screen"
"#,
    );
    let window = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(window.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let route = mounted(&mut engine, &scene, "owner");
    for (width, half) in [(402., 201.), (300., 150.), (402., 201.)] {
        let report = OwnerSample {
            width,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 62.,
                bottom: 34.,
                ..Default::default()
            },
        };
        assert_eq!(engine.update_owner(route, Some(report)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        for (id, w, h) in [("box", half, 77.8), ("screen", 201., 87.4)] {
            let (_, _, actual_w, actual_h) = node_frame(&mut engine, &scene, id);
            assert_eq!(actual_w, w, "{id}");
            assert!((actual_h - h).abs() < 1. / 64., "{id}: {actual_h}");
        }
    }
}

#[test]
fn logical_insets_follow_the_reader_across_local_window_and_display_spaces() {
    use exact_engine_api::{InsetViewport, WindowInsets};
    let plan = compile(
        r#"
component App
  state rtl = false
  action flip
    rtl = !rtl
  view
    main viewport-fit="cover" width="100%" height="100%"
      column direction=(rtl ? "rtl" : "ltr") margin-left=8 margin-right=6 height=240
        column height=40 padding-top="var(--exact-safe-area-inset-start)" padding-bottom="var(--exact-safe-area-inset-end, 90px)" box-sizing="border-box"
          column testId="local" flex=1
        column width="var(--exact-window-content-safe-area-inset-start, 11px)" height="var(--exact-screen-safe-area-inset-end, 12px)" testId="window"
        column direction="rtl" width="var(--exact-window-content-safe-area-inset-end, 13px)" height="var(--exact-screen-safe-area-inset-start, 14px)" testId="override"
      button press=flip testId="flip" "Flip"
"#,
    );
    let viewport = sample_at(800., 600.).viewport();
    let sides = |left, right| SafeAreaInsets {
        left,
        right,
        ..Default::default()
    };
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let mut rtl = false;
    for measured in [false, true, false] {
        let window = WindowInsets {
            content: measured.then(|| sides(0., 43.5)),
            screen: measured.then(|| sides(19., 26.)),
            ..Default::default()
        };
        assert_eq!(
            engine.resize_with_window_insets(viewport, sides(23., 10.), window),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        for _ in 0..2 {
            let frame = |e: &mut CoreEngine, id| node_frame(e, &scene, id);
            let (_, y, _, h) = frame(&mut engine, "local");
            assert_eq!((y, h), (if rtl { 4. } else { 15. }, 21.));
            let (_, _, w, h) = frame(&mut engine, "window");
            assert_eq!(
                (w, h),
                if !measured {
                    (11., 12.)
                } else if rtl {
                    (43.5, 19.)
                } else {
                    (0., 26.)
                }
            );
            let (_, _, w, h) = frame(&mut engine, "override");
            assert_eq!((w, h), if measured { (0., 26.) } else { (13., 14.) });
            let node = node_id(&mut engine, "flip");
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            rtl = !rtl;
        }
        assert_eq!(
            engine.resize_with_window_insets(viewport, sides(23., 10.), window),
            Verdict::Idle
        );
    }
}

#[cfg(exact_native)]
#[test]
fn moving_edge_keeps_the_controller_and_scroll_reader_while_the_policy_changes() {
    use exact_engine_api::Event;
    use exact_scene::{Chrome, NativeViewData};

    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut engine = grouped::uikit(&plan, host(sample_at(466., 678.).viewport()));
    engine.open("/safe-areas/moving-edge").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let route = mounted(&mut engine, &scene, "moving-edge-root");
    let list = mounted(&mut engine, &scene, "moving-edge-scroll");
    for (button, behavior, adjustment) in [
        (None, "never", "enabled"),
        (Some("moving-edge-minimize"), "on-scroll-down", "enabled"),
        (Some("moving-edge-adjust"), "on-scroll-down", "disabled"),
        (Some("moving-edge-minimize"), "never", "disabled"),
        (Some("moving-edge-adjust"), "never", "enabled"),
    ] {
        if let Some(name) = button {
            let node = node_id(&mut engine, name);
            engine.post(Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        assert_eq!(mounted(&mut engine, &scene, "moving-edge-root"), route);
        assert_eq!(mounted(&mut engine, &scene, "moving-edge-scroll"), list);
        let chrome = scene.row::<Chrome>(route.node).unwrap().0;
        assert_eq!((chrome.title_mode, chrome.scroll), (1, list.node));
        let data = scene
            .row::<NativeViewData>(route.node)
            .unwrap()
            .1
            .strip_prefix("navigation-bar\0")
            .unwrap();
        for (key, value) in [
            ("bar-minimization", behavior),
            ("safe-area-adjustment", adjustment),
        ] {
            assert_eq!(
                exact_core_eval::native_props::string_property(data, key).as_deref(),
                Some(value)
            );
        }
        assert!(scene.row::<NativeViewData>(list.node).is_none());
    }
}

#[cfg(exact_native)]
#[test]
fn duo_status_bar_toggles_on_the_same_controller_and_scroll_view() {
    use exact_engine_api::Event;
    use exact_scene::{Chrome, SystemBars};

    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut engine = grouped::uikit(&plan, host(sample_at(466., 678.).viewport()));
    engine.open("/combos").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "open-status-bar");
    engine.post(Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    let route = mounted(&mut engine, &scene, "status-bar-root");
    let scroll = mounted(&mut engine, &scene, "status-bar-scroll");
    for (step, visibility) in [1, 2, 1].into_iter().enumerate() {
        if step > 0 {
            let node = node_id(&mut engine, "status-bar-toggle");
            engine.post(Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        assert_eq!(engine.url(), "/safe-areas/status-bar");
        assert_eq!(mounted(&mut engine, &scene, "status-bar-root"), route);
        assert_eq!(mounted(&mut engine, &scene, "status-bar-scroll"), scroll);
        let chrome = scene.row::<Chrome>(route.node).unwrap().0;
        assert_eq!((chrome.title_mode, chrome.scroll), (0, scroll.node));
        assert_eq!(
            scene.row::<SystemBars>(route.node).unwrap().0.visibility,
            visibility
        );
    }
}

#[cfg(exact_native)]
#[test]
fn duo_more_reads_the_nearest_kind_as_containment_changes() {
    use exact_core_plan::NativeBand;
    use exact_engine_api::Event;

    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut engine = grouped::uikit(&plan, host(sample_at(466., 678.).viewport()));
    engine.open("/combos").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "open-more");
    engine.post(Event::Press { node });
    assert_eq!(engine.run(), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(engine.url(), "/safe-areas/more");
    let owner = mounted(&mut engine, &scene, "more-root");
    for id in [
        "more-navigation-entry",
        "more-tab-entry",
        "more-navigation-insets",
        "more-tab-insets",
    ] {
        assert_eq!(node_text(&mut engine, &scene, id), "Unavailable");
    }
    let sample = OwnerSample {
        width: 466.,
        height: 678.,
        cover: 1,
        safe_area: SafeAreaInsets {
            top: 82.,
            bottom: 34.,
            ..Default::default()
        },
    };
    let band = |kinds, top, bottom| NativeBand {
        kinds,
        insets: [top, 0., bottom, 0.],
        frame: [0., 0., 466., 678.],
        available: 1,
        ..Default::default()
    };
    let page = band(0, 82., 34.);
    let stack = band(1, 0., 61.);
    let tab = band(2, 17., 34.);
    let slot = band(0, 9., 7.);
    let more = band(1, 54., 75.);
    for (chain, index, navigation) in [
        (vec![page, stack, tab], "3", "0  0  61  0"),
        (vec![page, stack, slot, more, tab], "5", "0  0  61  0"),
        (vec![page, band(1, 20., 0.), slot, tab], "4", "20  0  0  0"),
        (
            vec![
                page,
                NativeBand {
                    kinds: 1,
                    ..Default::default()
                },
                more,
                tab,
            ],
            "4",
            "Unavailable",
        ),
    ] {
        assert_eq!(
            engine.update_controller_chain(
                owner,
                sample,
                None,
                [0.; 2],
                Default::default(),
                &chain
            ),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(mounted(&mut engine, &scene, "more-root"), owner);
        for (name, expected) in [
            ("more-navigation-entry", "2"),
            ("more-tab-entry", index),
            ("more-navigation-insets", navigation),
            ("more-tab-insets", "17  0  34  0"),
        ] {
            assert_eq!(node_text(&mut engine, &scene, name), expected, "{name}");
        }
    }
}

#[test]
fn duo_geometry_reads_the_content_root_and_stops_self_measurement() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut engine = grouped::uikit(&plan, host(sample_at(951., 669.).viewport()));
    let mut scene = Snapshot::default();
    engine.open("/combos").unwrap();
    sync_snapshot(&mut engine, &mut scene);
    let press = |e: &mut CoreEngine, s: &mut Snapshot, id: &str| {
        let node = node_id(e, id);
        assert_eq!(
            e.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(e.run(), Verdict::Accepted);
        sync_snapshot(e, s);
    };
    press(&mut engine, &mut scene, "open-geometry");
    assert_eq!(engine.url(), "/safe-areas/geometry");
    let page = mounted(&mut engine, &scene, "screen-sa-geometry");
    let units = mounted(&mut engine, &scene, "sa-geometry-units");
    // Keep the window fixed. Change only the page, then only its right edge.
    for (width, right) in [
        (951., 84.),
        (300., 0.),
        (584., 84.),
        (584., 85.),
        (951., 84.),
    ] {
        let sample = OwnerSample {
            width,
            height: 669.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 82.,
                right,
                bottom: 34.,
                left: 0.,
            },
        };
        assert_eq!(engine.update_owner(page, Some(sample)), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(mounted(&mut engine, &scene, "sa-geometry-units"), units);
        let (_, _, w, h) = node_frame(&mut engine, &scene, "sa-geometry-units");
        assert_eq!(w, (width - right) / 2.);
        assert!((h - 55.3).abs() < 1. / 64., "height {h}");
        for id in ["sa-geometry-units-verdict", "sa-geometry-spaces-verdict"] {
            assert_eq!(
                node_text(&mut engine, &scene, id),
                "as expected",
                "{id} at {width} - {right}"
            );
        }
        let wide = width - right >= 500.;
        let (x, y, ..) = node_frame(&mut engine, &scene, "sa-geometry-chip-Folds");
        let (u, v, ..) = node_frame(&mut engine, &scene, "sa-geometry-chip-Bands");
        assert_eq!((u > x, v > y), (wide, !wide));
        assert_eq!(engine.update_owner(page, Some(sample)), Verdict::Idle);
        assert!(engine.take_revision().unwrap().is_none());
    }
    press(&mut engine, &mut scene, "sa-geometry-measure");
    let value = node_text(&mut engine, &scene, "sa-geometry-window");
    let (_, page_top, ..) = node_frame(&mut engine, &scene, "screen-sa-geometry");
    let (_, port_top, ..) = node_frame(&mut engine, &scene, "sa-geometry-scroll");
    assert!(
        value.starts_with(&format!(
            "Viewport at tap  16, {}\n",
            page_top + port_top + 16.
        )),
        "{value}"
    );
    press(&mut engine, &mut scene, "sa-geometry-loop");
    assert_eq!(node_frame(&mut engine, &scene, "sa-geometry-grower").2, 9.);
    assert!(engine.take_revision().unwrap().is_none());
    press(&mut engine, &mut scene, "sa-geometry-next");
    assert_eq!(node_frame(&mut engine, &scene, "sa-geometry-grower").2, 17.);
    assert!(engine.take_revision().unwrap().is_none());
}

#[cfg(all(exact_native, exact_hatches))]
#[test]
fn duo_filter_bar_reserves_only_its_height_for_the_selected_list() {
    use exact_engine_api::Event;
    use exact_scene::{Chrome, Hatch, Host, Tier};
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut engine = grouped::uikit(&plan, host(sample_at(466., 678.).viewport()));
    engine.open("/safe-areas/bars").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "screen-bars");
    let list = mounted(&mut engine, &scene, "bars-list");
    let bar = mounted(&mut engine, &scene, "bars-filters");
    for (button, depth, edge) in [
        (None, 52., "top"),
        (Some("bars-expand"), 88., "top"),
        (Some("bars-toggle"), 88., "none"),
        (Some("bars-toggle"), 88., "top"),
        (Some("bars-expand"), 52., "top"),
    ] {
        if let Some(name) = button {
            let node = node_id(&mut engine, name);
            engine.post(Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        assert_eq!(mounted(&mut engine, &scene, "bars-list"), list);
        assert_eq!(scene.row::<Chrome>(page.node).unwrap().0.scroll, list.node);
        let terms = engine
            .scroll_terms(scene.header.revision, list.node)
            .unwrap();
        assert_eq!(terms.overlap.top, depth);
        assert_eq!(scene.tier(bar.node, Host::Uikit), Some(Tier::View));
        let data = scene
            .row::<Hatch>(bar.node)
            .expect("mounted bar binding")
            .1
            .strip_prefix("scroll-edge-bar\0")
            .unwrap();
        assert_eq!(
            exact_core_eval::native_props::string_property(data, "edge").as_deref(),
            Some(edge)
        );
        assert!(scene.row::<Hatch>(list.node).is_none());
    }
}
