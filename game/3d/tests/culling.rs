//! The spatial order draws the same pixels when rejection is disabled.
#![cfg(not(target_arch = "wasm32"))]

use crate::{device, room};
use exact_game_3d::{Shadows, Solids};
use exact_gpu_device::Command;

#[path = "culling/boundaries.rs"]
mod boundaries;
#[path = "culling/edits.rs"]
mod edits;

#[test]
fn cells_require_a_positive_finite_size() {
    for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(std::panic::catch_unwind(|| Solids::new().cull_cell(invalid)).is_err());
    }
}

#[test]
fn both_lenses_draw_the_same_pixels_after_rejecting_distant_chunks() {
    for ortho in [false, true] {
        let mut solids = room::solids();
        solids.cull();
        solids.shadows(Shadows::new().size(64));
        let (sim, view, mut renderer) = room::prepare(
            room::Args {
                instances: 1200,
                camera: true,
                sun: true,
                ortho,
                ..room::Args::default()
            },
            solids,
        );
        let mut frames = Vec::new();
        for phase in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let mut counts = [0; 2];
            for (i, count) in counts.iter_mut().enumerate() {
                renderer.keep_all(i == 1);
                let f = room::draw(&sim, &view, &mut renderer, phase, frames.is_empty());
                *count = f
                    .commands
                    .iter()
                    .map(|cmd| match cmd {
                        Command::DrawIndexed(_, _, instances) => instances.end - instances.start,
                        _ => 0,
                    })
                    .sum::<u32>();
                frames.push(f);
            }
            assert!(counts[0] < counts[1], "{counts:?}");
        }
        if let Some(mut gpu) = device::device() {
            let pixels = device::draw(&mut gpu, &frames);
            assert_eq!(pixels.len(), 10);
            for pair in pixels.as_chunks::<2>().0 {
                assert!(pair[0] == pair[1]);
            }
        }
    }
}

#[test]
fn arriving_models_draw_the_same_opaque_cutout_and_blended_pixels() {
    use crate::model_scene;
    let (sim, view, mut r, assets) = model_scene::setup_with(
        model_scene::Args {
            count: 9,
            models: 3,
            shadow: true,
        },
        false,
        |mut solids| {
            solids.cull();
            solids
        },
    );
    let mut frames = Vec::new();
    for ready in [false, true] {
        if ready {
            model_scene::load(&assets, &model_scene::baked(3), &mut r);
        }
        for phase in [0., 0.25, 0.5, 0.75, 1.] {
            for keep in [false, true] {
                r.keep_all(keep);
                frames.push(model_scene::frame_at(
                    &sim,
                    &view,
                    &mut r,
                    phase,
                    frames.is_empty(),
                ));
            }
        }
    }
    if let Some(mut gpu) = device::device() {
        let pixels = device::draw(&mut gpu, &frames);
        assert_eq!(pixels.len(), 20);
        for pair in pixels.as_chunks::<2>().0 {
            assert!(pair[0] == pair[1]);
        }
        assert!(pixels[0] != pixels[10]);
    }
}

#[test]
fn arriving_parts_reach_the_view_from_an_offscreen_placeholder() {
    let Some(equal) = arriving_parts(false) else {
        return;
    };
    assert!(equal);
    #[cfg(debug_assertions)]
    assert!(
        !arriving_parts(true).expect("drawing adapter for the stale-bound seed"),
        "the placeholder's stale bounds hid the arrived parts"
    );
}

