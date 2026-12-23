//! Pixel-parity and instance-reduction checks for `exact-gpu-painter`'s direct
//! axis-aligned rectangle fast path (LLP 1187 D5).

use exact_gpu_device::*;
use exact_gpu_painter::*;
use exact_gpu_wgpu::{WgpuDevice, WgpuShaderSource};
use std::time::{Duration, Instant};

#[path = "../../measurements/readback.rs"]
mod readback;
use readback::run;

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color { r, g, b, a }
}

struct TestRasterizer;
impl GlyphRasterizer for TestRasterizer {
    fn rasterize(&mut self, _face_index: u32, gid: u16, _size_bits: u32) -> Option<GlyphBitmap> {
        let (w, h) = (8u32, 10u32);
        let mut pixels = vec![0u8; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let on = x == 1
                    || x + 2 == w
                    || y == 1
                    || y == h / 2
                    || ((x + y + u32::from(gid)) % 3 == 0);
                pixels[(y * w + x) as usize] = if on { 220 } else { 0 };
            }
        }
        Some(GlyphBitmap {
            width: w,
            height: h,
            bearing_x: 0,
            bearing_y: 8,
            format: GlyphFormat::Alpha8,
            pixels,
        })
    }
}

fn render_wgpu(w: u32, h: u32, list: &PaintList) -> (Vec<u8>, u32, u32) {
    let key = exact_gpu_bake::shader_key(PAINTER_WGSL).unwrap();
    let dest_key = exact_gpu_bake::shader_key(DESTINATION_WGSL).unwrap();
    let glyph_key = exact_gpu_bake::shader_key(GLYPH_WGSL).unwrap();
    let mut dev =
        pollster::block_on(WgpuDevice::new_native_comparison(Capabilities::default())).unwrap();
    let sources = [PAINTER_WGSL, DESTINATION_WGSL, GLYPH_WGSL]
        .into_iter()
        .map(|wgsl| WgpuShaderSource {
            wgsl: wgsl.into(),
            reflection: exact_gpu_bake::reflect_wgsl(wgsl).unwrap().1,
        })
        .collect();
    dev.register_shaders(sources).unwrap();
    let tex = Handle::new(1, 1);
    let view = Handle::new(1, 1);
    run(
        &mut dev,
        SubmissionId(1),
        &Frame {
            bytes: vec![],
            commands: vec![
                Command::CreateTexture(
                    tex,
                    TextureDesc {
                        size: Size {
                            width: w,
                            height: h,
                        },
                        layers: 0,
                        format: Format::Rgba8Unorm,
                        usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::COPY_SRC,
                        samples: SampleCount::One,
                    },
                ),
                Command::CreateTextureView(view, tex),
            ],
        },
    );
    let mut painter = Painter::new(key, 100, SubmissionId(10))
        .with_target_format(Format::Rgba8Unorm)
        .with_destination(dest_key)
        .with_glyph_shader(glyph_key);
    let mut rast = TestRasterizer;
    let mut replay = Replay::new_with_rasterizer(tex, view, w, h, list, &mut rast);
    let mut submissions = 0u32;
    let mut instances = 0u32;
    let mut frame = Frame {
        commands: vec![],
        bytes: vec![],
    };
    loop {
        frame.commands.clear();
        frame.bytes.clear();
        let (prog, sub) = painter
            .encode_step(dev.generation(), &mut replay, &mut frame)
            .unwrap();
        if prog == Progress::Complete {
            break;
        }
        let id = sub.expect("the previous submission completed");
        submissions += 1;
        for cmd in &frame.commands {
            if let Command::Draw(_, inst) = cmd {
                instances += inst.end - inst.start;
            }
        }
        dev.submit(id, &frame);
        let mut got_commit = false;
        let mut got_read = false;
        let deadline = Instant::now() + Duration::from_secs(30);
        while !(got_commit && got_read) {
            assert!(Instant::now() < deadline, "timed out waiting for {id:?}");
            let replies = dev.poll();
            for r in &replies {
                if r.submission == id {
                    match r.body {
                        ReplyBody::Committed => got_commit = true,
                        ReplyBody::Readback { .. } => got_read = true,
                        _ => {}
                    }
                }
            }
            painter.observe_replies(replies).unwrap();
            if !(got_commit && got_read) {
                std::thread::yield_now();
            }
        }
    }
    let bytes = run(
        &mut dev,
        SubmissionId(9999),
        &Frame {
            bytes: vec![],
            commands: vec![Command::ReadTexture {
                texture: tex,
                into: 1,
            }],
        },
    );
    (bytes, submissions, instances)
}

