//! A stage of a few solids under the sun, seen from straight above or below by
//! an orthographic camera that may slide along x each tick, drawn on this
//! machine's adapter; its float scene before any effect.
#![allow(dead_code)]

use crate::device;
use exact_game_3d::{AlphaMode, Environment, Fog, Material, Shadows, Shape, Solid, Solids};
use exact_game_3d::{MaterialId, ShapeId};
use exact_game_3d::{SolidsFault, Sun, Vertex};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_post::Post;
use exact_game_render_core::{RenderFault, Renderer, LINEAR_FORMAT, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Frame, Handle, PresentTarget, SampleCount, TextureDesc, TextureUsage,
};
use std::f32::consts::FRAC_PI_2;

/// The view's side in pixels; the camera sees `METRES` of it, a quarter metre a
/// pixel.
pub const SIDE: u32 = 64;
pub const METRES: f32 = 16.0;

/// The shapes: a ground of 40 metres a side facing up, a cube of a metre, a
/// leaf of 3.6 metres whose corner at its local (-1.8, 0) is transparent, and
/// a pane of two metres facing up.
pub const GROUND: u32 = 0;
pub const CUBE: u32 = 1;
pub const LEAF: u32 = 2;
pub const PANE: u32 = 3;
/// The materials: white and rough; grey; a double-sided cut-out leaf; red and
/// blue panes that give off light, half covering; red, single-sided; the
/// stage's own four (`Stage::own`); grey that casts no shadow; white that
/// receives none.
pub const WHITE: u32 = 0;
pub const GREY: u32 = 1;
pub const CUT: u32 = 2;
pub const RED_PANE: u32 = 3;
pub const BLUE_PANE: u32 = 4;
pub const RED: u32 = 5;
pub const OWN: u32 = 6;
pub const GREY_NO_CAST: u32 = 10;
pub const WHITE_NO_SHADE: u32 = 11;

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Item {
    pub shape: u32,
    pub material: u32,
    pub at: [f32; 3],
    pub scale: [f32; 3],
    /// A turn about x, in radians.
    pub turn: f32,
    /// Its scale's x changes sign each tick.
    pub flips: bool,
    /// How far it moves each tick.
    pub moves: [f32; 3],
}