fn arriving_parts(stale: bool) -> Option<bool> {
    use crate::model_scene;
    use exact_game_core::{Settings, Transform};
    let mut gpu = device::device()?;
    let baked = model_scene::baked_with(1, |json| {
        json.replace(
            r#""nodes":[{"mesh":0}]"#,
            r#""nodes":[{"mesh":0,"translation":[-65,0,0]},{"mesh":0,"translation":[-63,0,0]}]"#,
        )
        .replace(
            r#""scenes":[{"nodes":[0]}]"#,
            r#""scenes":[{"nodes":[0,1]}]"#,
        )
    });
    let (mut sim, mut view, mut r, assets) = model_scene::setup_baked(
        model_scene::Args {
            count: 1,
            models: 1,
            shadow: false,
        },
        false,
        |mut solids| {
            solids.cull();
            solids
        },
        &baked,
    );
    sim.edit(|w| {
        w.query::<&mut Transform>()
            .for_each(|mut t| t.0.translation.x = 64.)
    });
    r.advance(&mut sim, &mut [&mut view], 2, &Settings::default());
    let mut frames = Vec::new();
    for ready in [false, true] {
        if ready {
            model_scene::load_with(&assets, &baked, &mut r, |arrival| {
                if stale {
                    arrival.inject(exact_game_3d::ArrivalFault::StaleBounds);
                }
            });
        }
        for keep in [false, true] {
            r.keep_all(keep);
            frames.push(model_scene::frame(&sim, &view, &mut r, frames.is_empty()));
        }
    }
    let pixels = device::draw(&mut gpu, &frames);
    assert_eq!(pixels.len(), 4);
    assert!(pixels[0] == pixels[1]);
    assert!(
        pixels[1] != pixels[3],
        "arrival must bring geometry into the view"
    );
    Some(pixels[2] == pixels[3])
}

#[test]
fn replay_from_the_same_save_has_identical_hashes_with_spatial_order() {
    use exact_game_core::{Settings, Sim};
    let args = room::Args {
        camera: true,
        moving: 2,
        ..Default::default()
    };
    let (mut original, mut first_view, mut first) = room::prepare(args, room::solids());
    let mut solids = room::solids();
    solids.cull();
    let (initial, mut replay_view, mut replay_renderer) = room::prepare(args, solids);
    let save = original.save();
    assert!(initial.save() == save);
    let mut replay = Sim::load::<room::Room>(&save).unwrap();
    for _ in 0..600 {
        first.advance(
            &mut original,
            &mut [&mut first_view],
            1,
            &Settings::default(),
        );
        replay_renderer.advance(
            &mut replay,
            &mut [&mut replay_view],
            1,
            &Settings::default(),
        );
        assert_eq!(original.hash(), replay.hash());
    }
    assert!(original.save() == replay.save());
}

#[test]
fn the_cell_width_and_rejection_leave_shader_selections_and_text_identical() {
    use exact_game_3d::SolidsFault;
    use exact_game_render_core::Renderer;
    let shaders = |cull, cell, seed| {
        let mut solids = room::solids();
        if cull {
            solids.cull();
        }
        if let Some(width) = cell {
            solids.cull_cell(width);
        }
        if seed {
            solids.inject(SolidsFault::DiffuseWithoutPi);
        }
        let mut r = Renderer::new(Default::default(), 1, 1);
        r.record_selections().unwrap();
        r.add(solids);
        (
            r.selections(),
            r.shaders().into_iter().map(|s| s.text).collect::<Vec<_>>(),
        )
    };
    let expected = shaders(false, None, false);
    assert!(!expected.1.is_empty());
    assert!(expected == shaders(true, None, false));
    assert!(expected == shaders(false, Some(7.5), false));
    #[cfg(debug_assertions)]
    assert!(expected != shaders(true, None, true));
}

