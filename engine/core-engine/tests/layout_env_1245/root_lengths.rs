use super::*;

#[test]
fn root_relative_box_math_tracks_the_body_through_both_resize_paths() {
    let plan = compile(
        r#"component App:
  view:
    column width="100%" font-size=11:
      view testId="reference" height="2rem"
      view testId="sum" height="calc(2rem + 3px)"
      view testId="mixed" width="calc(50% - 1rem)" height=10
      view testId="adaptive" margin-top="clamp(8px, calc(100vh - 16rem - 160px), 20px)" height=10
      view testId="cap" height="min(40px, 2rem)"
"#,
    );
    let mut sample = sample_at(390., 844.);
    sample.font = 17.;
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (step, size) in [17., 25.5, 53., 17.].into_iter().enumerate() {
        sample.font = size;
        if step != 0 {
            let result = if step == 2 {
                engine.resize_with_sample(sample)
            } else {
                engine.resize(sample.viewport())
            };
            assert_eq!(result, Verdict::Accepted);
        }
        sync_snapshot(&mut engine, &mut scene);
        let mut frame = |id| node_frame(&mut engine, &scene, id);
        let reference = frame("reference").3;
        assert_eq!(reference, size * 2.);
        assert_eq!(frame("sum").3, reference + 3.);
        let mixed = frame("mixed");
        assert_eq!(mixed.2, 195. - size);
        assert_eq!(
            frame("adaptive").1 - mixed.1 - mixed.3,
            (844. - 16. * size - 160.).clamp(8., 20.)
        );
        assert_eq!(frame("cap").3, reference.min(40.));
    }
}

fn open_intrinsic(src: &str) -> (CoreEngine, Snapshot) {
    use exact_core_plan::{AdmissionHost, StyleColumn};
    let plan = compile(src);
    for (host, column) in [
        (AdmissionHost::UIKit, StyleColumn::Ios),
        (AdmissionHost::AndroidCanvas, StyleColumn::Web),
    ] {
        let admission = exact_core_link::dynamic_images(column)
            .admit_on(host, &plan, |_, _| {})
            .unwrap();
        assert!(admission.missing.is_empty(), "{:?}", admission.missing);
    }
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    (engine, scene)
}

#[test]
fn intrinsic_root_row_sizes_to_its_label() {
    let (_, scene) = open_intrinsic(
        r#"component App:
  view:
    row width="max-content":
      text "Hello"
"#,
    );
    let row = scene.item(scene.roots()[0]).unwrap();
    let label = scene.item(row.children[0]).unwrap();
    assert!(label.node.width > 0. && label.node.width < 390.);
    assert_eq!(row.node.width, label.node.width);
}

#[test]
fn intrinsic_card_row_extends_beyond_its_scrollport() {
    let (mut engine, scene) = open_intrinsic(
        r#"component App:
  view:
    column padding="80px 0":
      scroll testId="port" overflow-x="auto" overflow-y="hidden" padding="0 24px":
        row testId="cards" width="max-content" gap=12:
          for label in ["One", "Two", "Three"] key=label:
            column width=240 height=100:
              text label
"#,
    );
    assert_eq!(node_frame(&mut engine, &scene, "port").2, 390.);
    assert_eq!(
        node_frame(&mut engine, &scene, "cards").2,
        3. * 240. + 2. * 12.
    );
}

#[test]
fn intrinsic_sizes_work_outside_flex_items() {
    for (keyword, width, height) in [
        ("max-content", 208., 37.),
        ("min-content", 120., 82.),
        ("fit-content", 150., 82.),
    ] {
        let (mut engine, scene) = open_intrinsic(&format!(
            r#"component App:
  view:
    view display="block" width=150:
      row testId="box" width="{keyword}" height="{keyword}" flex-wrap="wrap" gap=8:
        view width=80 height=37
        view width=120 height=37
"#,
        ));
        assert_eq!(
            node_frame(&mut engine, &scene, "box"),
            (0., 0., width, height),
            "{keyword}"
        );
    }
    for value in ["stretch", "content", "max-contents", "fit-content(10px)"] {
        assert!(
            contract::compile(&format!(
                "component App:\n  view:\n    row width=\"{value}\":\n      text \"Hello\"\n"
            ))
            .is_err(),
            "{value}"
        );
    }
}