impl Item {
    pub fn new(shape: u32, material: u32, at: [f32; 3]) -> Item {
        Item {
            shape,
            material,
            at,
            scale: [1.0; 3],
            turn: 0.0,
            flips: false,
            moves: [0.0; 3],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Stage {
    pub items: [Item; 4],
    pub count: u32,
    /// Looking up from below, not down from above.
    pub below: bool,
    /// The camera's height, and how far along x it moves each tick.
    pub height: f32,
    pub step: f32,
    /// The way the sun's light travels, and its illuminance; none when zero.
    pub sun: [f32; 3],
    pub lux: f32,
    /// The sun's cascades: none when zero.
    pub cascades: u32,
    pub size: u32,
    pub distance: f32,
    /// A sky of this luminance everywhere, lighting by its whole: none when zero.
    pub sky: f32,
    /// The sky's luminance at its zenith alone: black at the horizon and below.
    pub zenith_alone: bool,
    /// Four materials of a grey base, metallic and roughness each.
    pub own: [[f32; 3]; 4],
    /// The metres the camera sees across, when not `METRES`.
    pub metres: f32,
    /// Seen as the example sees: from `height` up and 6.5 back along z, turned
    /// 0.42 radians down, through a lens of 0.9 radians.
    pub perspective: bool,
}

/// Which item an entity shows.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Shows(pub u32);

components! { saved: [Shows], resources: [Stage] }

struct Play;

impl Game for Play {
    type Args = Stage;
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_3d::list())
            .list(exact_game_render_core::list())
            .list(list())
    }
    fn setup(w: &mut World, stage: &Stage) {
        w.insert_resource(*stage);
        for (n, item) in stage.items[..stage.count as usize].iter().enumerate() {
            let pose = Pose {
                translation: Vec3::new(item.at[0], item.at[1], item.at[2]),
                rotation: Quat::from_axis_angle(Vec3::X, item.turn),
                scale: Vec3::new(item.scale[0], item.scale[1], item.scale[2]),
            };
            let entity = w.spawn(Transform(pose));
            w.insert(entity, Shows(n as u32));
        }
    }
    fn tick(w: &mut World, _: &Input, stage: &Stage) {
        let items = stage.items;
        w.query::<(&Shows, &mut Transform)>()
            .for_each(|(shows, mut t)| {
                let item = items[shows.0 as usize];
                if item.flips {
                    t.0.scale.x = -t.0.scale.x;
                }
                t.0.translation += Vec3::new(item.moves[0], item.moves[1], item.moves[2]);
            });
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let stage = *out.resource::<Stage>(w);
            if stage.lux > 0.0 {
                let [x, y, z] = stage.sun;
                let sun = Sun::new(Vec3::new(x, y, z), stage.lux).shadows(stage.cascades > 0);
                out.instance("sun").look(sun);
            }
            if stage.sky > 0.0 {
                let sky = [stage.sky; 3];
                let below = if stage.zenith_alone { [0.0; 3] } else { sky };
                out.instance("sky").look(Environment {
                    zenith: sky,
                    horizon: below,
                    ground: below,
                    sun_disc: 0.0,
                    ambient: 1.0,
                    fog: Fog::default(),
                });
            }
        });
        p.each::<Shows>(w, |_, shows, out| {
            let item = out.resource::<Stage>(w).items[shows.0 as usize];
            let solid = Solid::new(ShapeId(item.shape), MaterialId(item.material));
            out.look(solid);
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let stage = *w.resource::<Stage>();
        let x = stage.step * w.tick().0 as f32;
        let (y, turn) = match stage.below {
            false => (stage.height, -FRAC_PI_2),
            true => (-stage.height, FRAC_PI_2),
        };
        let pose = Pose {
            translation: Vec3::new(x, y, 0.0),
            rotation: Quat::from_axis_angle(Vec3::X, turn),
            ..Pose::IDENTITY
        };
        if stage.perspective {
            let pose = Pose {
                translation: Vec3::new(0.0, stage.height, 6.5),
                rotation: Quat::from_axis_angle(Vec3::X, -0.42),
                ..Pose::IDENTITY
            };
            return v.camera(Camera::new(pose, Lens::perspective(0.9, 0.1)));
        }
        let metres = if stage.metres > 0.0 {
            stage.metres
        } else {
            METRES
        };
        v.camera(Camera::new(pose, Lens::orthographic(metres)));
    }
}

fn solids(stage: &Stage, faults: &[SolidsFault]) -> Solids {
    let mut solids = Solids::new();
    solids.shape(Shape::plane(20.0, 20.0));
    solids.shape(Shape::cuboid(Vec3::splat(0.5)));
    let corners = [
        (-1.8, 0.0, 0),
        (1.8, 0.0, 255),
        (1.8, 3.6, 255),
        (-1.8, 3.6, 255),
    ];
    solids.shape(Shape {
        vertices: corners
            .map(|(x, y, alpha)| {
                Vertex::new(Vec3::new(x, y, 0.0), Vec3::Z).colour([255, 255, 255, alpha])
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    });
    solids.shape(Shape::plane(1.0, 1.0));
    solids.material(Material::new([1.0; 3]).roughness(1.0));
    solids.material(Material::new([0.5; 3]).roughness(1.0));
    let leaf = Material::new([0.2, 0.6, 0.2]).alpha(AlphaMode::CutOut(0.5));
    solids.material(leaf.double_sided(true));
    for emitted in [[1000.0, 0.0, 0.0], [0.0, 0.0, 1000.0]] {
        let mut pane = Material::new([0.0; 3]).emissive(emitted);
        pane.base[3] = 0.5;
        solids.material(pane.alpha(AlphaMode::Blended).double_sided(true));
    }
    solids.material(Material::new([0.8, 0.1, 0.1]).roughness(1.0));
    for [grey, metallic, roughness] in stage.own {
        let own = Material::new([grey; 3]).metallic(metallic);
        solids.material(own.roughness(roughness));
    }
    solids.material(Material::new([0.5; 3]).roughness(1.0).casts(false));
    solids.material(Material::new([1.0; 3]).roughness(1.0).receives(false));
    solids.panes();
    if stage.cascades > 0 {
        let shadows = Shadows::new().cascades(stage.cascades).size(stage.size);
        solids.shadows(shadows.distance(stage.distance));
    }
    for fault in faults {
        solids.inject(*fault);
    }
    solids
}

/// The stage, a tick in, with a renderer of its solids.
pub fn prepare(
    stage: Stage,
    faults: &[SolidsFault],
    render: &[RenderFault],
) -> (Sim, View, Renderer) {
    prepare_stage(stage, faults, render, false)
}

pub(super) fn prepare_stage(
    stage: Stage,
    faults: &[SolidsFault],
    render: &[RenderFault],
    cull: bool,
) -> (Sim, View, Renderer) {
    let mut sim = Sim::new::<Play>(stage, 1, Identity::default()).unwrap();
    let size = Size {
        width: SIDE as f32,
        height: SIDE as f32,
    };
    let mut view = View::new(ViewId(0), size, 1.0).lit();
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    let mut producer = solids(&stage, faults);
    if cull {
        producer.cull();
    }
    renderer.add(producer);
    renderer.add(Post::builtins().lit());
    #[cfg(debug_assertions)]
    for fault in render {
        renderer.inject(*fault);
    }
    #[cfg(not(debug_assertions))]
    assert!(render.is_empty(), "a release build seeds nothing");
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    (sim, view, renderer)
}

/// The float scene of a frame at each phase given after each of `ticks` more
/// ticks, the first at the stage as prepared: red, green and blue a pixel.
pub fn scenes(
    stage: Stage,
    faults: &[SolidsFault],
    render: &[RenderFault],
    ticks: u32,
    phases: &[f32],
) -> Option<Vec<Vec<[f32; 3]>>> {
    draw_scenes(stage, faults, render, ticks, phases, false)
}

pub fn draw_scenes(
    stage: Stage,
    faults: &[SolidsFault],
    render: &[RenderFault],
    ticks: u32,
    phases: &[f32],
    cull: bool,
) -> Option<Vec<Vec<[f32; 3]>>> {
    let mut gpu = device::device()?;
    let (mut sim, mut view, mut renderer) = prepare_stage(stage, faults, render, cull);
    let (mut frames, mut scene) = (Vec::new(), None);
    for tick in 0..=ticks {
        if tick > 0 {
            renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        }
        for &phase in phases {
            let target = Handle::new(0, 1);
            let mut frame =
                renderer.frame(&sim, &view, phase, PresentTarget::SharedTexture(target));
            read_scene(&mut frame, target, &mut scene);
            frames.push(frame);
        }
    }
    let read = device::draw(&mut gpu, &frames);
    let scenes = read.chunks(2).map(|pair| {
        let half = pair[1].as_chunks::<2>().0.iter();
        let float: Vec<f32> = half
            .map(|h| device::half(u16::from_le_bytes([h[0], h[1]])))
            .collect();
        float
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2]])
            .collect()
    });
    Some(scenes.collect())
}

