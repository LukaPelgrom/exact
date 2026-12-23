//! End-to-end Android HWUI symbol publication, Material/template path resolution,
//! tint forwarding, and W1 seam seed (`LLP 1224.000` D2).

#![cfg(all(exact_native, exact_typography, exact_canvas_images))]

#[cfg(exact_dynamic_colours)]
mod wire;

#[cfg(exact_dynamic_colours)]
use exact_android::{FixedMeasure, Session};
use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
#[cfg(exact_dynamic_colours)]
use exact_engine_api::SafeAreaInsets;
use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform, Viewport};
#[cfg(exact_dynamic_colours)]
use exact_scene::Kind;
use exact_scene::{ImageSource, Snapshot};
use std::path::Path;

struct FixedStyled;
impl StyledPlatform for FixedStyled {
    fn measure(&self, _measurement: &Measurement<'_>) -> Metrics {
        Metrics {
            width: 40.0,
            height: 18.0,
            baseline: 14.0,
        }
    }
}

#[cfg(exact_dynamic_colours)]
#[test]
fn plant_life_symbols_and_forma_icons_encode_to_tinted_android_vectors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let plan = contract::compile_path(&root.join("apps/plant-life/app.contract"))
        .expect("compile apps/plant-life with app.forma icons");
    let bytes = plan.encode();

    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut session = Session::boot(&bytes, 1, viewport, SafeAreaInsets::default(), FixedMeasure)
        .expect("boot plant-life hybrid session");
    let delta = session.take_and_acknowledge_delta().expect("initial delta");
    let mut scene = wire::Mirror::default();
    scene.apply(&delta);
    let mut tints = Vec::new();
    for (id, image) in &scene.nodes {
        if image.kind != Kind::Image as u8 {
            continue;
        }
        let url = &image.image_url;
        assert!(
            url.starts_with(exact_android::symbols::VECTOR_PREFIX),
            "image {id} has no vector payload in {url:?}"
        );
        assert!(
            url.contains('M'),
            "image {id} has no Move segment in {url:?}"
        );
        assert!(image.has_text_color, "image {id} has no tint");
        assert_ne!(image.text_color, 0, "image {id} lost its authored tint");
        tints.push(image.text_color);
    }
    assert!(
        tints.len() >= 8,
        "expected at least 8 plant-life HUD image nodes, got {}",
        tints.len()
    );
    assert!(
        tints.contains(&0xFFF5CB5C),
        "missing gold coin tint in {tints:#x?}"
    );
    assert!(
        tints.contains(&0xFF8EE09C),
        "missing leaf green tint in {tints:#x?}"
    );
    assert!(
        tints.contains(&0xFF7CC4FA),
        "missing water blue tint in {tints:#x?}"
    );
}

#[test]
fn seeded_apple_mode_collapses_forma_icon_while_portable_mode_preserves_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let plan = contract::compile_path(&root.join("apps/plant-life/app.contract"))
        .expect("compile apps/plant-life");
    let viewport = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };

    let mut apple_engine = CoreEngine::new(
        plan.clone(),
        1,
        HostInputs {
            viewport,
            platform: Box::new(FixedStyled),
            column: StyleColumn::Web,
        },
    )
    .expect("boot apple-default CoreEngine");
    let _ = apple_engine.open("/").expect("open apple-default");
    let apple_rev = apple_engine
        .take_revision()
        .expect("take apple-default revision")
        .expect("initial apple-default revision");
    let mut apple_snap = Snapshot::default();
    apple_snap.apply(&apple_rev).expect("apply apple revision");
    let apple_sources: Vec<String> = apple_rev
        .images
        .iter()
        .filter(|r| r.kind == 2)
        .filter_map(|r| {
            apple_snap
                .row::<ImageSource>(r.node)
                .map(|(_, s)| s.clone())
        })
        .collect();
    assert!(
        apple_sources.iter().any(|s| s == "dollarsign.circle.fill"),
        "Apple default publication must preserve SF Symbol name dollarsign.circle.fill, got {apple_sources:?}"
    );
    assert!(
        exact_android::symbols::encode_symbol("dollarsign.circle.fill").is_none(),
        "seeded collapsed SF name without portable_symbols must fail Android encoding"
    );

    let mut android_engine = CoreEngine::new(
        plan,
        2,
        HostInputs {
            viewport,
            platform: Box::new(FixedStyled),
            column: StyleColumn::Web,
        },
    )
    .expect("boot portable CoreEngine");
    android_engine.set_portable_symbols(true);
    let _ = android_engine.open("/").expect("open portable");
    let android_rev = android_engine
        .take_revision()
        .expect("take portable revision")
        .expect("initial portable revision");
    let mut android_snap = Snapshot::default();
    android_snap
        .apply(&android_rev)
        .expect("apply portable revision");
    let portable_sources: Vec<String> = android_rev
        .images
        .iter()
        .filter(|r| r.kind == 2)
        .filter_map(|r| {
            android_snap
                .row::<ImageSource>(r.node)
                .map(|(_, s)| s.clone())
        })
        .collect();
    let coin_token = portable_sources
        .iter()
        .find(|s| s.starts_with("icon|dollarsign.circle.fill|"))
        .expect("portable publication must preserve icon|dollarsign.circle.fill|... token");
    let encoded = exact_android::symbols::encode_symbol(coin_token)
        .expect("Android encoder must resolve portable icon token");
    assert!(encoded.starts_with("exact-vec:0,0,24,24,3:"));
}

#[test]
fn history_draws_from_a_literal_and_a_bound_source() {
    let plan = contract::compile(
        r#"component App:
  state icon = "symbol:history"
  view:
    column:
      image "symbol:history"
      image icon
"#,
    )
    .unwrap();
    for (portable, expected) in [(false, "clock.arrow.circlepath"), (true, "history")] {
        let host = HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 16.,
            },
            platform: Box::new(FixedStyled),
            column: StyleColumn::Web,
        };
        let mut engine = CoreEngine::new(plan.clone(), 1, host).unwrap();
        engine.set_portable_symbols(portable);
        engine.open("/").unwrap();
        let revision = engine.take_revision().unwrap().unwrap();
        let mut scene = Snapshot::default();
        scene.apply(&revision).unwrap();
        assert_eq!(revision.images.len(), 2);
        for image in &revision.images {
            assert_eq!(image.kind, 2);
            let (_, name) = scene.row::<ImageSource>(image.node).unwrap();
            assert_eq!(name, expected);
            if portable {
                assert!(exact_android::symbols::encode_symbol(name).is_some());
            }
        }
    }
}

#[test]
fn a_small_view_box_still_draws_a_triangle() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fine-symbol/app.contract");
    let plan = contract::compile_path(&file).unwrap();
    let icon = exact_core_plan::icons::icon_of(&plan, &plan.icons[0]).unwrap();
    let payload = exact_android::symbols::encode_symbol(&icon.form()).unwrap();
    assert_eq!(
        payload,
        "exact-vec:0,0,0.0004,0.0004,1:M0.0002,0;L0.0004,0.0004;L0,0.0004;Z;"
    );
}
