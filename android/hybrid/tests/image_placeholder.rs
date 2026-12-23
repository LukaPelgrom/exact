//! Regression tests verifying unloaded transparent `KIND_IMAGE` nodes leave underlying
//! content unobstructed rather than painting a hardcoded opaque placeholder fill.

mod wire;

#[test]
fn transparent_unloaded_image_does_not_paint_opaque_placeholder_in_canvas() {
    let canvas_kt = std::fs::read_to_string(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("app/src/main/java/exact/android/ExactCanvasView.kt"),
    )
    .unwrap();
    let img_start = canvas_kt
        .find("if (node.kind == KIND_IMAGE && node.imageUrl.isNotEmpty()")
        .expect("KIND_IMAGE draw branch in ExactCanvasView.kt");
    let img_end = img_start
        + canvas_kt[img_start..]
            .find("if (node.kind == KIND_TEXT")
            .expect("KIND_TEXT branch after KIND_IMAGE");
    let img_block = &canvas_kt[img_start..img_end];
    assert!(
        img_block.contains("drawFittedBitmap(canvas, bmp, node, wPx, hPx, hasRadius)"),
        "KIND_IMAGE must draw decoded bitmaps via drawFittedBitmap"
    );
    assert!(
        !img_block.contains("0xFFE2E8F0") && !img_block.contains("node.bgColor == 0"),
        "unloaded transparent KIND_IMAGE must not paint an opaque placeholder over underlying content:\n{img_block}"
    );
}

