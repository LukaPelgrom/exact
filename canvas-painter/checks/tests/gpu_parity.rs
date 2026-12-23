#![cfg(any(target_os = "macos", target_env = "sim"))]
#[path = "support/atlas_overflow.rs"]
mod atlas_overflow;
#[allow(dead_code)]
#[path = "support/blending.rs"]
mod blending;
#[path = "support/cpu.rs"]
mod cpu;
#[path = "../../../gpu/painter/tests/support/device.rs"]
mod device;
#[path = "../../../gpu/painter/tests/support/scenes.rs"]
mod scenes;
use device::*;
use exact_gpu_device::*;
use exact_gpu_manifest::*;
use exact_gpu_painter::*;
use scenes::Build;
#[test]
fn simulator_bake_verifies() {
    // The painter's module holds the vertex entry and the fixed-function
    // blends' fragment entry; the destination module those and one entry for
    // each destination-reading operator and unbounded addition.
    for (wgsl, entries, key) in [
        (PAINTER_WGSL, 2, shader().key),
        (DESTINATION_WGSL, 20, destination_shader().key),
    ] {
        let v = exact_gpu_bake::bake_metal(
            wgsl,
            &[vertex_layout()],
            MetalTarget::IosSimulator,
            MetalMathMode::Safe,
        )
        .unwrap();
        let held = v
            .stages
            .iter()
            .map(|s| (s.entry_wgsl.as_str(), s.stage))
            .collect::<Vec<_>>();
        assert_eq!(
            held[..2],
            [("vs_main", Stages::Vertex), ("fs_main", Stages::Fragment)]
        );
        assert!(held[2..].iter().all(|(_, s)| *s == Stages::Fragment));
        assert_eq!((held.len(), v.libraries.len()), (entries, entries));
        v.verify(
            MetalTarget::IosSimulator,
            BUFFER_LIMIT,
            TEXTURE_LIMIT,
            SAMPLER_LIMIT,
        )
        .unwrap();
        assert_eq!(v.key, key);
    }
}
struct Scene {
    name: &'static str,
    list: PaintList,
    edges: Vec<bool>,
    pixels: Vec<u8>,
    frames: Vec<(SubmissionId, Frame)>,
}
fn gallery() -> &'static [Scene] {
    static GALLERY: std::sync::OnceLock<Vec<Scene>> = std::sync::OnceLock::new();
    GALLERY.get_or_init(|| {
        let mut device = Recording {
            device: native(),
            frames: vec![],
        };
        let mut painter = Painter::new(shader().key, 100, SubmissionId(100))
            .with_destination(destination_shader().key);
        scenes::scenes()
            .into_iter()
            .enumerate()
            .map(|(i, (name, list))| {
                let i = i as u32;
                run(&mut device, SubmissionId(1), &canvas(i, 64, 64));
                painter
                    .replay(
                        &mut device,
                        Handle::new(i, 1),
                        Handle::new(i, 1),
                        64,
                        64,
                        &list,
                    )
                    .unwrap();
                let pixels = run(&mut device, SubmissionId(2), &read(i));
                Scene {
                    name,
                    edges: cpu::edge_pixels(&list, 64, 64),
                    list,
                    pixels,
                    frames: std::mem::take(&mut device.frames),
                }
            })
            .collect()
    })
}

#[test]
fn recorded_painter_frames_agree() {
    let mut wgpu = oracle();
    eprintln!("adapter {}", wgpu.adapter().name);
    let mut bytes = 0;
    for scene in gallery() {
        let mut expected = vec![];
        for (id, frame) in &scene.frames {
            baseline(frame).unwrap();
            expected = run(&mut wgpu, *id, frame)
        }
        assert_eq!(expected.len(), 64 * 64 * 4);
        assert_eq!(scene.pixels.len(), expected.len());
        assert_eq!(
            scene
                .pixels
                .iter()
                .zip(&expected)
                .filter(|(a, b)| a != b)
                .count(),
            0,
            "{}",
            scene.name
        );
        bytes += expected.len();
    }
    eprintln!("{bytes} GPU bytes compared");
}

#[test]
fn seeded_nonzero_first_instance_is_refused() {
    let mut device = native();
    for (id, frame) in &gallery()[0].frames {
        baseline(frame).unwrap();
        let mut changed = frame.clone();
        if let Some(Command::Draw(_, i)) = changed
            .commands
            .iter_mut()
            .find(|c| matches!(c, Command::Draw(..)))
        {
            i.start += 1;
            i.end += 1;
            assert_eq!(baseline(&changed), Err("first instance must be zero"));
            device.submit(*id, &changed);
            let replies = device.poll();
            assert!(
                matches!(
                    &replies[..],
                    [Reply { body: ReplyBody::Refused(r), .. }] if r.reason.contains("BaseInstance")
                ),
                "{replies:?}"
            );
            run(&mut device, *id, frame);
            return;
        }
        run(&mut device, *id, frame);
    }
    panic!("painter fixture has no draw to mutate");
}

