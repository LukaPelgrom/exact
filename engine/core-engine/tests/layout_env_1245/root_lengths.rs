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