/// Makes the host's target with the first frame, and reads it and the float
/// scene back after each.
pub(super) fn read_scene(
    frame: &mut Frame,
    target: Handle<exact_gpu_device::Texture>,
    scene: &mut Option<Handle<exact_gpu_device::Texture>>,
) {
    if scene.is_none() {
        let desc = TextureDesc {
            size: exact_gpu_device::Size {
                width: SIDE,
                height: SIDE,
            },
            format: TARGET_FORMAT,
            usage: TextureUsage::RENDER_ATTACHMENT
                | TextureUsage::COPY_SRC
                | TextureUsage::TEXTURE_BINDING,
            samples: SampleCount::One,
            layers: 0,
        };
        frame
            .commands
            .insert(0, Command::CreateTexture(target, desc));
    }
    for command in &mut frame.commands {
        if let Command::CreateTexture(handle, desc) = command {
            if desc.format == LINEAR_FORMAT {
                desc.usage = desc.usage | TextureUsage::COPY_SRC;
                *scene = Some(*handle);
            }
        }
    }
    let scene = scene.expect("a lit view's first frame makes its float scene");
    frame.commands.push(Command::ReadTexture {
        texture: target,
        into: 1,
    });
    frame.commands.push(Command::ReadTexture {
        texture: scene,
        into: 2,
    });
}

/// The pixel a point of the ground lands on, seen from above by a camera at `x`.
pub fn pixel(world: Vec3, camera: f32) -> (usize, usize) {
    let per = METRES / SIDE as f32;
    let column = (world.x - camera + METRES * 0.5) / per;
    let row = (world.z + METRES * 0.5) / per;
    (column as usize, row as usize)
}

/// Where a point's shadow falls on the ground, under light travelling `sun`.
pub fn on_ground(point: Vec3, sun: Vec3) -> Vec3 {
    point + sun * (point.y / -sun.y)
}

/// Four planes, each tilted by `turn` and `long` metres long along their
/// tilt, at x of -6, -2, 2 and 6, seen from ten metres above: each plane's
/// middle in the float scene.
pub fn planes(stage: Stage, turn: f32, long: f32, faults: &[SolidsFault]) -> Option<[f32; 4]> {
    let mut stage = stage;
    for (n, item) in stage.items.iter_mut().enumerate().take(4) {
        let mut plane = Item::new(PANE, OWN + n as u32, [-6.0 + 4.0 * n as f32, 0.0, 0.0]);
        (plane.turn, plane.scale) = (turn, [1.0, 1.0, long * 0.5]);
        *item = plane;
    }
    stage.count = 4;
    stage.height = 10.0;
    let scene = scenes(stage, faults, &[], 0, &[1.0])?.remove(0);
    let side = SIDE as usize;
    Some([0, 1, 2, 3].map(|n| {
        let (x, y) = pixel(Vec3::new(-6.0 + 4.0 * n as f32, 0.0, 0.0), 0.0);
        scene[y * side + x][0]
    }))
}