fn cpu_parity(scale: u32, max_edge: u8) {
    let mut differences = vec![];
    let mut max = [0u8; 2];
    let mut worst_mean = 0.0f64;
    for scene in gallery() {
        let reference = cpu::reference(&scene.list, 64, 64, scale);
        let edges = &scene.edges;
        let mut worst = [0u8; 2];
        let mut sum = 0u64;
        for (j, (&a, b)) in scene.pixels.iter().zip(reference).enumerate() {
            let d = a.abs_diff(b);
            sum += u64::from(d);
            let bin = usize::from(edges[j / 4]);
            worst[bin] = worst[bin].max(d);
        }
        let mean = sum as f64 / scene.pixels.len() as f64;
        // Every scene, the operators that read the destination too, within
        // LLP 1187 D6.4's step on interiors; the reference composites those
        // operators by the specification's arithmetic (`support/cpu.rs`).
        if blending::OPERATORS.contains(&scene.name) {
            eprintln!(
                "{scale}x {}: interior/edge {worst:?} mean {mean:.3}",
                scene.name
            );
        }
        let interior = 1;
        worst_mean = worst_mean.max(mean);
        if worst[0] > interior || worst[1] > max_edge || mean > 4.0 {
            differences.push((scene.name, worst, mean))
        }
        for i in 0..2 {
            max[i] = max[i].max(worst[i])
        }
    }
    eprintln!("{scale}x tiny-skia maxima interior/edge={max:?} worst_mean={worst_mean:.3}");
    assert!(
        differences.is_empty(),
        "CPU interior/edge differences: {differences:?}"
    );
}
/// The seed: each operator scene judged by a neighbour operator's
/// arithmetic is past the interior step, so the comparison reads them.
#[test]
fn seeded_a_neighbour_operator_fails_cpu_parity() {
    for (name, neighbour) in [
        ("hue", CompositeOp::Saturation),
        ("color", CompositeOp::Luminosity),
        ("multiply", CompositeOp::Darken),
        ("color-dodge", CompositeOp::Lighten),
    ] {
        let scene = gallery().iter().find(|s| s.name == name).unwrap();
        let mut list = scene.list.clone();
        if let Some(PainterCommand::Fill { op, .. }) = list.0.last_mut() {
            *op = neighbour;
        }
        let reference = cpu::reference(&list, 64, 64, 32);
        let worst = scene
            .pixels
            .iter()
            .zip(reference)
            .enumerate()
            .filter(|(j, _)| !scene.edges[j / 4])
            .map(|(_, (a, b))| a.abs_diff(b))
            .max()
            .unwrap();
        eprintln!("{name} judged as {neighbour:?}: interior worst {worst}");
        assert!(worst > 1, "{name} judged as {neighbour:?}: {worst}");
    }
}
#[test]
fn native_resolution_cpu_parity() {
    // 1x tiny-skia 0.12.0 quantizes vertical AA to 4 subpixels (up to 64/255 step on
    // fractional edges, proven by native_reference_sampling_of_one_eighth_pixel);
    // interior pixels still agree within 1/255 and mean |delta| within 4/255.
    cpu_parity(1, 64)
}
#[test]
fn area_reduced_cpu_parity() {
    // 32x area-reduced tiny-skia eliminates 1x vertical quantization and matches
    // within 1 interior / 3 edge (measured: 1 interior / 2 edge).
    cpu_parity(32, 3)
}

#[test]
fn native_reference_sampling_of_one_eighth_pixel() {
    let mut list = PaintList::default();
    list.fill_rect(
        0.125,
        0.,
        1.,
        1.,
        Color {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        },
    );
    let p = Path::rect(0.125, 0., 1., 1.);
    let analytic = rasterize(&p, FillRule::NonZero, Transform::identity(), 2, 1).coverage(0, 0);
    let native = cpu::reference(&list, 2, 1, 1)[3];
    let resolved = cpu::reference(&list, 2, 1, 32)[3];
    eprintln!(
        "7/8 pixel: analytic={analytic}, native tiny-skia={native}, 32x tiny-skia={resolved}"
    );
    assert_eq!(analytic, (7. * 255_f32 / 8.).round() as u8);
    assert_eq!(native, 192);
    assert_eq!(resolved, analytic);
}

