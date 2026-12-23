#[path = "../tests/support/build.rs"]
mod build;
use crate::{
    Color, CompositeOp, FillRule, Ink, PaintList, Painter, PainterCommand, Path, Progress, Replay,
    Shade, StrokeStyle, Transform,
    encode::{EncodeState, encode},
    glyph::GlyphAtlasCache,
    gpu::ATLAS_DIM,
    raster::{raster_contours, rasterize},
    resources::{BLUR_H_PIPELINE, MIB, Resources},
};
use build::{Build, WHITE, copy_scene};
use exact_gpu_device::{Command, Format, Frame, Handle, Reply, ReplyBody, ShaderKey, SubmissionId};
use std::sync::Arc;

fn empty_frame() -> Frame {
    Frame {
        bytes: vec![],
        commands: vec![],
    }
}

#[test]
fn seeded_stale_replay_after_device_loss_refuses_instead_of_completing() {
    let mut list = PaintList::default();
    list.fill_rect(0., 0., 8., 8., WHITE);
    let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 32, 32, &list);
    let mut painter = Painter::new(ShaderKey([1; 32]), 16, SubmissionId(1));
    let mut frame = empty_frame();
    let (prog, sub) = painter.encode_step(1, &mut replay, &mut frame).unwrap();
    assert_eq!(prog, Progress::Submitted);
    assert!(sub.is_some());
    assert!(replay.batches.is_empty());

    let _ = painter.observe_replies([Reply {
        submission: SubmissionId(0),
        generation: 1,
        body: ReplyBody::DeviceLost { generation: 1 },
    }]);
    painter.reset_for_generation();

    let err = painter.encode_step(2, &mut replay, &mut frame).unwrap_err();
    assert!(err.contains("stale canvas generation"), "unexpected: {err}");
}

const BASE: u32 = 16;

fn submissions(list: &PaintList, width: u32, height: u32) -> impl Iterator<Item = Frame> {
    let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), width, height, list);
    let mut pipes = 0;
    let mut cache = GlyphAtlasCache::default();
    (1u64..).map_while(move |submission| {
        if replay.batches.is_empty() {
            return None;
        }
        let mut frame = empty_frame();
        let mut enc = EncodeState {
            frame: &mut frame,
            r: Resources {
                base: BASE,
                generation: 1,
            },
            dim: ATLAS_DIM,
            slot: (submission % 2) as u32,
            submission,
            in_flight: &[],
            target_format: Format::Bgra8Unorm,
            pipelines: &mut pipes,
            scratch: false,
            glyph_ready: false,
            glyph_cache: &mut cache,
        };
        assert!(encode(&mut enc, &mut replay));
        Some(frame)
    })
}

fn blur_tiles_per_submission(list: &PaintList) -> Vec<u32> {
    submissions(list, 2048, 300)
        .map(|frame| {
            let mut staging = 0u64;
            let mut tiles = 0;
            for c in &frame.commands {
                match c {
                    Command::WriteTexture(_, rect, ..) => {
                        staging +=
                            u64::from(rect.width.next_multiple_of(256)) * u64::from(rect.height);
                    }
                    Command::WriteBuffer { bytes, .. } => staging += u64::from(bytes.length),
                    Command::SetPipeline(h) if h.index == BASE + BLUR_H_PIPELINE => {
                        tiles += 1;
                    }
                    _ => {}
                }
            }
            assert!(staging <= u64::from(MIB), "uploaded {staging} bytes");
            tiles
        })
        .collect()
}

#[test]
fn seeded_blur_uniform_accounting_splits_before_staging_overflow() {
    // At 264 rows the viewport, instances and coverage fill 1 MiB.
    // At 259 rows only one tile fits. The second runs out of space
    // for uniforms in the unmasked case and for coverage in the masked case.
    for (solids, rows, masked, width, tiles) in [
        (13_844, 264, false, 32, 1),
        (13_829, 259, false, 196, 2),
        (13_600, 259, true, 196, 2),
    ] {
        let mut list = PaintList::default();
        for _ in 0..solids {
            list.fill_rect(0., 0., 1., 1., WHITE);
        }
        for row in 0..rows {
            list.fill_rect(0., row as f32 + 0.25, 2048., 0.5, WHITE);
        }
        if masked {
            list.clip_rect(0.25, 0., 195.5, 64.);
        }
        list.blur_rect(0, 0, width, 64, 5., None);
        assert_eq!(
            blur_tiles_per_submission(&list),
            [0, tiles],
            "solids={solids}"
        );
    }
}