/// Perturb a fast-path-eligible path with a degenerate extra zero-length line
/// so it forces the generic `raster_contours` span path while representing the
/// exact same geometry.
fn force_generic_path(path: &Path) -> Path {
    let mut out = Path::new();
    for v in path.verbs() {
        match *v {
            PathVerb::Move(p) => {
                out.move_to(p[0], p[1]);
                out.line_to(p[0], p[1]);
            }
            PathVerb::Line(p) => {
                out.line_to(p[0], p[1]);
            }
            PathVerb::Quad(b, p) => {
                out.quad_to(b[0], b[1], p[0], p[1]);
            }
            PathVerb::Cubic(b, c, p) => {
                out.cubic_to(b[0], b[1], c[0], c[1], p[0], p[1]);
            }
            PathVerb::QuarterArc(..) => unreachable!("use clone + move_to(0,0)"),
            PathVerb::Close => {
                out.close();
            }
        }
    }
    out
}

/// Build a scene containing solid rects, rounded rects, circles, clipping
/// (rectangular scissor and rounded mask clip), translucent opacity, borders
/// (strokes), and shadows (blurred path), once with direct rectangle instancing
/// and once forced through the generic span path, asserting byte-for-byte identical
/// GPU output and reduced GPU instances.
#[test]
fn seeded_fast_shape_paths_match_generic_pixels_and_reduce_instances() {
    let (w, h) = (160u32, 120u32);
    let build_scene = |generic: bool| {
        let mut cmds = Vec::new();
        let bg = Path::rect(0., 0., w as f32, h as f32);
        cmds.push(PainterCommand::Fill {
            path: if generic { force_generic_path(&bg) } else { bg },
            rule: FillRule::NonZero,
            transform: Transform::identity(),
            color: rgba(248, 249, 250, 255),
            alpha: 1.0,
            op: CompositeOp::SourceOver,
        });

        cmds.push(PainterCommand::Blurred {
            path: std::sync::Arc::new(Path::round_rect(14., 18., 54., 38., [8.; 4])),
            rule: FillRule::NonZero,
            ink: Ink::Solid([0.0, 0.0, 0.0, 0.25]),
            sigma: 3.0,
        });

        cmds.push(PainterCommand::Save);
        cmds.push(PainterCommand::Clip {
            path: Path::rect(10., 10., 140., 100.),
            rule: FillRule::NonZero,
            transform: Transform::identity(),
        });

        for i in 0..50 {
            let x = (i * 4) as f32 - 4.;
            let y = 12. + (i % 5) as f32 * 18.;
            let p = Path::rect(x, y, 16., 16.);
            cmds.push(PainterCommand::Fill {
                path: if generic { force_generic_path(&p) } else { p },
                rule: FillRule::NonZero,
                transform: Transform::identity(),
                color: rgba(40 + i as u8 * 4, 120, 210 - i as u8 * 3, 255),
                alpha: if i % 4 == 0 { 0.6 } else { 1.0 },
                op: CompositeOp::SourceOver,
            });
        }

        let circle = Path::round_rect(0., 0., 16., 16., [8.; 4]);
        let card = Path::round_rect(0., 0., 26., 18., [5., 3., 6., 4.]);
        for i in 0..6 {
            let tx = 8. + (i * 19) as f32 + if i % 3 == 0 { 0.25 } else { 0.0 };
            let ty = 24. + (i % 3) as f32 * 22.;
            let base = if i % 2 == 0 { &circle } else { &card };
            let path = if generic {
                let mut p = base.clone();
                p.move_to(0., 0.);
                p
            } else {
                base.clone()
            };
            cmds.push(PainterCommand::Fill {
                path,
                rule: FillRule::NonZero,
                transform: Transform::translate(tx, ty),
                color: rgba(217, 78 + i as u8 * 10, 78 + i as u8 * 8, 255),
                alpha: if i % 5 == 0 { 0.5 } else { 1.0 },
                op: CompositeOp::SourceOver,
            });
        }

        cmds.push(PainterCommand::Stroke {
            path: Path::round_rect(22., 22., 48., 32., [6.; 4]),
            style: StrokeStyle {
                width: 2.0,
                ..Default::default()
            },
            transform: Transform::identity(),
            color: rgba(30, 41, 59, 255),
            alpha: 1.0,
            op: CompositeOp::SourceOver,
        });

        let doc = ExglDoc {
            version: 3,
            flags: 0,
            rtl: false,
            source_text: "EX".into(),
            lines: vec![ExglLine {
                origin_x: 18.0,
                origin_y: 80.0,
                baseline: 10.0,
                used: 20.0,
                height: 14.0,
                runs: vec![ExglRun {
                    face_index: 0,
                    size_bits: 12.0f32.to_bits(),
                    color_rgba: 0x1122_33ff,
                    decorations: EXGL_DECO_UNDERLINE,
                    glyphs: vec![
                        ExglGlyph {
                            gid: 1,
                            x: 0.0,
                            y: 0.0,
                            advance: 10.0,
                            source_start: 0,
                            source_end: 1,
                        },
                        ExglGlyph {
                            gid: 2,
                            x: 10.0,
                            y: 0.0,
                            advance: 10.0,
                            source_start: 1,
                            source_end: 2,
                        },
                    ],
                }],
            }],
        };
        cmds.push(PainterCommand::GlyphRuns {
            origin: [0.0, 0.0],
            doc,
            default_color: rgba(17, 34, 51, 255),
        });

        cmds.push(PainterCommand::Save);
        cmds.push(PainterCommand::Clip {
            path: Path::round_rect(90., 30., 50., 50., [16.; 4]),
            rule: FillRule::NonZero,
            transform: Transform::identity(),
        });
        let inner = Path::rect(85., 25., 60., 60.);
        cmds.push(PainterCommand::Fill {
            path: if generic {
                force_generic_path(&inner)
            } else {
                inner
            },
            rule: FillRule::NonZero,
            transform: Transform::identity(),
            color: rgba(42, 157, 143, 255),
            alpha: 0.85,
            op: CompositeOp::SourceOver,
        });
        cmds.push(PainterCommand::Restore);
        cmds.push(PainterCommand::Restore);

        PaintList(cmds)
    };

    let (fast_px, fast_subs, fast_inst) = render_wgpu(w, h, &build_scene(false));
    let (gen_px, _gen_subs, gen_inst) = render_wgpu(w, h, &build_scene(true));

    // The first glyph begins with a clear texel and a dark vertical stroke.
    let glyph = 4 * (82 * w as usize + 18);
    assert!(fast_px[glyph] > 230 && fast_px[glyph + 4] < 60);
    assert_eq!(
        fast_px, gen_px,
        "fast rectangle path must produce byte-for-byte identical GPU pixels"
    );
    assert!(
        fast_inst * 2 < gen_inst,
        "expected direct rectangle instancing to cut GPU instances by >2x: fast={fast_inst}, generic={gen_inst}"
    );
    eprintln!(
        "fast_shapes parity ok: fast_inst={fast_inst} (subs={fast_subs}) vs generic_inst={gen_inst}"
    );
}