fn label_sizes(src: &str) -> [(f32, f32); 2] {
    // At 8 points per character, the longest word takes 40 points and
    // "Alpha beta" fits on one line at 80 points.
    struct Words;
    impl exact_engine_api::StyledPlatform for Words {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> exact_engine_api::Metrics {
            use exact_scene::text::AxisOffer;
            let (width, lines) = match r.width {
                AxisOffer::MinContent => (40., 3.),
                AxisOffer::Definite(w) if w < 80. => (40., 3.),
                AxisOffer::Definite(w) if w < 128. => (80., 2.),
                _ => (128., 1.),
            };
            exact_engine_api::Metrics::new(width, 16. * lines, 12.)
        }
    }
    let mut inputs = host(sample_at(390., 844.).viewport());
    inputs.platform = Box::new(Words);
    let plan = compile(src);
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    ["parent", "label"].map(|id| {
        let (_, _, w, h) = node_frame(&mut engine, &scene, id);
        (w, h)
    })
}

#[test]
fn intrinsic_block_text_wraps_at_its_preferred_width() {
    for (available, keyword, w, h) in [
        (390., "min-content", 40., 48.),
        (80., "fit-content", 80., 32.),
        (390., "fit-content", 128., 16.),
        (80., "max-content", 128., 16.),
    ] {
        let sizes = label_sizes(&format!(
            r#"component App:
  view:
    view display="block" width={available} testId="parent":
      text "Alpha beta gamma" width="{keyword}" testId="label"
"#
        ));
        assert_eq!(sizes, [(available, h), (w, h)], "{keyword} in {available}");
    }
}

#[test]
fn intrinsic_parent_uses_the_preferred_label_width() {
    for (parent, label, expected) in [
        ("max-content", "min-content", (40., 48.)),
        ("min-content", "max-content", (128., 16.)),
        ("min-content", "fit-content", (40., 48.)),
    ] {
        let sizes = label_sizes(&format!(
            r#"component App:
  view:
    view display="block" width="{parent}" testId="parent":
      text "Alpha beta gamma" width="{label}" testId="label"
"#,
        ));
        assert_eq!(sizes, [expected; 2], "{parent} around {label}");
    }
}

#[test]
fn intrinsic_text_controls_the_natural_width_of_a_flex_column() {
    let sizes = label_sizes(
        r#"component App:
  view:
    row width=390 height=200:
      column testId="parent":
        text "Alpha beta gamma" width="min-content" testId="label"
"#,
    );
    assert_eq!(sizes, [(40., 200.), (40., 48.)]);
}

#[cfg(exact_native)]
#[test]
fn dialog_sheet_uses_its_own_safe_rectangle_and_preserves_authored_sizes() {
    for fixed in [false, true] {
        let source = r#"component App:
  view:
    column:
      button "Open" command="show-modal" commandfor="sheet" testId="open"
      dialog id="sheet" navigationDetent="medium large" width="100%" height="100%" testId="sheet":
        column width="100%" height=40 testId="row"
        column height="var(--exact-safe-area-inset-top, 0px)" testId="local"
        column height="env(safe-area-inset-top)" testId="window"
"#;
        let plan = compile(&if fixed {
            source.replace("width=\"100%\" height=\"100%\"", "width=230 height=160")
        } else {
            source.to_owned()
        });
        let mut engine = grouped::uikit(&plan, host(sample_at(820., 1000.).viewport()));
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let mut document = sample_at(820., 1000.);
        document.safe_area.top = 47.;
        engine.resize_with_sample(document);
        sync_snapshot(&mut engine, &mut scene);
        let owner = mounted(&mut engine, &scene, "sheet");
        let mut sample = OwnerSample {
            width: 420.,
            height: 360.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 16.,
                left: 20.,
                right: 30.,
                bottom: 34.,
            },
        };
        let stale = ContentOwnerId {
            generation: owner.generation + 1,
            ..owner
        };
        assert_eq!(
            engine.update_controller(stale, sample, None, [16., 16.]),
            Verdict::AppRefused
        );
        for (index, (width, height)) in [(420., 360.), (352., 610.), (400., 300.)]
            .into_iter()
            .enumerate()
        {
            sample.width = width;
            sample.height = height;
            assert_eq!(
                engine.update_controller(owner, sample, None, [16., 16.]),
                if fixed && index > 0 {
                    Verdict::Idle
                } else {
                    Verdict::Accepted
                },
                "fixed={fixed}, width={width}"
            );
            sync_snapshot(&mut engine, &mut scene);
            let w = if fixed { 230. } else { width - 50. };
            let h = if fixed { 160. } else { height - 50. };
            assert_eq!(node_frame(&mut engine, &scene, "sheet"), (20., 16., w, h));
            assert_eq!(node_frame(&mut engine, &scene, "row"), (0., 0., w, 40.));
            assert_eq!(node_frame(&mut engine, &scene, "local").3, 0.);
            assert_eq!(node_frame(&mut engine, &scene, "window").3, 47.);
            assert_eq!(
                engine.update_controller(owner, sample, None, [16., 16.]),
                Verdict::Idle
            );
            assert!(engine.take_revision().unwrap().is_none());
        }
        // A move with unchanged available size must still update the sheet origin.
        sample.safe_area.left = 30.;
        sample.safe_area.right = 20.;
        assert_eq!(
            engine.update_controller(owner, sample, None, [16., 16.]),
            Verdict::Accepted
        );
        let work = engine.work().unwrap().1;
        assert_eq!(work.solver_work, 0);
        assert_eq!(work.host_measurements, 0);
        sync_snapshot(&mut engine, &mut scene);
        let frame = node_frame(&mut engine, &scene, "sheet");
        assert_eq!(frame.0, 30.);
        let mut resized = sample_at(680., 800.);
        resized.safe_area.top = 47.;
        engine.resize_with_sample(resized);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "sheet"), frame);
        assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let original = node_frame(&mut engine, &scene, "sheet");
        assert_eq!(original.0, 0.);
        assert_eq!(original.1, 0.);
        assert_eq!(original.2, if fixed { 230. } else { 680. });
    }
}