#[cfg(all(exact_canvas_images, exact_typography))]
#[test]
fn transparent_vs_authored_image_background_wire_projection() {
    use exact_android::{FixedMeasure, Session};
    use exact_engine_api::{SafeAreaInsets, Viewport};
    use wire::Mirror;

    const APP: &str = r##"
component App
  view
    column width="100%" height="100%"
      image "https://example.com/a.png" width=40 height=40 testId="img-transparent"
      image "https://example.com/b.png" width=40 height=40 background-color="#112233" testId="img-opaque"
"##;
    let plan = contract::compile(APP).expect("compile image app").encode();
    let mut session = Session::boot(
        &plan,
        1,
        Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let delta = session.take_and_acknowledge_delta().expect("initial delta");
    let mut mirror = Mirror::default();
    mirror.apply(&delta);

    let t_id = mirror
        .by_test_id("img-transparent")
        .expect("transparent img");
    let o_id = mirror.by_test_id("img-opaque").expect("opaque img");
    assert_eq!(
        mirror.nodes[&t_id].background, 0,
        "transparent img without authored background must have background == 0"
    );
    assert_eq!(
        mirror.nodes[&o_id].background, 0xFF11_2233,
        "img with authored background must preserve its painted background"
    );
}

#[cfg(all(exact_android_canvas, exact_canvas_images, exact_typography))]
#[test]
fn only_unsized_images_contribute_a_natural_flex_minimum() {
    use exact_android::{FixedMeasure, Session, FLAG_IMAGE_SIZE};
    use exact_engine_api::{SafeAreaInsets, Verdict, Viewport};

    let plan = contract::compile(
        r#"component App:
  state fixed = false
  action toggle:
    fixed = !fixed
  view:
    column:
      image "assets/logo.webp" height=36 align-self="flex-start" testId="logo"
      image "assets/logo.webp" width=125 align-self="flex-start" testId="wide"
      row width=200 height=36:
        image "assets/logo.webp" width=150 height=36 flex-shrink=1 testId="fixed"
        view width=150 flex-shrink=1 testId="first"
      row width=200 height=36:
        image "assets/logo.webp" height=36 width=(fixed ? 150 : "auto") flex-shrink=1 testId="natural"
        view width=150 flex-shrink=1 testId="second"
      row width=200 height=36:
        image "assets/logo.webp" height=36 min-width=0 flex-shrink=1 testId="zero"
        view width=150 flex-shrink=1 testId="third"
      image "assets/logo.webp" height=36 width=(fixed ? 150 : "AUTO") align-self="flex-start" testId="same"
      button "toggle" press=toggle testId="toggle"
      image "assets/logo.webp" height=36 aspect-ratio="2 / 1" align-self="flex-start" testId="ratio"
      image "assets/logo.webp" height=36 aspect-ratio=(fixed ? "0 / 1" : "auto") align-self="flex-start" testId="changing"
"#,
    )
    .unwrap();
    let mut session = Session::boot(
        &plan.encode(),
        1,
        Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
        SafeAreaInsets::default(),
        FixedMeasure,
    )
    .unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let [fixed, first, natural, second, zero, third, ratio] = [
        "fixed", "first", "natural", "second", "zero", "third", "ratio",
    ]
    .map(|id| scene.by_test_id(id).unwrap());
    let widths = |s: &wire::Mirror, a, b| [s.nodes[&a].frame[2], s.nodes[&b].frame[2]];
    assert_eq!(widths(&scene, fixed, first), [100., 100.]);
    let [logo, wide] = ["logo", "wide"].map(|id| scene.by_test_id(id).unwrap());
    let same = scene.by_test_id("same").unwrap();
    let changing = scene.by_test_id("changing").unwrap();
    let revision = scene.revision;
    let record = |id, generation, source: &str| {
        let mut bytes = Vec::new();
        for word in [id, generation, 600, 144, source.len() as u32] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(source.as_bytes());
        bytes
    };
    let measured = [logo, wide, fixed, natural, zero, ratio, same, changing]
        .into_iter()
        .filter(|id| scene.nodes[id].flags & FLAG_IMAGE_SIZE != 0)
        .collect::<Vec<_>>();
    assert_eq!(measured, [logo, wide, natural, zero, same, changing]);
    let source = "assets/logo.webp";
    let generation = scene.nodes[&logo].generation;
    for stale in [
        record(logo, generation + 1, source),
        record(logo, generation, "assets/other.webp"),
    ] {
        assert_eq!(session.image_sizes(revision, &stale), Verdict::Dropped);
    }
    let batch: Vec<_> = measured
        .into_iter()
        .flat_map(|id| record(id, scene.nodes[&id].generation, source))
        .collect();
    assert_eq!(
        session.image_sizes(revision, &batch[..batch.len() - 1]),
        Verdict::AppRefused
    );
    assert!(session.take_delta().is_none());
    assert_eq!(session.image_sizes(revision, &batch), Verdict::Accepted);
    assert_eq!(session.image_sizes(revision, &batch), Verdict::Idle);
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(scene.nodes[&logo].frame[2..], [150., 36.]);
    assert_eq!(scene.nodes[&wide].frame[2..], [125., 30.]);
    assert_eq!(widths(&scene, fixed, first), [100., 100.]);
    assert_eq!(widths(&scene, natural, second), [150., 50.]);
    assert_eq!(widths(&scene, zero, third), [100., 100.]);
    assert_eq!(scene.nodes[&ratio].frame[2..], [72., 36.]);
    assert_eq!(scene.nodes[&changing].frame[2..], [150., 36.]);

    let toggle = scene.by_test_id("toggle").unwrap();
    for (expected, measure) in [([100., 100.], false), ([150., 50.], true)] {
        let rev = scene.revision;
        assert!(session.press(rev, toggle, scene.nodes[&toggle].generation, rev));
        if let Some(delta) = session.take_and_acknowledge_delta() {
            scene.apply(&delta);
        }
        assert_eq!(widths(&scene, natural, second), expected);
        assert_eq!(scene.nodes[&same].frame[2..], [150., 36.]);
        assert_eq!(scene.nodes[&changing].frame[2..], [150., 36.]);
        assert_ne!(scene.nodes[&changing].flags & FLAG_IMAGE_SIZE, 0);
        for id in [natural, same] {
            assert_eq!(scene.nodes[&id].flags & FLAG_IMAGE_SIZE != 0, measure);
        }
    }
}