#[test]
fn an_animated_host_and_its_socket_draw_every_part_throughout_the_tick() {
    use crate::{animation_scene, socket_scene};
    let (sim, view, mut r, _) = socket_scene::setup_for::<false>(
        socket_scene::Args {
            shadows: true,
            ..Default::default()
        },
        animation_scene::record(),
        true,
    );
    let mut frames = Vec::new();
    for phase in [0., 0.25, 0.5, 0.75, 1.] {
        let mut counts = Vec::new();
        for keep in [false, true] {
            r.keep_all(keep);
            let f = animation_scene::frame(&sim, &view, &mut r, phase, frames.is_empty());
            counts.push(
                f.commands
                    .iter()
                    .filter_map(|cmd| match cmd {
                        Command::DrawIndexed(_, _, span) => Some(span.end - span.start),
                        _ => None,
                    })
                    .sum::<u32>(),
            );
            frames.push(f);
        }
        assert_eq!(counts[0], counts[1]);
        assert!(counts[0] > 0);
    }
    if let Some(mut gpu) = device::device() {
        let pixels = device::draw(&mut gpu, &frames);
        assert_eq!(pixels.len(), 10);
        for pair in pixels.as_chunks::<2>().0 {
            assert!(pair[0] == pair[1]);
        }
    }
}

#[test]
fn a_crossing_record_draws_through_all_five_phases() {
    let Some(equal) = crossing(&[]) else {
        eprintln!("no drawing adapter for the crossing scene");
        return;
    };
    assert!(equal);
    #[cfg(debug_assertions)]
    if let Some(equal) = crossing(&[exact_game_render_core::RenderFault::CullCurrentCellOnly]) {
        assert!(!equal, "the destination alone clips the crossing cube");
    }
}

fn crossing(faults: &[exact_game_render_core::RenderFault]) -> Option<bool> {
    use crate::stage::{self, Item, Stage, CUBE, RED};
    use exact_game_core::Settings;
    use exact_gpu_device::{Handle, PresentTarget};
    let mut cube = Item::new(CUBE, RED, [-32., 0., 0.]);
    cube.moves = [32., 0., 0.];
    let stage = Stage {
        count: 1,
        items: [cube, Item::default(), Item::default(), Item::default()],
        height: 10.,
        sky: 0.2,
        sun: [0., -1., 0.],
        lux: 4.,
        ..Stage::default()
    };
    let mut gpu = device::device()?;
    let (mut sim, mut view, mut r) = stage::prepare_stage(stage, &[], faults, true);
    r.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let target = Handle::new(0, 1);
    let (mut frames, mut scene) = (Vec::new(), None);
    for phase in [0., 0.25, 0.5, 0.75, 1.] {
        for keep in [false, true] {
            r.keep_all(keep);
            let mut f = r.frame(&sim, &view, phase, PresentTarget::SharedTexture(target));
            stage::read_scene(&mut f, target, &mut scene);
            frames.push(f);
        }
    }
    let pixels = device::draw(&mut gpu, &frames);
    assert_eq!(pixels.len(), 20);
    assert!(
        pixels[3] != pixels[19],
        "the cube must cross the visible edge"
    );
    Some(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pair| pair[1] == pair[3]),
    )
}

#[test]
fn two_visible_panes_report_the_draws_in_the_linear_pass() {
    use crate::stage::{self, Item, Stage, PANE, RED_PANE};
    use exact_game_render_core::{PassTarget, ScheduledPass};
    use exact_gpu_device::{Handle, PresentTarget};
    let pane = Item::new(PANE, RED_PANE, [0.; 3]);
    for cull in [false, true] {
        let (sim, view, mut r) = stage::prepare_stage(
            Stage {
                count: 2,
                items: [pane, pane, Item::default(), Item::default()],
                height: 10.,
                ..Stage::default()
            },
            &[],
            &[],
            cull,
        );
        let passes = [ScheduledPass::color().target(PassTarget::Linear("panes", [64, 64]))];
        for keep in [false, true] {
            r.keep_all(keep);
            let report = r.report_scheduled(&sim, &view, 1., &passes);
            let frame = r.frame_scheduled(
                &sim,
                &view,
                1.,
                PresentTarget::SharedTexture(Handle::new(0, 1)),
                &passes,
            );
            let draws = frame
                .commands
                .iter()
                .filter(|c| matches!(c, Command::Draw(..) | Command::DrawIndexed(..)))
                .count();
            assert_eq!(draws, 2);
            assert_eq!(report.totals.draws, draws as u64);
        }
    }
}
