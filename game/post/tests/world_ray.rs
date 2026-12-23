//! `post_world_ray` against the camera's own geometry: a game's effect writes one
//! number of each pixel's ray as the bits of a float, and the expected number is
//! worked out in `f64` from the pose, the lens and the boxes in view.
#![cfg(not(target_arch = "wasm32"))]

use crate::multipass_depth::{box_model, look_at, readback, try_submit};
use exact_game_core::math::{tan, Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_mesh::{Mesh, Meshes, ModelId};
use exact_game_post::*;
use exact_game_render_core::{Place, Renderer, TARGET_FORMAT};
use exact_gpu_device::{
    Capabilities, Command, Frame, Handle, PresentTarget, SampleCount, Size as GpuSize, TextureDesc,
    TextureUsage,
};
use exact_gpu_wgpu::WgpuDevice;

const SIZE: [u32; 2] = [63, 47];
const SKY: f64 = 1e9;
/// How far the shared position of a pixel may stand from the end of its ray.
const APART: usize = 9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
struct Shot {
    target: Vec3,
    eye: Vec3,
    shift: Vec2,
    orthographic: bool,
    /// The size of everything in view, and of an orthographic view a quarter of
    /// its height. The light is a ball of this radius around the target.
    scale: f32,
    /// Where the box that covers half of the ball stands, from the target
    /// towards the eye, in scales; behind the ball when negative.
    cover: f32,
    /// Which number the effect writes.
    show: u32,
}

/// Writes one number of the pixel's ray, or how much of the ball it crosses
/// before the first surface.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub(super) struct Probe {
    show: u32,
    ball: [f32; 4],
}
components! { resources: [Shot], looks: [Probe], }

impl Effect for Probe {
    const NAME: &'static str = "ray-probe";
    const DEPTH: bool = true;
    const GLOBALS: bool = true;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "show",
            blend: ParameterKind::Step,
        },
        SnippetField {
            name: "ball",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.step(self.show);
        out.vec4(self.ball);
    }
    const WGSL: &'static str = r#"
fn glow(ray: PostWorldRay, ball: vec4f) -> f32 {
    let to = ball.xyz - ray.origin;
    let middle = dot(to, ray.direction);
    let away = to - ray.direction * middle;
    let half = sqrt(max(ball.w * ball.w - dot(away, away), 0.0));
    return max(min(middle + half, ray.distance) - max(middle - half, 0.0), 0.0);
}
fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    var ray = post_world_ray(point, depth.x);
    let show = u32(p[0].x);
    var value = 0.0;
    if (show < 3u) { value = ray.origin[show]; }
    else if (show < 6u) { value = ray.direction[show - 3u]; }
    else if (show == 6u) { value = ray.distance; }
    else if (show == 9u) {
        let at = post_world_at(transpose(exact_globals.view_proj), point, depth.x);
        value = distance(at, ray.origin + ray.direction * ray.distance);
    }
    else {
        // The last number is the length as if nothing stood before the ball.
        if (show == 8u) { ray.distance = 1e9; }
        value = glow(ray, p[1]);
    }
    let bytes = unpack4x8unorm(bitcast<u32>(value));
    return vec4f(post_srgb_to_linear(bytes.rgb), bytes.a);
}
"#;
}

struct Lamp;
impl Game for Lamp {
    type Args = Shot;
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_mesh::list())
            .list(exact_game_render_core::list())
            .list(list())
    }
    fn setup(w: &mut World, shot: &Shot) {
        w.insert_resource(*shot);
    }
    fn tick(_: &mut World, _: &Input, _: &Shot) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let shot = *w.resource::<Shot>();
        p.global(|out| {
            for (name, (centre, half)) in ["cover", "floor"].into_iter().zip(shot.boxes()) {
                out.instance(name)
                    .look(Place(Pose {
                        translation: centre,
                        scale: half * 2.0,
                        ..Pose::IDENTITY
                    }))
                    .look(Mesh {
                        model: ModelId(0),
                        tint: [255; 4],
                    });
            }
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let shot = *w.resource::<Shot>();
        v.camera(Camera::new(shot.pose(), shot.lens()));
        let t = shot.target;
        v.post(Probe {
            show: shot.show,
            ball: [t.x, t.y, t.z, shot.scale],
        });
    }
}