/// Many moving rectangles must pack into one submission with 1 instance per
/// rectangle and 0 atlas uploads while matching generic GPU pixels byte-for-byte.
#[test]
fn seeded_many_moving_shapes_stay_within_instance_and_atlas_budget() {
    let (w, h) = (1280u32, 720u32);
    let rectangles = |generic| {
        let mut cmds = Vec::with_capacity(500);
        for i in 0..500 {
            let x = ((i * 37) % (w - 20)) as f32;
            let y = ((i * 53) % (h - 20)) as f32;
            let mut path = Path::rect(x, y, 16., 16.);
            if generic {
                path = force_generic_path(&path);
            }
            cmds.push(if i % 2 == 0 {
                PainterCommand::Draw {
                    path: path.into(),
                    rule: FillRule::NonZero,
                    ink: Ink::Solid([0., 0.25, 0.5, 0.5]),
                    op: CompositeOp::SourceOver,
                }
            } else {
                PainterCommand::Fill {
                    path,
                    rule: FillRule::NonZero,
                    transform: Transform::identity(),
                    color: rgba(217, 78, 78, 255),
                    alpha: 1.0,
                    op: CompositeOp::SourceOver,
                }
            });
        }
        PaintList(cmds)
    };
    let rect_list = rectangles(false);
    let key = ShaderKey([1; 32]);
    let mut painter = Painter::new(key, 100, SubmissionId(1));
    let mut replay = Replay::new(Handle::new(1, 1), Handle::new(1, 1), w, h, &rect_list);
    let mut out = Frame {
        commands: vec![],
        bytes: vec![],
    };
    let (prog, sub) = painter.encode_step(1, &mut replay, &mut out).unwrap();
    assert_eq!(prog, Progress::Submitted);
    let id = sub.unwrap();
    let instances: Vec<_> = out
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::Draw(_, inst) => Some(inst.end - inst.start),
            _ => None,
        })
        .collect();
    let atlas_uploads: usize = out
        .commands
        .iter()
        .filter(|c| matches!(c, Command::WriteTexture(..)))
        .count();
    assert_eq!(instances, [500]);
    assert_eq!(atlas_uploads, 0);
    painter
        .observe_replies([
            Reply {
                generation: 1,
                submission: id,
                body: ReplyBody::Committed,
            },
            Reply {
                generation: 1,
                submission: id,
                body: ReplyBody::Readback {
                    id: id.0,
                    width: 1,
                    height: 1,
                    format: Format::R8Unorm,
                    bytes: vec![0],
                },
            },
        ])
        .unwrap();
    assert_eq!(
        painter.encode_step(1, &mut replay, &mut out).unwrap().0,
        Progress::Complete
    );

    let (fast_rect_px, rect_subs, rect_inst) = render_wgpu(w, h, &rect_list);
    let (gen_rect_px, _, gen_inst) = render_wgpu(w, h, &rectangles(true));
    assert_eq!(gen_inst, 500 * 16);
    assert_eq!(rect_subs, 1);
    assert_eq!(rect_inst, 500);
    assert_eq!(
        fast_rect_px, gen_rect_px,
        "500 moving rectangles must match generic GPU pixels byte-for-byte"
    );
}
