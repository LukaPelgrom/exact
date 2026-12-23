//! The visible cube is inserted at a band boundary while a full chunk splits, then survives a join.
use crate::{device, room};
use exact_game_3d::{Material, MaterialId, Shape, ShapeId, Solid, Solids};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_render_core::Place;

#[derive(Clone, Copy, Default, PartialEq, Data)]
struct Layout {
    earlier: u32,
    mixed: bool,
    step: u32,
}
components! { resources: [Layout] }

struct Edits;
impl Game for Edits {
    type Args = Layout;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_3d::list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, layout: &Layout) {
        w.insert_resource(*layout);
    }
    fn tick(w: &mut World, _: &Input, _: &Layout) {
        w.resource_mut::<Layout>().step += 1;
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let Layout {
                earlier,
                mixed,
                step,
            } = *out.resource::<Layout>(w);
            for i in 0..512u32 {
                if (step >= 2 && (255..511).contains(&i)) || (step >= 3 && i == 0) {
                    continue;
                }
                let x = if i < earlier { -2048. } else { 512. } + 16. * i as f32;
                let shape = u32::from(mixed && i >= earlier);
                out.instance(&i)
                    .look(Solid::new(ShapeId(shape), MaterialId(0)))
                    .look(Place(Pose {
                        translation: Vec3::X * x,
                        ..Pose::IDENTITY
                    }));
            }
            if step > 0 {
                let stretch = match step {
                    1 => 1.,
                    2 => 2.,
                    _ => -2.,
                };
                out.instance(&512u32)
                    .look(Solid::new(ShapeId(0), MaterialId(0)))
                    .look(Place(Pose {
                        rotation: Quat::from_axis_angle(Vec3::Z, (step - 1) as f32 * 0.4),
                        scale: Vec3::new(stretch, 1., 1.),
                        ..Pose::IDENTITY
                    }));
            }
        });
    }
    fn view(_: &Read, view: &mut ViewTick) {
        view.camera(Camera::new(
            Pose {
                translation: Vec3::Z * 6.,
                ..Pose::IDENTITY
            },
            Lens::orthographic(6.),
        ));
    }
}

#[test]
fn a_visible_insert_survives_a_full_chunk_split_and_a_sparse_join() {
    for (earlier, mixed) in [(0, false), (0, true), (63, false), (63, true)] {
        let mut solids = Solids::new();
        solids.cull();
        solids.shape(Shape::cuboid(Vec3::splat(0.5)));
        solids.shape(Shape::cuboid(Vec3::splat(0.25)));
        solids.material(Material::new([1.; 3]).emissive([2., 0., 0.]));
        let sim = Sim::new::<Edits>(
            Layout {
                earlier,
                mixed,
                step: 0,
            },
            1,
            Identity::default(),
        )
        .unwrap();
        let (mut sim, mut view, mut renderer) = room::prepare_sim(sim, solids, 0);
        let mut frames = Vec::new();
        for step in 0..4 {
            if step > 0 {
                renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
            }
            for phase in [0., 0.25, 0.5, 0.75, 1.] {
                for keep in [false, true] {
                    renderer.keep_all(keep);
                    let frame = room::draw(&sim, &view, &mut renderer, phase, frames.is_empty());
                    if keep && phase == 1. {
                        let mut chunks = Vec::new();
                        for cmd in &frame.commands {
                            if let exact_gpu_device::Command::DrawIndexed(_, _, span) = cmd {
                                if !chunks.contains(&(span.start / 512)) {
                                    chunks.push(span.start / 512);
                                }
                            }
                        }
                        assert_eq!(chunks.len(), [1, 2, 2, 1][step]);
                    }
                    frames.push(frame);
                }
            }
        }
        if let Some(mut gpu) = device::device() {
            let pixels = device::draw(&mut gpu, &frames);
            assert_eq!(pixels.len(), 40);
            assert!(
                pixels[1] != pixels[11],
                "the inserted cube must change the reference"
            );
            for pair in pixels.as_chunks::<2>().0 {
                assert!(pair[0] == pair[1]);
            }
            assert!(pixels[19] != pixels[29], "stretching changes the picture");
            assert!(pixels[1] != pixels[39], "the joined cube stays visible");
        }
    }
}