#[cfg(exact_native)]
#[test]
fn dialog_sheet_keeps_rows_during_header_motion() {
    let plan = compile(
        r#"component App:
  view:
    column:
      button "Open" command="show-modal" commandfor="sheet"
      dialog id="sheet" navigationDetent="medium large" width="100%" height="100%" testId="sheet":
        list listStyle="inset-grouped" height="100%" width="100%" testId="list" box-sizing="border-box":
          section:
            header position="sticky" top=0:
              text "Landmarks"
            row:
              text "A row whose text must wrap when its available width becomes narrower." testId="label"
            for k in range(256) key=k:
              row:
                text "Mount Fuji"
            row testId="last":
              text "More results"
"#,
    );
    let mut engine = grouped::uikit(&plan, host(sample_at(820., 1000.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "sheet");
    let mut report = OwnerSample {
        width: 466.,
        height: 678.,
        cover: 0,
        safe_area: SafeAreaInsets {
            top: 106.,
            bottom: 34.,
            ..Default::default()
        },
    };
    let update = |engine: &mut CoreEngine, report| {
        assert_eq!(
            engine.update_controller(owner, report, None, [16., 16.]),
            Verdict::Accepted
        );
    };
    update(&mut engine, report);
    sync_snapshot(&mut engine, &mut scene);
    let last = node_frame(&mut engine, &scene, "last");
    let label = node_frame(&mut engine, &scene, "label");
    assert!(last.1 > 256. * 44. && label.3 > 0.);

    // Exchange eight points of clearance, then collapse and restore the header.
    for (top, bottom, moved_only) in [(98., 42., true), (47., 34., false), (106., 34., false)] {
        report.safe_area.top = top;
        report.safe_area.bottom = bottom;
        update(&mut engine, report);
        let work = engine.work().unwrap().1;
        assert_eq!(work.host_measurements, 0);
        if moved_only {
            assert_eq!(work.solver_work, 0);
            assert_eq!(work.child_visits, 0);
        } else {
            assert!(
                work.child_visits <= 5,
                "{} visits at {top}",
                work.child_visits
            );
        }
        let changed = sync_snapshot(&mut engine, &mut scene);
        assert_eq!(changed, if moved_only { 1 } else { 2 });
        let height = report.height - top - bottom;
        assert_eq!(
            node_frame(&mut engine, &scene, "sheet"),
            (0., top, report.width, height)
        );
        assert_eq!(
            node_frame(&mut engine, &scene, "list"),
            (0., 0., report.width, height)
        );
        assert_eq!(node_frame(&mut engine, &scene, "last"), last);
        assert_eq!(node_frame(&mut engine, &scene, "label"), label);
    }

    // A narrower sheet must still rewrap the text and move the following rows.
    report.width = 225.;
    update(&mut engine, report);
    sync_snapshot(&mut engine, &mut scene);
    let growth = node_frame(&mut engine, &scene, "label").3 - label.3;
    assert!(growth > 0.);
    assert_eq!(node_frame(&mut engine, &scene, "last").1, last.1 + growth);
}

#[cfg(exact_native)]
#[test]
fn dialog_sheet_uses_intrinsic_height_even_when_the_old_detent_is_shorter() {
    let plan = compile(
        r#"component App:
  view:
    column:
      button "Open" command="show-modal" commandfor="sheet"
      dialog id="sheet" width="100%" testId="sheet":
        column height=220
"#,
    );
    let mut engine = grouped::uikit(&plan, host(sample_at(820., 1000.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "sheet");
    for height in [120., 254., 520.] {
        let sample = OwnerSample {
            width: 360.,
            height,
            cover: 0,
            safe_area: SafeAreaInsets {
                bottom: 34.,
                ..Default::default()
            },
        };
        let verdict = engine.update_controller(owner, sample, None, [16., 16.]);
        assert!(matches!(verdict, Verdict::Accepted | Verdict::Idle));
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_frame(&mut engine, &scene, "sheet"),
            (0., 0., 360., 220.)
        );
    }
}

#[cfg(exact_native)]
#[test]
fn popover_follows_the_arrow_and_releases_its_controller() {
    let plan = compile(
        r#"component App:
  view:
    column:
      button "Open" popovertarget="panel" testId="open"
      column id="panel" popover="manual" width="100%" height="100%" testId="panel":
        column width="50cqw" height="50cqh" testId="probe"
        column height="var(--exact-safe-area-inset-top, 0px)" testId="local"
        column height="env(safe-area-inset-top)" testId="window"
        button "Done" popovertarget="panel" popovertargetaction="hide"
"#,
    );
    let mut engine = grouped::uikit(&plan, host(sample_at(820., 1000.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let mut document = sample_at(820., 1000.);
    document.safe_area.top = 47.;
    engine.resize_with_sample(document);
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "panel");
    for (top, bottom) in [(13., 0.), (0., 13.), (0., 34.)] {
        let report = OwnerSample {
            width: 320.,
            height: 288. + top + bottom,
            cover: 0,
            safe_area: SafeAreaInsets {
                top,
                bottom,
                left: 0.,
                right: 0.,
            },
        };
        assert_eq!(
            engine.update_controller(owner, report, None, [16., 16.]),
            if bottom == 34. {
                Verdict::Idle
            } else {
                Verdict::Accepted
            },
            "top {top} bottom {bottom}"
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_frame(&mut engine, &scene, "panel"),
            (0., top, 320., 288.)
        );
        assert_eq!(
            node_frame(&mut engine, &scene, "probe"),
            (0., 0., 160., 144.)
        );
        assert_eq!(node_frame(&mut engine, &scene, "local").3, 0.);
        assert_eq!(node_frame(&mut engine, &scene, "window").3, 47.);
        assert_eq!(
            engine.update_controller(owner, report, None, [16., 16.]),
            Verdict::Idle
        );
        assert!(engine.take_revision().unwrap().is_none());
    }
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_frame(&mut engine, &scene, "panel").2, 820.);
}

#[cfg(exact_native)]
#[test]
fn adaptive_panel_preserves_its_kind_and_uses_the_granted_size() {
    let plan = compile(
        r#"component App:
  view:
    column:
      button "Open" popovertarget="panel"
      column id="panel" popover="manual" navigationDetent="medium large" navigationGrabber="visible" width="100%" height="100%" testId="panel":
        column width="50cqw" height="50cqh" testId="probe"
        button "Done" popovertarget="panel" popovertargetaction="hide"
"#,
    );
    let mut engine = grouped::uikit(&plan, host(sample_at(820., 1000.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "panel");
    for (width, height, bottom) in [
        (320., 288., 0.),
        (390., 480., 34.),
        (390., 800., 34.),
        (320., 288., 0.),
    ] {
        let report = OwnerSample {
            width,
            height,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 0.,
                right: 0.,
                bottom,
                left: 0.,
            },
        };
        assert_eq!(
            engine.update_controller(owner, report, None, [16., 16.]),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let (row, value) = scene
            .row::<exact_scene::Dialog>(node_id(&mut engine, "panel"))
            .unwrap();
        assert_eq!(
            (
                row.kind,
                row.closedby,
                row.has_detents,
                row.grabber,
                value.as_str()
            ),
            (3, 0, 1, 1, "medium large")
        );
        assert_eq!(
            node_frame(&mut engine, &scene, "panel"),
            (0., 0., width, height - bottom)
        );
        assert_eq!(
            node_frame(&mut engine, &scene, "probe"),
            (0., 0., width / 2., (height - bottom) / 2.)
        );
    }
}

#[cfg(exact_native)]
#[test]
fn document_dialog_and_banner_observe_only_their_overlap() {
    let plan = compile(
        r#"
type Insets = { top: number, bottom: number }
type Observed = { safeArea: Insets? }
type Report = { observations: Observed? }
fn edges(b: Report) -> string = match b.observations { case some(o) => match o.safeArea { case some(i) => `${i.top} ${i.bottom}`, case none => "absent" }, case none => "absent" }
component App:
  view:
    Panels()
component Panels:
  resource card = exactGeometry("card") as shape Report
  resource banner = exactGeometry("banner") as shape Report
  view:
    main overflow="hidden" viewport-fit="auto" width="100%" height="100%":
      button "Open" command="show-modal" commandfor="card"
      button "Show" popovertarget="banner"
      dialog id="card" position="absolute" inset=0 margin="auto" width=280 height="fit-content" background-color="white" testId="card":
        column height=180
      column id="banner" popover="manual" position="absolute" top=0 left=0 right=0 height=125 background-color="white" testId="banner":
        column testId="local" height="var(--exact-safe-area-inset-top, 1px)"
      text (edges(card)) testId="card-insets"
      text (edges(banner)) testId="banner-insets"
"#,
    );
    let mut engine = grouped::uikit(&plan, host(sample_at(390., 844.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    for (w, h, top) in [(390., 844., 47.), (844., 390., 0.), (390., 844., 59.)] {
        let mut document = sample_at(w, h);
        document.safe_area.top = top;
        document.safe_area.bottom = 34.;
        engine.resize_with_sample(document);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_frame(&mut engine, &scene, "card"),
            ((w - 280.) / 2., (h - 180.) / 2., 280., 180.)
        );
        assert_eq!(node_frame(&mut engine, &scene, "banner"), (0., 0., w, 125.));
        assert_eq!(node_frame(&mut engine, &scene, "local").3, top);
        assert_eq!(node_text(&mut engine, &scene, "card-insets"), "0 0");
        assert_eq!(
            node_text(&mut engine, &scene, "banner-insets"),
            format!("{top} 0")
        );
    }
}

#[cfg(exact_native)]
#[test]
fn viewport_fit_follows_the_open_route_before_the_host_takes_a_frame() {
    let plan = compile(
        r#"routes nav
  contained "/"
  covered "/covered"
component App:
  view:
    main viewport-fit=(top(nav).name == "covered" ? "cover" : "auto"):
      column viewport-fit="cover":
        text "Notes"
"#,
    );
    for first in ["/", "/covered"] {
        let mut engine = CoreEngine::new(&plan, 1, host(sample_at(390., 844.).viewport())).unwrap();
        let mut scene = Snapshot::default();
        let mut readings = Vec::new();
        for path in [first, "/covered", "/"] {
            engine.open(path).unwrap();
            let opening = engine.viewport_cover();
            sync_snapshot(&mut engine, &mut scene);
            readings.push((opening, engine.viewport_cover()));
        }
        let cover = first == "/covered";
        assert_eq!(readings, [(cover, cover), (true, true), (false, false)]);
    }
}

/// A width that `min()` or `max()` takes from 100% reaches into the strip as 100% does.
#[test]
fn a_box_sized_by_a_comparison_reaches_into_the_safe_area() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  view
    main width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 testId="page"
          row width="100%" height=9 -exact-safe-area-ignore="container right" testId="full"
          row width="min(100%, 500px)" height=9 -exact-safe-area-ignore="container right" testId="min"
          row width="max(100%, 200px)" height=9 -exact-safe-area-ignore="container right" testId="max"
"#,
    );
    let sample = sample_at(402., 874.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "page");
    for right in [84., 0., 40.] {
        let owner = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                right,
                ..Default::default()
            },
        };
        let changed = engine.update_owner_with_keyboard(page, Some(owner), 0.);
        assert_eq!(changed, Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        let mut width = |id| node_frame(&mut engine, &scene, id).2;
        assert_eq!(width("min"), width("full"));
        assert_eq!(width("max"), width("full"));
    }
}