type V = [f64; 3];
fn wide(v: Vec3) -> V {
    [v.x, v.y, v.z].map(f64::from)
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn along(a: V, b: V, t: f64) -> V {
    std::array::from_fn(|i| a[i] + b[i] * t)
}

impl Shot {
    fn pose(&self) -> Pose {
        look_at(self.eye, self.target)
    }
    fn lens(&self) -> Lens {
        if self.orthographic {
            Lens::orthographic(4.0 * self.scale)
        } else {
            Lens::perspective(0.8, 0.1)
        }
        .with_shift(self.shift)
    }
    /// The cover, whose right side passes through the ball's centre, and a floor
    /// that ends within the picture, so that some pixels are sky.
    fn boxes(&self) -> [(Vec3, Vec3); 2] {
        let to_eye = (self.eye - self.target).normalize_or_zero();
        [
            (
                to_eye * self.cover - Vec3::X * 0.75,
                Vec3::new(0.75, 1.5, 0.1),
            ),
            (Vec3::Y * -1.3, Vec3::new(1.5, 0.1, 1.5)),
        ]
        .map(|(from, half)| (self.target + from * self.scale, half * self.scale))
    }
    /// The seven numbers of the ray through `at`, in pixels, and the covered and
    /// uncovered lengths of it within the ball.
    fn expected(&self, at: [f64; 2]) -> [f64; 9] {
        let pose = self.pose();
        let [right, up, back] =
            [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| wide(pose.rotation.rotate(axis)));
        let [w, h] = SIZE.map(f64::from);
        let x = at[0] / w * 2.0 - 1.0 - f64::from(self.shift.x);
        let y = 1.0 - at[1] / h * 2.0 - f64::from(self.shift.y);
        let eye = wide(self.eye);
        let (origin, direction) = if self.orthographic {
            let half = 2.0 * f64::from(self.scale);
            let side = along(along(eye, right, x * half * w / h), up, y * half);
            (along(side, back, 1000.0), back.map(|v| -v))
        } else {
            let t = f64::from(tan(0.4));
            let ray = along(along(back.map(|v| -v), right, x * t * w / h), up, y * t);
            let length = dot(ray, ray).sqrt();
            (along(eye, ray, 0.1), ray.map(|v| v / length))
        };
        let distance = self
            .boxes()
            .into_iter()
            .filter_map(|(centre, half)| {
                let (centre, half) = (wide(centre), wide(half));
                let (mut from, mut to) = (0.0f64, SKY);
                for i in 0..3 {
                    let ends = [-1.0, 1.0]
                        .map(|side| (centre[i] + side * half[i] - origin[i]) / direction[i]);
                    from = from.max(ends[0].min(ends[1]));
                    to = to.min(ends[0].max(ends[1]));
                }
                (from <= to).then_some(from)
            })
            .fold(SKY, f64::min);
        let to = along(wide(self.target), origin, -1.0);
        let middle = dot(to, direction);
        let away = along(to, direction, -middle);
        let ball = f64::from(self.scale);
        let half = (ball * ball - dot(away, away)).max(0.0).sqrt();
        let lit = |end: f64| (end.min(middle + half) - (middle - half)).max(0.0);
        let [ox, oy, oz] = origin;
        let [dx, dy, dz] = direction;
        [ox, oy, oz, dx, dy, dz, distance, lit(distance), lit(SKY)]
    }
}

struct Gpu {
    device: WgpuDevice,
    renderer: Renderer,
    seq: u64,
}
impl Gpu {
    fn new() -> Gpu {
        let mut device = pollster::block_on(WgpuDevice::new(Capabilities::default())).unwrap();
        let mut meshes = Meshes::new();
        meshes.model(box_model([255; 4]));
        let mut renderer = Renderer::for_post(Capabilities::default(), 1, 1);
        renderer.add(meshes);
        renderer.add(post!(Probe));
        let mut seq = 0;
        let target = TextureDesc {
            size: GpuSize {
                width: SIZE[0],
                height: SIZE[1],
            },
            format: TARGET_FORMAT,
            usage: TextureUsage::RENDER_ATTACHMENT
                | TextureUsage::TEXTURE_BINDING
                | TextureUsage::COPY_SRC,
            samples: SampleCount::One,
            layers: 0,
        };
        let create = Frame {
            commands: vec![Command::CreateTexture(Handle::new(1, 1), target)],
            bytes: Vec::new(),
        };
        try_submit(&mut device, &mut seq, &create).unwrap();
        Gpu {
            device,
            renderer,
            seq,
        }
    }
    fn draw(&mut self, shot: Shot) -> Vec<f64> {
        let mut sim = Sim::new::<Lamp>(shot, 1, Identity::default()).unwrap();
        let [width, height] = SIZE.map(|n| n as f32);
        let mut view = View::new(ViewId(0), Size { width, height }, 1.0);
        self.renderer
            .advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        let target = Handle::new(1, 1);
        let present = PresentTarget::SharedTexture(target);
        let frame = self.renderer.frame(&sim, &view, 1.0, present);
        try_submit(&mut self.device, &mut self.seq, &frame).unwrap();
        readback(&mut self.device, &mut self.seq, target, SIZE)
            .unwrap()
            .into_iter()
            .enumerate()
            .map(|(i, bytes)| {
                let value = f32::from_le_bytes(bytes);
                assert!(value.is_finite(), "{shot:?} pixel {i} returned {value}");
                f64::from(value)
            })
            .collect()
    }
}

/// Whether the pixel is within a hundredth of the edge of a box, where the
/// rasterizer may choose either side.
fn at_an_edge(shot: &Shot, at: [f64; 2]) -> bool {
    let distance = |dx, dy| shot.expected([at[0] + dx, at[1] + dy])[6];
    let here = distance(0.0, 0.0);
    [(0.01, 0.0), (-0.01, 0.0), (0.0, 0.01), (0.0, -0.01)]
        .iter()
        .any(|&(dx, dy)| (distance(dx, dy) - here).abs() > 0.05 * f64::from(shot.scale))
}

#[test]
fn a_games_effect_finds_the_ray_and_the_first_surface() {
    let mut gpu = Gpu::new();
    let near = Vec3::new(0.3, 0.2, -0.5);
    let far = Vec3::new(1500.0, 40.0, -900.0);
    let front = Vec3::new(0.4, 1.1, 5.0);
    let turned = Vec3::new(-2.6, 2.0, 3.8);
    let shift = Vec2::new(0.3, -0.2);
    let shots = [
        (near, front, Vec2::ZERO, false, 1.0, 2.0),
        (near, turned, Vec2::ZERO, false, 1.0, 2.0),
        (near, turned, shift, false, 1.0, 2.0),
        (near, front, Vec2::ZERO, false, 1.0, -2.0),
        (near, front, Vec2::ZERO, true, 1.0, 2.0),
        (near, turned, shift, true, 1.0, 2.0),
        (far, turned, shift, false, 1.0, 2.0),
        (far, turned, shift, true, 1.0, 2.0),
        (near, turned, shift, false, 50.0, 2.0),
        (near, turned, shift, true, 50.0, 2.0),
    ];
    for (target, from, shift, orthographic, scale, cover) in shots {
        let shot = Shot {
            target,
            eye: target + from * scale,
            shift,
            orthographic,
            scale,
            cover,
            show: 0,
        };
        let drawn: Vec<Vec<f64>> = (0..=APART as u32)
            .map(|show| gpu.draw(Shot { show, ..shot }))
            .collect();
        let (mut worst, mut apart, mut sky, mut covered) = ([0.0f64; 9], 0.0f64, 0, 0);
        for i in 0..(SIZE[0] * SIZE[1]) as usize {
            let (x, y) = (i % SIZE[0] as usize, i / SIZE[0] as usize);
            let at = [x as f64 + 0.5, y as f64 + 0.5];
            if at_an_edge(&shot, at) {
                continue;
            }
            let expected = shot.expected(at);
            for (n, worst) in worst.iter_mut().enumerate() {
                *worst = worst.max((drawn[n][i] - expected[n]).abs());
            }
            sky += usize::from(expected[6] == SKY);
            if expected[6] < SKY {
                apart = apart.max(drawn[APART][i]);
            }
            covered += usize::from(expected[8] - expected[7] > 0.5 * f64::from(scale));
        }
        // A position is a millimetre off at a scale of one, and far from the world's
        // origin a few steps of its own rounding.
        let scale = f64::from(scale);
        let place = 1e-3 * scale + 2e-6 * f64::from(target.x);
        let length = 1e-2 * scale;
        let limits = [
            place, place, place, 1e-6, 1e-6, 1e-6, length, length, length,
        ];
        assert!(
            worst.iter().zip(limits).all(|(w, limit)| *w < limit),
            "{shot:?}: {worst:?}"
        );
        assert!(apart < place, "{shot:?}: {apart} apart");
        assert!(sky > 1000, "{shot:?}: {sky} pixels of sky");
        // A cover before the ball hides its light, and one behind it hides none.
        if cover > 0.0 {
            assert!(covered > 150, "{shot:?}: {covered} covered pixels");
        } else {
            assert_eq!(covered, 0, "{shot:?}");
        }
    }
}
