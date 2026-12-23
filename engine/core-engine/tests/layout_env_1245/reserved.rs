use super::*;

const SOURCE: &str = r#"
type Rect = { x: number, y: number, width: number, height: number }
type Insets = { left: number, right: number }
type Region = { id: number, kind: string, frame: Rect?, margins: Insets, active: bool }
type Box = { regions: Region[]? }
fn describe(r: Region) -> string = match r.frame { case some(f) => `${r.id} ${r.kind} ${r.active} ${f.x} ${f.y} ${f.width} ${f.height} ${r.margins.left} ${r.margins.right}`, case none => "missing" }
fn textOf(b: Box) -> string = match b.regions { case some(all) => all.length == 0 ? "empty" : all.map(r => describe(r)).join(";"), case none => "absent" }
routes nav
  home "/"
component App
  resource box = exactGeometry("target") as shape Box
  view
    main width="100%" height="100%"
      for page in stack(nav) key=page.id
        column position="absolute" inset=0 testId="owner" navigationKey=`${page.id}`
          column id="target" position="absolute" top=60 height=12 width=20
          text textOf(box) testId="result"
"#;

#[test]
fn reserved_regions_require_a_native_sample() {
    let plan = compile(SOURCE);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(951., 669.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "absent");
}
use exact_core_plan::{NativeBand, NativeReport, ReservedRegion};

#[test]
fn reserved_regions_follow_the_nearest_allocation() {
    let plan = compile(SOURCE);
    let sample = sample_at(951., 669.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    let band = NativeBand {
        available: 1,
        ..Default::default()
    };
    let mut hinge = ReservedRegion {
        id: 1,
        frame: [455.5, 0., 40., 669.],
        margins: [0., 20., 0., 20.],
        ..Default::default()
    };
    let corner = ReservedRegion {
        id: 2,
        kind: 1,
        active: 1,
        frame: [867., 0., 84., 124.],
        ..Default::default()
    };
    let bands = &[band];
    let document = NativeReport {
        reserved: Some(&[hinge, corner]),
        ..NativeReport::chain(bands)
    };
    assert_eq!(
        engine.resize_native(sample, 0., document),
        Verdict::Accepted
    );
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = "1 division false 455.5 0 40 669 20 20;2 occlusion true 867 0 84 124 0 0";
    assert_eq!(node_text(&mut engine, &scene, "result"), page);
    let owner = mounted(&mut engine, &scene, "owner");
    let sheet = OwnerSample {
        width: 935.,
        height: 300.,
        cover: 1,
        safe_area: sample.safe_area,
    };
    let empty = NativeReport {
        reserved: Some(&[]),
        ..NativeReport::chain(bands)
    };
    assert_eq!(
        engine.update_controller_native(owner, sheet, None, [0.; 2], Default::default(), empty),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "empty");
    hinge.frame = [447.5, -327., 40., 669.];
    for active in [0, 1] {
        hinge.active = active;
        let local = NativeReport {
            reserved: Some(&[hinge]),
            ..NativeReport::chain(bands)
        };
        for expected in [Verdict::Accepted, Verdict::Idle] {
            let pass = engine.viewport_layout_pass();
            assert_eq!(
                engine.update_controller_native(
                    owner,
                    sheet,
                    None,
                    [0.; 2],
                    Default::default(),
                    local
                ),
                expected
            );
            assert_eq!(engine.viewport_layout_pass(), pass);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                node_text(&mut engine, &scene, "result"),
                format!("1 division {} 447.5 -327 40 669 20 20", active != 0)
            );
        }
    }
    assert_eq!(
        engine.update_controller_chain(owner, sheet, None, [0.; 2], Default::default(), bands),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "absent");
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), page);
    for bad in [
        ReservedRegion { id: 0, ..corner },
        ReservedRegion { id: 1, ..corner },
        ReservedRegion { kind: 2, ..corner },
        ReservedRegion {
            active: 2,
            ..corner
        },
        ReservedRegion {
            frame: [f32::NAN; 4],
            ..corner
        },
        ReservedRegion {
            frame: [0., 0., -1., 0.],
            ..corner
        },
        ReservedRegion {
            margins: [-1.; 4],
            ..corner
        },
    ] {
        let invalid = NativeReport {
            reserved: Some(&[hinge, bad]),
            ..NativeReport::chain(bands)
        };
        assert_eq!(
            engine.resize_native(sample_at(466., 900.), 0., invalid),
            Verdict::AppRefused
        );
        assert_eq!(engine.viewport_sample().width, 951.);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn regions_require_an_optional_typed_list() {
    for (key, invalid) in [
        ("Region[]?", "Region[]"),
        ("active: bool", "active: number"),
        ("kind: string", "kind: bool"),
        ("frame: Rect?", "frame: Rect"),
    ] {
        let plan = compile(
            &SOURCE
                .replace(key, invalid)
                .replace("text textOf(box)", "text `test`")
                .lines()
                .filter(|line| !line.starts_with("fn "))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let refused = CoreEngine::new(&plan, 1, host(sample_at(951., 669.).viewport()))
            .err()
            .expect("refused");
        assert!(refused.contains("resources.geometry-fields"), "{refused}");
    }
}

fn duo_page(
    name: &str,
    sample: ViewportSample,
) -> (
    CoreEngine,
    Snapshot,
    ContentOwnerId,
    OwnerSample,
    NativeBand,
) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab/app.contract");
    let plan = contract::compile_path(&path).unwrap();
    let mut engine = grouped::uikit(&plan, host(sample.viewport()));
    engine.open(&format!("/safe-areas/{name}")).unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, &format!("{name}-page"));
    let area = sample.safe_area;
    let page = OwnerSample {
        width: sample.width,
        height: sample.height,
        cover: 1,
        safe_area: area,
    };
    let band = NativeBand {
        available: 1,
        frame: [0., 0., sample.width, sample.height],
        insets: [area.top, area.right, area.bottom, area.left],
        ..Default::default()
    };
    (engine, scene, owner, page, band)
}