#[test]
fn pinned_browser_canvas_pixels() {
    let rgba: Vec<_> = include_str!("fixtures/chrome-158.0.8127.36.hex")
        .lines()
        .flat_map(|row| {
            assert_eq!(row.len(), 64 * 4 * 2);
            row.as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        })
        .collect();
    // The captured scenes are the gallery's first; later scenes are judged
    // across executors and against the CPU reference.
    assert_eq!(rgba.len(), 13 * 64 * 64 * 4);
    assert!(gallery().len() >= 13);
    // LLP 1187 D6.4 Canvas 2D parity band in premultiplied RGBA (what reaches the display):
    // mean |delta| <= 4/255, <= 6% of pixels off by more than 32, and interior max <= 2/255.
    let mut failures = vec![];
    let mut worst_mean = 0.0f64;
    let mut worst_pct = 0.0f64;
    let mut worst_interior = 0u8;
    for (scene, reference) in gallery().iter().zip(rgba.as_chunks::<{ 64 * 64 * 4 }>().0) {
        let mut sum = 0u64;
        let mut off32 = 0usize;
        let mut interior = 0u8;
        let mut edge = 0u8;
        let pixels = scene.pixels.len() / 4;
        let (ours, theirs) = (
            scene.pixels.as_chunks::<4>().0,
            reference.as_chunks::<4>().0,
        );
        for (i, (bgra, exp)) in std::iter::zip(ours, theirs).enumerate() {
            let actual = [bgra[2], bgra[1], bgra[0], bgra[3]];
            let ea = u32::from(exp[3]);
            let expected = [
                ((u32::from(exp[0]) * ea + 127) / 255) as u8,
                ((u32::from(exp[1]) * ea + 127) / 255) as u8,
                ((u32::from(exp[2]) * ea + 127) / 255) as u8,
                exp[3],
            ];
            let mut px_max = 0u8;
            for (a, b) in actual.into_iter().zip(expected) {
                let d = a.abs_diff(b);
                sum += u64::from(d);
                px_max = px_max.max(d);
            }
            if px_max > 32 {
                off32 += 1;
            }
            if scene.edges[i] {
                edge = edge.max(px_max);
            } else {
                interior = interior.max(px_max);
            }
        }
        let mean = sum as f64 / (pixels * 4) as f64;
        let pct = 100.0 * off32 as f64 / pixels as f64;
        eprintln!(
            "Chrome 158 {:20} mean={mean:.3}/255 off>32={pct:.2}% interior_max={interior} edge_max={edge}",
            scene.name
        );
        worst_mean = worst_mean.max(mean);
        worst_pct = worst_pct.max(pct);
        worst_interior = worst_interior.max(interior);
        if mean > 4.0 || pct > 6.0 || interior > 2 {
            failures.push((scene.name, mean, pct, interior, edge));
        }
    }
    eprintln!(
        "Chrome 158.0.8127.36 summary: worst_mean={worst_mean:.3}/255 worst_off>32={worst_pct:.2}% worst_interior={worst_interior}"
    );
    assert!(
        failures.is_empty(),
        "browser parity failures (LLP 1187 D6.4 band mean<=4, off>32<=6%, interior<=2): {failures:?}"
    );
}

/// A canvas that draws with one operator makes one pipeline; one that draws
/// with all makes one for each distinct blend. Cold set-up is timed for both.
#[test]
fn pipelines_are_made_on_first_use() {
    let ops = [
        CompositeOp::SourceOver,
        CompositeOp::DestinationOut,
        CompositeOp::Copy,
        CompositeOp::SourceAtop,
        CompositeOp::DestinationOver,
        CompositeOp::Lighter,
        CompositeOp::Xor,
        CompositeOp::Screen,
        CompositeOp::SourceIn,
        CompositeOp::SourceOut,
        CompositeOp::DestinationIn,
        CompositeOp::DestinationAtop,
    ];
    let color = Color {
        r: 40,
        g: 90,
        b: 200,
        a: 255,
    };
    let fill = |op| PainterCommand::Fill {
        path: Path::rect(4., 4., 20., 20.),
        rule: FillRule::NonZero,
        transform: Transform::identity(),
        color,
        alpha: 1.,
        op,
    };
    let floored = PainterCommand::Draw {
        path: std::sync::Arc::new(Path::rect(8., 8., 20., 20.)),
        rule: FillRule::NonZero,
        ink: Ink::Floored([20, 30, 40, 100]),
        op: CompositeOp::SourceOver,
    };
    let one = PaintList(vec![fill(CompositeOp::SourceOver)]);
    let mut all = PaintList(ops.map(fill).to_vec());
    all.0.push(floored);
    // Copy, lighter and the floored draw's second blend share one; the rest differ.
    for (name, list, expected) in [("one operator", one, 1), ("every operator", all, 12)] {
        let mut device = Recording {
            device: native(),
            frames: vec![],
        };
        run(&mut device, SubmissionId(1), &canvas(1, 64, 64));
        device.frames.clear();
        let mut painter = Painter::new(shader().key, 100, SubmissionId(100));
        let start = std::time::Instant::now();
        painter
            .replay(
                &mut device,
                Handle::new(1, 1),
                Handle::new(1, 1),
                64,
                64,
                &list,
            )
            .unwrap();
        let cold = start.elapsed();
        let made = device
            .frames
            .iter()
            .flat_map(|(_, f)| &f.commands)
            .filter(|c| matches!(c, Command::CreateRenderPipeline(..)))
            .count();
        eprintln!("pipelines, {name}: {made} made, cold replay {cold:?}");
        assert_eq!(made, expected, "{name}");
    }
}