#[test]
fn a_blur_keeps_its_halo_when_the_previous_blur_leaves_one_slot() {
    // Each tile covers up to 98 × 98 pixels at sigma 5.
    let tiles = |width, height| {
        let mut list = PaintList::default();
        list.blur_rect(0, 0, width, height, 5., None);
        list.blur_rect(0, 0, 196, 64, 5., None);
        blur_tiles_per_submission(&list)
    };
    assert_eq!(tiles(686, 196), [16]);
    assert_eq!(tiles(490, 294), [15, 2]);
}

#[test]
fn seeded_rectangle_run_respects_staging_then_instance_limit() {
    use crate::{BLUR_UNIFORM_STRIDE, shaders::STRIDE};

    // 257 atlas rows need 33 whole staging blocks. The first submission
    // also carries two blur uniforms. The second has only rectangles.
    let rows = 257;
    let first = (MIB - 16 - 33 * 16_384 - 2 * BLUR_UNIFORM_STRIDE) / STRIDE;
    let second = (MIB / 2) / STRIDE;
    let mut list = PaintList::default();
    list.blur_rect(0, 0, 32, 32, 4.0, None);
    let draw = |path| PainterCommand::Draw {
        path: Arc::new(path),
        rule: FillRule::NonZero,
        ink: Ink::Solid([1.; 4]),
        op: CompositeOp::SourceOver,
    };
    list.0.extend(std::iter::repeat_n(
        draw(Path::rect(0., 0.25, 2048., 0.5)),
        rows as usize,
    ));
    list.0.extend(std::iter::repeat_n(
        draw(Path::rect(0., 0., 4., 4.)),
        (first - rows + second + 1) as usize,
    ));
    let mut frames = submissions(&list, 2048, 300);
    for expected in [first, second, 1] {
        let frame = frames.next().unwrap();
        let bytes: u64 = frame
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                Command::SetVertexBuffer(_, _, _, size) => Some(*size),
                _ => None,
            })
            .sum();
        assert_eq!(bytes, u64::from(expected * STRIDE));
    }
    assert!(frames.next().is_none());
}

#[test]
fn nan_alpha_draws_on_both_rectangle_paths() {
    let rect = Path::rect(0., 0., 4., 4.);
    let mut generic = rect.clone();
    generic.close();
    for path in [rect, generic] {
        let mut list = PaintList::default();
        list.fill(
            path,
            FillRule::NonZero,
            Transform::identity(),
            WHITE,
            f32::NAN,
            CompositeOp::SourceOver,
        );
        assert_eq!(submissions(&list, 4, 4).count(), 1);
    }
}

#[test]
fn invisible_hairlines_retain_no_row_storage() {
    let height = 1 << 20;
    for x in [0., 0.9995] {
        let mask = rasterize(
            &Path::rect(x, 0., 0.001, height as f32),
            FillRule::NonZero,
            Transform::identity(),
            2,
            height,
        );
        assert!(mask.spans.is_empty());
        assert_eq!(mask.spans.capacity(), 0);
    }
}