#[test]
fn duo_uses_the_routes_own_regions_through_fixed_size_folds() {
    let (book, laptop) = duo_poses();
    for (sample, across) in [(book, true), (laptop, false)] {
        let (mut engine, mut scene, owner, mut local, mut band) = duo_page("segments", sample);
        let mut document = sample;
        let mut hinge = ReservedRegion {
            id: 1,
            frame: if across {
                [455.5, 0., 40., 669.]
            } else {
                [0., 455.5, 669., 40.]
            },
            ..Default::default()
        };
        let camera = ReservedRegion {
            id: 2,
            kind: 1,
            active: 1,
            frame: [70., 0., 44., 90.],
            ..Default::default()
        };
        for (active, local_active, origin, span, expected) in [
            (false, false, 0., 951., [7., 7.]),
            (true, true, 0., 951., [455.5, 495.5]),
            // A stale controller report must fail the comparison with the document.
            (true, false, 0., 951., [7., 7.]),
            (true, true, 20., 931., [435.5, 475.5]),
            (true, true, 495.5, 455.5, [7., 7.]),
            (true, true, 0., 951., [455.5, 495.5]),
            (false, false, 0., 951., [7., 7.]),
        ] {
            document.fold = if active {
                sample.fold
            } else {
                ViewportFold::continuous()
            };
            assert!(matches!(
                engine.resize_with_sample(document),
                Verdict::Accepted | Verdict::Idle
            ));
            let axis = usize::from(!across);
            hinge.active = u8::from(local_active);
            hinge.frame[axis] = 455.5 - origin;
            band.frame[axis] = origin;
            band.frame[axis + 2] = span;
            if across {
                local.width = span;
            } else {
                local.height = span;
            }
            let report = NativeReport {
                reserved: Some(&[camera, hinge]),
                bands: &[band],
                ..Default::default()
            };
            assert!(matches!(
                engine.update_controller_native(
                    owner,
                    local,
                    None,
                    [0.; 2],
                    Default::default(),
                    report
                ),
                Verdict::Accepted | Verdict::Idle
            ));
            sync_snapshot(&mut engine, &mut scene);
            for (edge, value) in ["first-end", "second-start"].into_iter().zip(expected) {
                assert_eq!(
                    node_frame(&mut engine, &scene, &format!("segments-{edge}-probe")).2,
                    value,
                    "{edge} {active} {origin}"
                );
                assert_eq!(
                    node_text(&mut engine, &scene, &format!("segments-{edge}-verdict")),
                    if active == local_active {
                        "holds"
                    } else {
                        "differs"
                    }
                );
            }
        }
    }
}