/// What reading the destination costs a frame on this GPU: one draw over the
/// whole canvas under source-over and under multiply, at 64 and 512 pixels a
/// side, alternated after a warm replay of each, each the median of fifteen
/// replays to completion and a readback. The counts are the painter's law
/// (`seeded_destination_reads_copy_each_draws_box_once`).
#[test]
fn destination_read_cost_is_measured() {
    let mut device = native();
    let mut painter = Painter::new(shader().key, 200, SubmissionId(1_000))
        .with_destination(destination_shader().key);
    for (i, n) in [64u32, 512].into_iter().enumerate() {
        let handle = 50 + i as u32;
        run(&mut device, SubmissionId(1), &canvas(handle, n, n));
        let list = |op| {
            PaintList(vec![PainterCommand::Draw {
                path: std::sync::Arc::new(Path::rect(0., 0., n as f32, n as f32)),
                rule: FillRule::NonZero,
                ink: Ink::Solid([0.2, 0.4, 0.1, 0.6]),
                op,
            }])
        };
        let lists = [list(CompositeOp::SourceOver), list(CompositeOp::Multiply)];
        let mut times = [vec![], vec![]];
        for round in 0..16 {
            for (k, list) in lists.iter().enumerate() {
                let start = std::time::Instant::now();
                painter
                    .replay(
                        &mut device,
                        Handle::new(handle, 1),
                        Handle::new(handle, 1),
                        n,
                        n,
                        list,
                    )
                    .unwrap();
                run(&mut device, SubmissionId(2), &read(handle));
                if round > 0 {
                    times[k].push(start.elapsed());
                }
            }
        }
        let [over, multiply] = times.map(|mut t| {
            t.sort();
            t[t.len() / 2]
        });
        eprintln!("destination read n={n}: source-over {over:?}, multiply {multiply:?}");
    }
}

/// A refused submission that would have made the destination scratch leaves
/// the painter as if it had not been tried: a trim then destroys only what
/// exists, and the next list that reads the destination makes it again.
#[test]
fn a_refused_scratch_is_not_kept() {
    let mut device = Recording {
        device: native(),
        frames: vec![],
    };
    // A canvas the painter may draw into but not copy from, and one it may.
    let mut frame = canvas(70, 8, 8);
    if let Command::CreateTexture(_, d) = &mut frame.commands[0] {
        d.usage = TextureUsage::RENDER_ATTACHMENT;
    }
    run(&mut device, SubmissionId(1), &frame);
    run(&mut device, SubmissionId(2), &canvas(71, 8, 8));
    let mut painter = Painter::new(shader().key, 300, SubmissionId(3_000))
        .with_destination(destination_shader().key);
    let fill = |op| {
        PaintList(vec![PainterCommand::Draw {
            path: std::sync::Arc::new(Path::rect(0., 0., 4., 4.)),
            rule: FillRule::NonZero,
            ink: Ink::Solid([0.5; 4]),
            op,
        }])
    };
    let mut replay = |h, op| {
        painter.replay(
            &mut device,
            Handle::new(h, 1),
            Handle::new(h, 1),
            8,
            8,
            &fill(op),
        )
    };
    replay(70, CompositeOp::SourceOver).unwrap();
    let refusal = replay(70, CompositeOp::Multiply).unwrap_err();
    assert!(refusal.contains("copy usage"), "{refusal}");
    painter.trim(&mut device).unwrap();
    // The next destination read makes the scratch again and draws.
    painter
        .replay(
            &mut device,
            Handle::new(71, 1),
            Handle::new(71, 1),
            8,
            8,
            &fill(CompositeOp::Multiply),
        )
        .unwrap();
    let made = device
        .frames
        .iter()
        .flat_map(|(_, f)| &f.commands)
        .filter(|c| matches!(c, Command::CreatePipelineLayout(..)))
        .count();
    assert_eq!(made, 4, "two setups, two scratch pipeline layouts");
}
