//! Compare clipped and retained pixels at an omitted view and a finite depth boundary.
use crate::{device, room, stage};
use exact_game_3d::{Material, MaterialId, Shape, ShapeId, Solid, Solids, Vertex};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_render_core::{PassTarget, ScheduledPass};
use exact_gpu_device::{Handle, PresentTarget};

struct Quad;
impl Game for Quad {
    type Args = Option<f32>;
    fn registration() -> Registration {
        Registration::new().list(exact_game_3d::list())
    }
    fn setup(w: &mut World, depth: &Option<f32>) {
        let translation = if let Some(z) = depth {
            Vec3::Z * *z
        } else {
            Vec3::X * 64.
        };
        w.spawn(Transform(Pose {
            translation,
            ..Pose::IDENTITY
        }));
    }
    fn tick(w: &mut World, _: &Input, depth: &Option<f32>) {
        if depth.is_none() {
            w.query::<&mut Transform>()
                .for_each(|mut p| p.0.translation.x = 64. - p.0.translation.x);
        }
    }
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(w: &Read, v: &mut ViewTick) {
        w.query::<&Transform>()
            .for_each_entity(|e, _| v.look(e, Solid::new(ShapeId(0), MaterialId(0))));
        v.camera(Camera::new(
            Pose {
                translation: Vec3::Z * 4.,
                ..Pose::IDENTITY
            },
            Lens::orthographic(4.),
        ));
    }
}

fn prepare(depth: Option<f32>) -> (Sim, View, exact_game_render_core::Renderer) {
    let mut solids = Solids::new();
    solids.cull();
    solids.shape(Shape {
        vertices: [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
            .map(|(x, y)| Vertex::new(Vec3::new(x, y, 0.), Vec3::Z))
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    });
    solids.material(Material::new([1.; 3]).emissive([2., 0., 0.]));
    room::prepare_sim(
        Sim::new::<Quad>(depth, 1, Identity::default()).unwrap(),
        solids,
        0,
    )
}

#[test]
fn returning_view_retains_the_previous_endpoint() {
    let Some(mut gpu) = device::device() else {
        return;
    };
    let (mut sim, mut view, mut r) = prepare(None);
    let first = room::draw(&sim, &view, &mut r, 1., true);
    r.advance(&mut sim, &mut [], 1, &Settings::default());
    r.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    let clipped = room::draw(&sim, &view, &mut r, 0., false);
    r.keep_all(true);
    let kept = room::draw(&sim, &view, &mut r, 0., false);
    let p = device::draw(&mut gpu, &[first, clipped, kept]);
    assert!(
        p[0] != p[2],
        "the retained quad is visible at the previous endpoint"
    );
    assert!(p[1] == p[2], "returning view clips the previous endpoint");
}

fn depth_pixels(z: f32, scale: f32, offset: f32) -> Option<(usize, bool)> {
    let mut gpu = device::device()?;
    let (sim, view, mut r) = prepare(Some(z));
    let mut scene = None;
    let mut frames = Vec::new();
    let target = Handle::new(0, 1);
    for keep in [false, true] {
        r.keep_all(keep);
        let mut m = [0.; 16];
        m[0] = 1.;
        m[5] = 1.;
        m[15] = 1.;
        m[10] = scale;
        m[14] = offset;
        let passes = [ScheduledPass::color()
            .target(PassTarget::Linear("scene", [64, 64]))
            .camera(m)];
        let mut f = r.frame_scheduled(
            &sim,
            &view,
            1.,
            PresentTarget::SharedTexture(target),
            &passes,
        );
        stage::read_scene(&mut f, target, &mut scene);
        frames.push(f);
    }
    let p = device::draw(&mut gpu, &frames);
    let red = p[3]
        .as_chunks::<8>()
        .0
        .iter()
        .filter(|p| device::half(u16::from_le_bytes([p[0], p[1]])) > 1.)
        .count();
    Some((red, p[1] == p[3]))
}

#[test]
fn rounded_depth_one_retains_the_emissive_quad() {
    if let Some((red, equal)) = depth_pixels(-65535.5, 2f32.powi(-24), 1. + 2f32.powi(-8)) {
        assert!(red > 0, "reference quad emits red");
        assert!(equal, "the rounded near plane clips the quad");
    }
}

#[test]
fn subnormal_depth_matches_the_device() {
    if let Some((red, equal)) = depth_pixels(-64., f32::from_bits(1 << 22), 2. * f32::MIN_POSITIVE)
    {
        eprintln!("subnormal depth: {red} emissive reference pixels, equal={equal}");
        assert!(equal, "a subnormal depth coefficient clips the quad");
    }
}