#[test]
fn duo_camera_keeps_activity_separate_from_clearance() {
    let (mut engine, mut scene, owner, page, band) = duo_page("camera", duo_poses().0);
    let bands = [band];
    let mut sensor = ReservedRegion {
        id: 3,
        kind: 1,
        frame: [-3., 21., 42., 45.],
        margins: [1., 2., 3., 4.],
        ..Default::default()
    };
    let mut resting = None;
    for active in [None, Some(0), Some(1), Some(0), None] {
        sensor.active = active.unwrap_or_default();
        let reserved = if active.is_some() {
            std::slice::from_ref(&sensor)
        } else {
            &[]
        };
        let report = NativeReport {
            reserved: Some(reserved),
            ..NativeReport::chain(&bands)
        };
        assert_eq!(
            engine.update_controller_native(owner, page, None, [0.; 2], Default::default(), report),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        let frame = node_frame(&mut engine, &scene, "camera-scroll");
        assert_eq!(frame, *resting.get_or_insert(frame));
        assert_eq!(
            node_text(&mut engine, &scene, "camera-occlusion-value"),
            if active.is_some() {
                "listed"
            } else {
                "not listed"
            }
        );
        if let Some(value) = active {
            assert_eq!(
                node_text(&mut engine, &scene, "camera-region-3"),
                if value == 1 {
                    "occlusion 3  active"
                } else {
                    "occlusion 3  inactive"
                }
            );
            assert_eq!(
                node_text(&mut engine, &scene, "camera-frame-3"),
                "42 × 45 at -3, 21"
            );
            assert_eq!(
                node_text(&mut engine, &scene, "camera-margins-3"),
                "Margins  1  2  3  4"
            );
        }
    }
}

const AUXILIARY: &str = r#"
type Rect = { x: number, y: number, width: number, height: number }
type Chrome = { auxiliaryTopLeftArea: Rect?, auxiliaryTopRightArea: Rect? }
type Box = { chrome: Chrome? }
fn describe(r: Rect?) -> string = match r { case some(f) => `${f.x} ${f.y} ${f.width} ${f.height}`, case none => "missing" }
fn textOf(b: Box) -> string = match b.chrome { case some(c) => describe(c.auxiliaryTopLeftArea) + "/" + describe(c.auxiliaryTopRightArea), case none => "absent" }
routes nav
  home "/"
component App
  resource box = exactGeometry("target") as shape Box
  view
    main width="100%" height="100%"
      for page in stack(nav) key=page.id
        column position="absolute" inset=0 testId="owner" navigationKey=`${page.id}`
          column id="target" position="absolute" top=60 height=12 width=20
          text textOf(box) testId="result"
"#;

#[test]
fn geometry_resource_auxiliary_areas_follow_the_owning_screen() {
    use exact_engine_api::{InsetViewport, WindowFrames, WindowInsets};
    let plan = compile(AUXILIARY);
    let sample = sample_at(720., 620.);
    let viewport = sample.viewport();
    let mut engine = CoreEngine::new(&plan, 1, host(viewport)).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "absent");
    let mut window = WindowInsets {
        frames: Some(WindowFrames {
            page_zoom: 1.5,
            reads_auxiliary: true,
            ..Default::default()
        }),
        screen: Some(Default::default()),
        ..Default::default()
    };
    assert_eq!(
        engine.resize_with_window_insets(viewport, sample.safe_area, window),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "0 0 0 0/0 0 0 0");
    let pass = engine.viewport_layout_pass();
    let areas = [[-300., -80., 620., 33.], [498., -80., 642., 33.]];
    window.frames.as_mut().unwrap().auxiliary = areas;
    assert_eq!(
        engine.resize_with_window_insets(viewport, sample.safe_area, window),
        Verdict::Accepted
    );
    // The resize does no layout. Publishing the new readout can resize the text.
    assert_eq!(engine.viewport_layout_pass(), pass);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "result"),
        "-300 -80 620 33/498 -80 642 33"
    );
    assert_eq!(
        engine.resize_with_window_insets(viewport, sample.safe_area, window),
        Verdict::Idle
    );
    for (i, value) in [(0, f32::INFINITY), (2, -1.), (3, f32::NAN)] {
        let mut bad = window;
        bad.frames.as_mut().unwrap().auxiliary[1][i] = value;
        assert_eq!(
            engine.resize_with_window_insets(viewport, sample.safe_area, bad),
            Verdict::AppRefused
        );
    }
    assert!(engine.take_revision().unwrap().is_none());
    let owner = mounted(&mut engine, &scene, "owner");
    let pane = OwnerSample {
        width: 300.,
        height: 200.,
        cover: 1,
        safe_area: Default::default(),
    };
    let mut sheet = exact_engine_api::SheetGeometry {
        has_screen: 1,
        reads_auxiliary: true,
        auxiliary: [[-12., -44., 220., 18.], [0.; 4]],
        ..Default::default()
    };
    assert_eq!(engine.update_sheet(owner, pane, sheet), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "result"),
        "-12 -44 220 18/0 0 0 0"
    );
    assert_eq!(engine.update_sheet(owner, pane, sheet), Verdict::Idle);
    sheet.reads_auxiliary = false;
    assert_eq!(engine.update_sheet(owner, pane, sheet), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "absent");
    sheet.reads_auxiliary = true;
    assert_eq!(engine.update_sheet(owner, pane, sheet), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "result"),
        "-12 -44 220 18/0 0 0 0"
    );
    sheet.has_screen = 0;
    assert_eq!(engine.update_sheet(owner, pane, sheet), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "absent");
    assert_eq!(engine.update_owner(owner, None), Verdict::Accepted);
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "result"),
        "-300 -80 620 33/498 -80 642 33"
    );
    window.screen = None;
    assert_eq!(
        engine.resize_with_window_insets(viewport, sample.safe_area, window),
        Verdict::Accepted
    );
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "result"), "absent");
}