#[test]
fn seeded_fractional_axis_rect_and_round_rect_exact_pixels() {
    let repro = Path::rect(0., 0., 10.25, 0.4);
    let fast_repro = rasterize(&repro, FillRule::NonZero, Transform::identity(), 16, 4);
    let gen_repro = raster_contours(
        &repro.flatten(Transform::identity()),
        FillRule::NonZero,
        16,
        4,
    );
    assert_eq!(fast_repro.coverage(10, 0), 25);
    assert_eq!(gen_repro.coverage(10, 0), 25);

    // Review reproducer 1: large f32 cancellation under scale+translate must match generic path
    // with or without a redundant close().
    let p_large = Path::round_rect(1_000_000., 0., 16., 16., [2.; 4]);
    let mut p_large_closed = p_large.clone();
    p_large_closed.close();
    let t_large = Transform([1.1, 0., 0., 1.1, -1_100_000., 0.]);
    let m_a = rasterize(&p_large, FillRule::NonZero, t_large, 32, 32);
    let m_b = rasterize(&p_large_closed, FillRule::NonZero, t_large, 32, 32);
    assert_eq!(m_a.coverage(0, 8), 255);
    assert_eq!(m_b.coverage(0, 8), 255);

    // Review reproducer 2: radius 0.807 at (4100, 4100) must match generic raster_contours
    // byte-for-byte whether translated or constructed directly.
    let rr_trans = rasterize(
        &Path::round_rect(0., 0., 16., 16., [0.807; 4]),
        FillRule::NonZero,
        Transform::translate(4100., 4100.),
        4120,
        4120,
    );
    let rr_direct = rasterize(
        &Path::round_rect(4100., 4100., 16., 16., [0.807; 4]),
        FillRule::NonZero,
        Transform::identity(),
        4120,
        4120,
    );
    assert_eq!(rr_trans.coverage(4100, 4100), 218);
    assert_eq!(rr_direct.coverage(4100, 4100), 218);

    // Random sweep of axis-aligned rectangles (fractional, clipped, rotated, reflected).
    let mut seed: u64 = 0x51a7_9b3c_2048_1187;
    let mut rng = || -> u64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..2_000 {
        let x = ((rng() % 20000) as f32 - 5000.0) / 100.0;
        let y = ((rng() % 20000) as f32 - 5000.0) / 100.0;
        let w = ((rng() % 5000) as f32) / 100.0;
        let h = ((rng() % 5000) as f32) / 100.0;
        let p = Path::rect(x, y, w, h);
        let t = match rng() % 5 {
            0 => Transform::identity(),
            1 => Transform::translate(
                ((rng() % 2000) as f32 - 1000.0) / 10.0,
                ((rng() % 2000) as f32 - 1000.0) / 10.0,
            ),
            2 => Transform::scale(
                ((rng() % 400) as f32 - 200.0) / 50.0,
                ((rng() % 400) as f32 - 200.0) / 50.0,
            ),
            3 => Transform([0., 1., -1., 0., 50.25, 10.75]),
            _ => Transform([0., -1., 1., 0., 10.1, 60.3]),
        };
        let fast = rasterize(&p, FillRule::NonZero, t, 64, 64);
        let generic = raster_contours(&p.flatten(t), FillRule::NonZero, 64, 64);
        assert_eq!(fast.spans.len(), generic.spans.len());
        for (a, b) in fast.spans.iter().zip(&generic.spans) {
            assert_eq!(
                (a.x, a.y, a.width, &a.bytes),
                (b.x, b.y, b.width, &b.bytes),
                "mismatch for rect({x},{y},{w},{h}) t={t:?}"
            );
        }
    }
}

#[test]
fn a_shaded_draw_clones_its_ink_once() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    #[derive(Debug, Default)]
    struct ConstShade(AtomicU32);
    impl Shade for ConstShade {
        fn record_clone(&self) {
            self.0.fetch_add(1, Relaxed);
        }
        fn sample(&self, _: u32, _: u32) -> [f32; 4] {
            [1., 0., 0., 1.]
        }
    }
    let shade = Arc::new(ConstShade::default());
    let mut list = PaintList::default();
    list.0.push(PainterCommand::Draw {
        path: Arc::new(Path::rect(0., 0., 8., 8.)),
        rule: FillRule::NonZero,
        ink: Ink::Shaded(shade.clone()),
        op: CompositeOp::SourceOver,
    });
    let replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), 16, 16, &list);
    assert_eq!(shade.0.load(Relaxed), 1);
    assert_eq!(Arc::strong_count(&shade), 3);
    drop(replay);
    assert_eq!(Arc::strong_count(&shade), 2);
}

#[test]
fn a_rectangle_outside_the_scissor_produces_no_batch() {
    let mut list = PaintList::default();
    list.clip_rect(20., 20., 10., 10.);
    list.fill_rect(0., 0., 10., 10., WHITE);
    assert_eq!(submissions(&list, 64, 64).count(), 0);
}

#[test]
fn the_copy_fixture_splits_the_addition_only_with_padding() {
    for (pad, expected) in [(false, 1), (true, 2)] {
        let chunks = submissions(&copy_scene(pad), 64, 64)
            .filter(|f| {
                f.commands
                    .iter()
                    .any(|c| matches!(c, Command::SetPipeline(h) if h.index == BASE + 2))
            })
            .count();
        assert_eq!(chunks, expected);
    }
}