#[test]
fn geometry_resource_auxiliary_checks_both_rectangles_before_mount() {
    for name in ["auxiliaryTopLeftArea", "auxiliaryTopRightArea"] {
        let source = AUXILIARY
            .replace("type Chrome", "type Bad = { width: string }\ntype Chrome")
            .replace(&format!("{name}: Rect?"), &format!("{name}: Bad?"))
            .replace(&format!("describe(c.{name})"), r#""unused""#);
        let error = CoreEngine::new(&compile(&source), 1, host(sample_at(720., 620.).viewport()))
            .err()
            .expect("invalid area shape");
        assert!(error.contains("resources.geometry-fields"), "{error}");
    }
}

#[test]
fn box_padding_stays_local_inside_a_scroll_view() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  view
    main width="100%" height="100%"
      for page in stack(nav) key=page.id
        column position="absolute" inset=0 testId="owner" navigationKey=`${page.id}`
          scroll flex=1 min-height=0
            column padding=16
              column -exact-safe-area-padding="20px" testId="padded"
                column height=30 testId="inside"
                column height=24 -exact-safe-area-ignore="container" testId="reach"
                  column margin-top="auto" height="var(--exact-safe-area-inset-bottom)" width="var(--exact-safe-area-inset-left)" testId="depth"
              column padding=20 testId="plain"
                column height=24 -exact-safe-area-ignore="container" testId="ordinary"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "owner");
    for right in [84., 0., 84.] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                top: 62.,
                bottom: 34.,
                right,
                left: 0.,
            },
        };
        assert!(matches!(
            engine.update_owner(page, Some(sample)),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        let mut frame = |id| node_frame(&mut engine, &scene, id);
        let width = frame("padded").2;
        assert_eq!(width, 370. - right);
        assert_eq!(frame("inside"), (20., 20., width - 40., 30.));
        assert_eq!(frame("reach"), (0., 50., width, 44.));
        assert_eq!(frame("padded").3, 94.);
        assert_eq!(frame("depth"), (0., 24., 20., 20.));
        assert_eq!(frame("ordinary"), (20., 20., width - 40., 24.));
        for name in ["inside", "padded", "ordinary", "reach"] {
            let id = mounted(&mut engine, &scene, name);
            let edge = if name == "reach" { 20. } else { 0. };
            assert_eq!(
                engine.local_safe_area(id),
                Some(SafeAreaInsets {
                    top: 0.,
                    left: edge,
                    right: edge,
                    bottom: edge
                }),
                "{name}"
            );
        }
        assert_eq!(engine.update_owner(page, Some(sample)), Verdict::Idle);
    }
}

#[test]
fn box_padding_changes_without_moving_the_controller_or_reusing_old_clearance() {
    let plan = compile(
        r#"
routes nav
  home "/"
component App
  state active = true
  action toggle
    active = !active
  view
    main width="100%" height="100%"
      for page in stack(nav) key=page.id
        column navigationKey=`${page.id}` position="absolute" inset=0 testId="page"
          column padding-left=3 -exact-safe-area-padding=(active ? "6.5px 7px 8px 9px" : "0px") testId="outer"
            column -exact-safe-area-padding="4px" testId="inner"
              column height=32 -exact-safe-area-ignore="container" testId="reaching"
          button "Toggle" press=toggle testId="toggle"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "page");
    let sample = OwnerSample {
        width: 402.,
        height: 874.,
        cover: 1,
        safe_area: SafeAreaInsets {
            top: 62.,
            bottom: 34.,
            right: 0.,
            left: 0.,
        },
    };
    assert!(matches!(
        engine.update_owner(page, Some(sample)),
        Verdict::Accepted | Verdict::Idle
    ));
    sync_snapshot(&mut engine, &mut scene);
    for enabled in [true, false, true] {
        let mut frame = |id| node_frame(&mut engine, &scene, id);
        let (left, top, width) = if enabled {
            (12., 6.5, 383.)
        } else {
            (3., 0., 399.)
        };
        assert_eq!(frame("page"), (0., 0., 402., 874.));
        assert_eq!(frame("inner"), (left, top, width, 40.));
        assert_eq!(frame("reaching"), (0., 0., width, 40.));
        let read = |e: &mut CoreEngine, name| {
            let id = mounted(e, &scene, name);
            e.local_safe_area(id).unwrap()
        };
        assert_eq!(read(&mut engine, "outer").top, 62.);
        assert_eq!(read(&mut engine, "inner").top, 62.);
        assert_eq!(
            read(&mut engine, "reaching"),
            SafeAreaInsets {
                top: 66.,
                right: 4.,
                bottom: 4.,
                left: 4.
            }
        );
        let node = node_id(&mut engine, "toggle");
        assert_eq!(
            engine.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
    }
}

#[test]
fn box_padding_uses_the_session_default_only_on_auto_edges() {
    use exact_kernel_style::style::metrics::Column;
    let plan = compile(
        r#"
component App
  state vertical = true
  action toggle
    vertical = !vertical
  view
    main
      column -exact-safe-area-padding=(vertical ? "auto 0" : "0 3px 7px auto") testId="box"
        column height=20 testId="content"
        column height=10 -exact-safe-area-ignore="container" testId="strip"
      button "Toggle" press=toggle testId="toggle"
"#,
    );
    for (column, auto) in [(Column::Ios, 16.), (Column::Web, 0.), (Column::Mac, 16.)] {
        let mut inputs = host(sample_at(402., 874.).viewport());
        inputs.column = column;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for (top, right, bottom, left) in [
            (auto, 0., auto, 0.),
            (0., 3., 7., auto),
            (auto, 0., auto, 0.),
        ] {
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(
                node_frame(&mut engine, &scene, "content"),
                (left, top, 402. - right - left, 20.)
            );
            assert_eq!(node_frame(&mut engine, &scene, "box").3, 30. + top + bottom);
            let strip = mounted(&mut engine, &scene, "strip");
            assert_eq!(
                engine.local_safe_area(strip),
                (right + bottom + left > 0.).then_some(SafeAreaInsets {
                    top: 0.,
                    right,
                    bottom,
                    left
                })
            );
            let node = node_id(&mut engine, "toggle");
            assert_eq!(
                engine.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
        }
    }
}

#[test]
fn signed_appkit_sheet_reports_preserve_raw_insets_and_withdraw_layout_clearance() {
    let plan = compile(super::window::CHAIN);
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let owner = mounted(&mut engine, &scene, "owner");
    let inset = |top| SafeAreaInsets {
        top,
        ..Default::default()
    };
    let geometry = exact_engine_api::SheetGeometry {
        pane: exact_engine_api::SegmentRect::new(0., 28., 320., 400.),
        presenter_safe: inset(-7.),
        ..Default::default()
    };
    for top in [39., 59., 19., -161., -20., 39.] {
        let sample = OwnerSample {
            width: 320.,
            height: 400.,
            cover: 0,
            safe_area: inset(top),
        };
        assert_eq!(
            engine.update_sheet(owner, sample, geometry),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(
            node_text(&mut engine, &scene, "answer"),
            format!("true {top}")
        );
        assert_eq!(
            node_text(&mut engine, &scene, "chain"),
            format!("28 -1 -2 -2 {top} -7")
        );
        let clearance = top.max(0.);
        assert_eq!(
            node_frame(&mut engine, &scene, "owner"),
            (0., clearance, 320., 400. - clearance)
        );
        let pass = engine.viewport_layout_pass();
        assert_eq!(engine.update_sheet(owner, sample, geometry), Verdict::Idle);
        for invalid in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, 401.] {
            assert_eq!(
                engine.update_sheet(
                    owner,
                    OwnerSample {
                        safe_area: inset(invalid),
                        ..sample
                    },
                    geometry
                ),
                Verdict::AppRefused
            );
        }
        assert_eq!(engine.viewport_layout_pass(), pass);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn signed_box_adjustment_changes_only_the_band_passed_to_children() {
    let plan = compile(
        r#"
style AddBottom
  -exact-additional-safe-area="0 0 20px 0"
style TakeBottom
  -exact-additional-safe-area="0 0 -20px 0"
routes nav
  home "/"
component App
  state mode = 0
  action cycle
    mode = (mode + 1) % 3
  view
    main width="100%" height="100%"
      for page in stack(nav) key=page.id
        column navigationKey=`${page.id}` position="absolute" inset=0 testId="page"
          button "Cycle" press=cycle testId="cycle"
          column flex=1
          column height=90 -exact-safe-area-ignore="container bottom" class=(mode == 1 ? AddBottom : mode == 2 ? TakeBottom : none) testId="box"
            column flex=1 -exact-safe-area-ignore="container bottom" padding-bottom="calc(var(--exact-safe-area-inset-bottom) + 8px)" testId="child"
              column flex=1 testId="probe"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "page");
    for bottom in [34., 12., 0., 34.] {
        let sample = OwnerSample {
            width: 402.,
            height: 874.,
            cover: 0,
            safe_area: SafeAreaInsets {
                bottom,
                ..Default::default()
            },
        };
        assert!(matches!(
            engine.update_owner(page, Some(sample)),
            Verdict::Accepted | Verdict::Idle
        ));
        sync_snapshot(&mut engine, &mut scene);
        for delta in [0., 20., -20.] {
            let expected = (bottom + delta).max(0.);
            let mut read = |id| {
                let key = mounted(&mut engine, &scene, id);
                engine.local_safe_area(key).unwrap().bottom
            };
            assert_eq!(read("box"), bottom);
            assert_eq!(read("child"), expected);
            let mut frame = |id| node_frame(&mut engine, &scene, id);
            let (_, top, _, height) = frame("box");
            assert_eq!((top, height), (784. - bottom, 90. + bottom));
            assert_eq!(frame("child"), (0., 0., 402., height));
            assert_eq!(
                frame("probe").3,
                height - expected - 8.,
                "bottom {bottom} delta {delta}"
            );
            let node = node_id(&mut engine, "cycle");
            assert_eq!(
                engine.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
    }
}

#[test]
fn route_adjustment_waits_for_the_native_report_without_charging_children_twice() {
    let plan = compile(
        r#"
style AddTop
  -exact-additional-safe-area="20px 0 0"
style TakeTop
  -exact-additional-safe-area="-20px 0 0"
routes nav
  home "/"
component App
  state mode = 0
  action cycle
    mode = (mode + 1) % 3
  view
    main width="100%" height="100%"
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` position="absolute" inset=0 class=(mode == 1 ? AddTop : mode == 2 ? TakeTop : none) testId="page"
          column testId="probe" height=110 padding-top="var(--exact-safe-area-inset-top)"
            button "Cycle" testId="cycle" press=cycle
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let page = mounted(&mut engine, &scene, "page");
    let sample = |top| OwnerSample {
        width: 402.,
        height: 874.,
        cover: 1,
        safe_area: SafeAreaInsets {
            top,
            ..Default::default()
        },
    };
    let mut previous = 68.;
    engine.update_owner(page, Some(sample(previous)));
    sync_snapshot(&mut engine, &mut scene);
    for top in [88., 48., 68.] {
        let node = node_id(&mut engine, "cycle");
        assert_eq!(
            engine.post(exact_engine_api::Event::Press { node }),
            Verdict::Queued
        );
        let result = engine.run();
        assert!(matches!(result, Verdict::Accepted | Verdict::Idle));
        sync_snapshot(&mut engine, &mut scene);
        #[cfg(exact_native)]
        assert_eq!(
            scene
                .row::<exact_scene::ControllerMargins>(page.node)
                .map(|p| p.0.additional_top),
            (top != 68.).then_some(top - 68.)
        );
        let probe = mounted(&mut engine, &scene, "probe");
        assert_eq!(engine.local_safe_area(probe).unwrap().top, previous);
        assert_eq!(node_frame(&mut engine, &scene, "cycle").1, previous);
        assert_eq!(
            engine.update_owner(page, Some(sample(top))),
            Verdict::Accepted
        );
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(engine.local_safe_area(probe).unwrap().top, top);
        assert_eq!(node_frame(&mut engine, &scene, "cycle").1, top);
        assert_eq!(engine.update_owner(page, Some(sample(top))), Verdict::Idle);
        previous = top;
    }
}

#[cfg(exact_native)]
#[test]
fn textarea_reaches_the_owner_edge_without_spending_the_inset_twice() {
    let source = r#"
routes nav:
  home "/"
component App:
  view:
    main width="100%" height="100%":
      for page in stack(nav) key=page.id:
        column navigationKey=`${page.id}` position="absolute" inset=0 testId="page":
          column flex=1 testId="body"
          column testId="slot" height=88 flex-shrink=0 position="relative":
            textarea aria-label="Note" testId="note" position="absolute" inset=0 box-sizing="border-box" appearance="none"
              -exact-safe-area-ignore="POLICY"
              padding=12 padding-bottom="PADDING"
"#;

    // A field that reaches without compensating has the same frame but exposes
    // the last line. A field that stops short has the right text box alone.
    for (policy, padding, reaches, clears) in [
        (
            "container bottom",
            "calc(12px + var(--exact-safe-area-inset-bottom))",
            true,
            true,
        ),
        ("container bottom", "12px", true, false),
        ("none", "12px", false, true),
    ] {
        let plan = compile(&source.replace("POLICY", policy).replace("PADDING", padding));
        let mut engine = grouped::uikit(&plan, host(sample_at(466., 900.).viewport()));
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        let page = mounted(&mut engine, &scene, "page");
        let field = mounted(&mut engine, &scene, "note");
        for bottom in [34., 12.5, 0., 34.] {
            let owner = OwnerSample {
                width: 402.,
                height: 678.,
                cover: 0,
                safe_area: SafeAreaInsets {
                    bottom,
                    ..Default::default()
                },
            };
            assert_eq!(engine.update_owner(page, Some(owner)), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(mounted(&mut engine, &scene, "note"), field);
            let safe_bottom = owner.height - bottom;
            let slot = node_frame(&mut engine, &scene, "slot");
            assert_eq!(slot, (0., safe_bottom - 88., owner.width, 88.));
            assert_eq!(node_frame(&mut engine, &scene, "body").3, slot.1);
            let (x, y, width, height) = node_frame(&mut engine, &scene, "note");
            assert_eq!((x, y, width), (0., 0., owner.width));
            let (insets, _) = scene.row::<exact_scene::FieldInsets>(field.node).unwrap();
            assert_eq!([insets.top, insets.right, insets.left], [12.; 3]);
            let revision = scene.header.revision;
            let paid = engine
                .scroll_clearance(revision, field.node)
                .unwrap()
                .credit;
            assert_eq!(paid.bottom, if reaches && clears { bottom } else { 0. });
            assert_eq!([paid.top, paid.right, paid.left], [0.; 3]);
            assert!(engine.scroll_terms(revision, field.node).is_none());
            let projected = engine.navigation_scroll_clearances();
            if reaches && clears {
                assert_eq!(projected.len(), 1);
                assert_eq!(projected[0].0, field.node);
                assert_eq!(projected[0].1.credit.bottom, bottom);
            } else {
                assert!(projected.is_empty());
            }
            let edge = slot.1 + height;
            assert_eq!(edge, if reaches { owner.height } else { safe_bottom });
            let text_bottom = edge - insets.bottom;
            let expected = if clears { safe_bottom } else { edge };
            assert_eq!(text_bottom, expected - 12.);
            assert_eq!(engine.update_owner(page, Some(owner)), Verdict::Idle);
        }
    }
}

#[cfg(exact_native)]
#[test]
fn editor_projection_retains_a_zero_inset_without_a_padding_row() {
    let plan = compile(
        r#"
component App:
  view:
    main viewport-fit="cover" width="100%" height="100%":
      textarea testId="note" aria-label="Note" appearance="none" padding=0 padding-bottom="var(--exact-safe-area-inset-bottom, 0px)"
      input aria-label="Name" padding-bottom="var(--exact-safe-area-inset-bottom, 0px)"
      text "Label" padding=20
"#,
    );
    let mut engine = grouped::uikit(&plan, host(sample_at(466., 900.).viewport()));
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let field = mounted(&mut engine, &scene, "note");
    assert!(scene.row::<exact_scene::FieldInsets>(field.node).is_none());
    let projected = engine.navigation_scroll_clearances();
    assert_eq!(projected.len(), 1);
    assert_eq!(projected[0].0, field.node);
    assert_eq!(projected[0].1.edges, 4);
    assert_eq!(projected[0].1.credit.bottom, 0.);
}
