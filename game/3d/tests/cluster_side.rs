//! A lamp wholly beside the view takes no cell and no place among the 256, at any depth.
//! One that reaches into the view keeps the cells it reaches.
#![cfg(not(target_arch = "wasm32"))]
use crate::device;
use crate::grid_scene;
use crate::grid_scene::buffers::Storage;
use exact_game_3d::{Lamp, MaterialId, ShapeId, Solid};
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::*;
use exact_game_post::Post;
use exact_game_render_core::{Place, Renderer};
use grid_scene::{draw, reference, solids, view, Scene, State};
const SIZE: [u32; 2] = [128, 128];
const WALL_LAMP: Vec3 = Vec3::new(0.0, 0.0, -3.8);
/// A grid of small lamps nearer than the wall lamp, one lamp at `side`, and the wall
/// lamp last. `small` of 255 puts 257 lamps in the scene when there is one at `side`.
fn scene(small: usize, side: Option<(Vec3, f32)>) -> State {
    let mut s = State {
        count: 257,
        ..State::default()
    };
    for (i, l) in s.lights[..255].iter_mut().enumerate() {
        l.enabled = i < small;
        l.range = 0.018;
        l.pose.translation = Vec3::new(
            (i % 17) as f32 * 0.069 - 0.552,
            (i / 17) as f32 * 0.07 - 0.49,
            -1.7,
        );
    }
    match side {
        Some((at, range)) => {
            s.lights[255].pose.translation = at;
            s.lights[255].range = range;
        }
        None => s.lights[255].enabled = false,
    }
    s.lights[256].pose.translation = WALL_LAMP;
    s.lights[256].range = 1.0;
    s.lights[256].intensity = 18.0;
    s.lights[256].colour = [1.0, 0.42, 0.12];
    s
}
struct Drawn {
    /// The grid's cells, sixteen bytes each.
    cells: Vec<u8>,
    /// The uploaded index of the lamp at `side`.
    side: Option<u8>,
    wall_lamp: bool,
    pixels: Option<Vec<u8>>,
}
impl Drawn {
    fn holds(&self, cell: usize) -> bool {
        let c = &self.cells[cell * 16..cell * 16 + 16];
        self.side
            .is_some_and(|n| c[1..c[0] as usize + 1].contains(&n))
    }
    fn side_cells(&self) -> usize {
        (0..reference::CELLS).filter(|c| self.holds(*c)).count()
    }
}
fn drawn(small: usize, side: Option<(Vec3, f32)>, cull: bool, picture: bool) -> Drawn {
    let mut sim = Sim::new::<Scene>(scene(small, side), 1, Identity::default()).unwrap();
    let mut v = view(SIZE);
    let mut r = Renderer::new(Default::default(), 1, 1);
    let mut solids = solids();
    if cull {
        solids.cull();
    }
    r.add(solids);
    r.add(Post::builtins().lit());
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let frame = draw(&sim, &v, &mut r, SIZE, true);
    let mut storage = Storage::default();
    storage.apply(&frame);
    let index = |at: Vec3| {
        let lamps = storage.get(11)[..256 * 64].as_chunks::<64>().0;
        lamps
            .iter()
            .position(|l| l[..12] == [at.x, at.y, at.z].map(f32::to_le_bytes).concat())
    };
    Drawn {
        cells: storage.get(10)[reference::HEADER..].to_vec(),
        side: side.and_then(|(at, _)| index(at)).map(|n| n as u8),
        wall_lamp: index(WALL_LAMP).is_some(),
        pixels: picture
            .then(device::device)
            .flatten()
            .map(|mut gpu| device::draw(&mut gpu, &[frame]).remove(0)),
    }
}
fn lit(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 20)
        .count()
}
fn centre(pixels: &[u8]) -> [u8; 4] {
    let at = ((SIZE[1] / 2 * SIZE[0] + SIZE[0] / 2) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}
#[test]
fn a_lamp_beside_the_view_at_the_near_depth_displaces_no_visible_lamp() {
    for cull in [false, true] {
        let without = drawn(255, None, cull, true);
        assert!(without.wall_lamp);
        match &without.pixels {
            Some(p) => assert!(centre(p) == [255; 4] && lit(p) > 3000, "{}", lit(p)),
            None => eprintln!("pictures not compared: no adapter"),
        }
        // The sphere clears the right plane by 0.41 m. It crosses the near plane's
        // depth at the first position only. With 254 small lamps the view has 256
        // lamps and uploads them all; with 255 it keeps the nearest 256 in view.
        // The small lamps reach no surface, so the picture is the wall lamp's alone.
        for (z, small) in [(-1.099, 255), (-1.101, 255), (-1.099, 254)] {
            let d = drawn(small, Some((Vec3::new(2.1, 0.0, z), 1.0)), cull, true);
            assert_eq!(d.side_cells(), 0, "cull {cull} z {z} small {small}");
            assert_eq!(d.side.is_some(), small == 254);
            assert!(d.wall_lamp, "cull {cull} z {z} small {small}");
            assert!(
                d.pixels == without.pixels,
                "cull {cull} z {z} small {small}"
            );
        }
    }
}
#[test]
fn a_lamp_crossing_into_the_view_at_the_near_depth_keeps_its_cells() {
    // The sphere spans depths 0.05 to 1.25 and reaches 0.2 m inside the right plane
    // at its own depth, so it lights the view and takes a place among the 256.
    let (side, range) = (Vec3::new(0.7, 0.0, -0.65), 0.6);
    for cull in [false, true] {
        let d = drawn(255, Some((side, range)), cull, false);
        assert!(d.side.is_some() && !d.wall_lamp);
        // Every cell with a point of the sphere inside the frustum lists the lamp.
        let ends: [f32; 25] = std::array::from_fn(|i| 0.1 * 10000f32.powf(i as f32 / 24.0));
        let span = 0.45f32.tan();
        let mut inside = 0;
        for i in 0..40u32.pow(3) {
            let unit = |n: u32| (n % 40) as f32 / 19.5 - 1.0;
            let offset = Vec3::new(unit(i), unit(i / 40), unit(i / 1600)) * range;
            let p = side + offset;
            let depth = -p.z;
            let (u, w) = (p.x / (depth * span), p.y / (depth * span));
            if offset.length() > range || depth < 0.1 || u.abs() >= 1.0 || w.abs() >= 1.0 {
                continue;
            }
            let x = ((u * 0.5 + 0.5) * 16.0) as usize;
            let y = ((-w * 0.5 + 0.5) * 9.0) as usize;
            let z = ends[1..24].iter().filter(|e| **e <= depth).count();
            assert!(d.holds((z * 9 + y) * 16 + x), "{p:?} in cell {x} {y} {z}");
            inside += 1;
        }
        assert!(inside > 1000, "{inside}");
        // The sphere stays right of the view's centre, and so do its cells.
        assert!((0..reference::CELLS).all(|c| c % 16 >= 8 || !d.holds(c)));
    }
}
/// Fifteen lamps, so that no cell ranks its occupants, under any lens.
#[derive(Clone, Copy, Default, PartialEq, Data)]
struct Lamps {
    /// Each lamp's position and range.
    lamps: [[f32; 4]; 15],
    eye: Pose,
    /// A field of view and a near plane, or zero and an orthographic height.
    lens: [f32; 2],
    shift: [f32; 2],
}
impl Lamps {
    fn camera(&self) -> Camera {
        let lens = if self.lens[0] == 0.0 {
            Lens::orthographic(self.lens[1])
        } else {
            Lens::perspective(self.lens[0], self.lens[1])
        };
        Camera::new(
            self.eye,
            lens.with_shift(Vec2::new(self.shift[0], self.shift[1])),
        )
    }
}
components! { resources: [Lamps] }
struct Lensed;
impl Game for Lensed {
    type Args = Lamps;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_3d::list())
            .list(exact_game_3d::lamp_list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, a: &Lamps) {
        w.insert_resource(*a);
    }
    fn tick(_: &mut World, _: &Input, _: &Lamps) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let s = out.resource::<Lamps>(w);
            out.instance("wall")
                .look(Solid::new(ShapeId(0), MaterialId(0)))
                .look(Place(Pose::IDENTITY));
            for (i, [x, y, z, range]) in s.lamps.into_iter().enumerate() {
                out.instance(&(i as u32))
                    .look(Place(Pose {
                        translation: Vec3::new(x, y, z),
                        ..Pose::IDENTITY
                    }))
                    .look(Lamp::new([1.0; 3], 1.0, range));
            }
        });
    }
    fn view(w: &Read, out: &mut ViewTick) {
        out.camera(w.resource::<Lamps>().camera());
        out.cut_camera();
    }
}
/// Each lamp's cells as the grid lists them: columns, rows and slices, or zeros for none.
/// Beside them, the slice of a depth by the boundaries the grid publishes.
fn bounds(s: &Lamps, size: [u32; 2]) -> ([[usize; 6]; 15], impl Fn(f32) -> usize) {
    let mut sim = Sim::new::<Lensed>(*s, 1, Identity::default()).unwrap();
    let mut v = view(size);
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.add(solids());
    r.add(Post::builtins().lit());
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let mut storage = Storage::default();
    storage.apply(&draw(&sim, &v, &mut r, size, true));
    let lamps = storage.get(11)[..15 * 64].as_chunks::<64>().0;
    let grid = storage.get(10);
    let bounds = std::array::from_fn(|n| {
        // Up to 256 lamps upload in the order of their instances. A position that is
        // not finite arrives as three NaNs.
        let at = s.lamps[n];
        assert!(
            at.iter().any(|v| !v.is_finite())
                || lamps[n][..16] == at.map(f32::to_le_bytes).concat()
        );
        let n = n as u8;
        let mut b = [usize::MAX, 0, usize::MAX, 0, usize::MAX, 0];
        for (cell, c) in grid[reference::HEADER..]
            .as_chunks::<16>()
            .0
            .iter()
            .enumerate()
        {
            if c[1..c[0] as usize + 1].contains(&n) {
                for (a, at) in [cell % 16, cell / 16 % 9, cell / 144]
                    .into_iter()
                    .enumerate()
                {
                    b[a * 2] = b[a * 2].min(at);
                    b[a * 2 + 1] = b[a * 2 + 1].max(at + 1);
                }
            }
        }
        if b[1] == 0 {
            [0; 6]
        } else {
            b
        }
    });
    let ends: Vec<f32> = grid[64..156]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|e| f32::from_le_bytes(*e))
        .collect();
    (bounds, move |depth| {
        ends.iter().filter(|e| **e <= depth).count()
    })
}
fn eye() -> Pose {
    Pose {
        translation: Vec3::new(3.0, -2.0, 5.0),
        rotation: Quat::from_axis_angle(Vec3::new(0.6, 0.8, 0.0), 0.7),
        ..Pose::IDENTITY
    }
}
/// A lamp whose centre is `p` in the camera's frame.
fn lamp(p: Vec3, range: f32) -> [f32; 4] {
    let at = eye().translation + eye().rotation.rotate(p);
    [at.x, at.y, at.z, range]
}
struct Random(u32);
impl Random {
    /// The next value in -1 to 1.
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f64 / (1 << 23) as f64 - 1.0
    }
}
/// This reference shares no arithmetic with the bound: it measures each centre's distance
/// to the side planes in double precision, and it finds a point's cell from its own
/// projection.
#[test]
fn a_sphere_outside_a_side_reaches_no_cell_and_one_inside_lists_its_points() {
    let mut cases = vec![
        ([0.0, 6.0], [0.0; 2], [64, 36]),
        ([0.0, 0.5], [0.4, -0.3], [36, 64]),
    ];
    for fov in [0.001, 0.9, 3.1] {
        for near in [0.00001, 0.1, 2.0] {
            cases.push(([fov, near], [0.0; 2], [64, 36]));
            cases.push(([fov, near], [-0.6, 0.25], [36, 64]));
        }
    }
    let mut random = Random(0x9e37_79b9);
    let (mut outside, mut points) = (0, 0);
    for (lens, shift, size) in cases {
        let ortho = lens[0] == 0.0;
        let near = if ortho { -1000.0 } else { lens[1] as f64 };
        let y = if ortho {
            lens[1] as f64 * 0.5
        } else {
            (lens[0] as f64 * 0.5).tan()
        };
        let span = [y * size[0] as f64 / size[1] as f64, y];
        // Rays through the view at `depth` span these offsets on an axis.
        let sides = |a: usize, depth: f64| {
            let scale = if ortho { 1.0 } else { depth };
            [-1.0, 1.0].map(|end| (end - shift[a] as f64) * span[a] * scale)
        };
        for scene in 0..40 {
            // Depths on both sides of the near plane, at three scales.
            let extent = [0.01, 1.0, 40.0][scene % 3] * if ortho { 1.0 } else { near.max(0.05) };
            let spheres: [(f64, [f64; 2], f64); 15] = std::array::from_fn(|_| {
                let depth = if ortho {
                    random.next() * 1100.0
                } else {
                    near + random.next() * 3.0 * extent
                };
                let reach = span[0].max(span[1]) * if ortho { 1.0 } else { depth.abs() + extent };
                let centre = [0, 1].map(|_| random.next() * (reach + extent) * 1.5);
                (depth, centre, (random.next() * 0.45 + 0.55) * 2.0 * extent)
            });
            let s = Lamps {
                lamps: spheres.map(|(depth, centre, range)| {
                    let p = Vec3::new(centre[0] as f32, centre[1] as f32, -depth as f32);
                    lamp(p, range as f32)
                }),
                eye: eye(),
                lens,
                shift,
            };
            let (bounds, slice) = bounds(&s, size);
            for ((depth, centre, range), b) in spheres.into_iter().zip(bounds) {
                // A lamp's position has single precision in the world.
                let error = 1e-4 * (1.0 + range);
                let clears = (0..2).any(|a| {
                    let [lo, hi] = sides(a, 1.0);
                    let distance = |offset: f64, end: f64| {
                        if ortho {
                            (centre[a] - offset) * end
                        } else {
                            (centre[a] - offset * depth) * end / (1.0 + offset * offset).sqrt()
                        }
                    };
                    distance(lo, -1.0).max(distance(hi, 1.0)) > range + error
                });
                if clears {
                    assert_eq!(b, [0; 6], "{lens:?} {shift:?} {centre:?} {depth} {range}");
                    outside += 1;
                    continue;
                }
                for _ in 0..24 {
                    let offset = [0; 3].map(|_| random.next());
                    let length = offset.iter().map(|o| o * o).sum::<f64>().sqrt();
                    if length > 1.0 || range < error {
                        continue;
                    }
                    let q = [0, 1].map(|a| centre[a] + offset[a] * (range - error));
                    let depth = depth + offset[2] * (range - error);
                    let at = [0, 1].map(|a| {
                        let [lo, hi] = sides(a, depth);
                        (q[a] - lo) / (hi - lo)
                    });
                    // Points at the frustum's surface may round into either side.
                    if depth < near + near.abs() * 0.0001
                        || at.iter().any(|u| !(0.0001..0.9999).contains(u))
                    {
                        continue;
                    }
                    let cell = [
                        (at[0] * 16.0) as usize,
                        ((1.0 - at[1]) * 9.0) as usize,
                        slice(depth as f32),
                    ];
                    assert!(
                        (0..3).all(|a| (b[a * 2]..b[a * 2 + 1]).contains(&cell[a])),
                        "{lens:?} {shift:?} {centre:?} {depth} {range}: {cell:?} outside {b:?}"
                    );
                    points += 1;
                }
            }
        }
    }
    assert!(outside > 2000 && points > 2000, "{outside} {points}");
}
#[test]
fn bounds_at_the_edges_of_their_inputs() {
    let slope = 0.45f32.tan();
    let normal = (1.0 + slope * slope).sqrt();
    // A centre 1.5 m outside the right plane at the near plane's depth.
    let beside = Vec3::new(slope * 0.1 + 1.5 * normal, 0.0, -0.1);
    let s = Lamps {
        lamps: [
            // Around the camera, and across the near plane on the axis.
            lamp(Vec3::ZERO, 1.0),
            lamp(Vec3::new(0.0, 0.0, 0.3), 1.0),
            lamp(Vec3::new(0.0, 0.0, -0.3), 0.25),
            // Behind the camera, and wholly nearer than the near plane.
            lamp(Vec3::new(0.0, 0.0, 1.0), 1.05),
            lamp(Vec3::new(0.0, 0.0, -0.04), 0.05),
            // Clear of the right plane, crossing it, and tangent to it.
            lamp(beside, 1.49),
            lamp(beside + Vec3::new(0.0, 0.0, 0.0001), 1.51),
            lamp(beside + Vec3::new(0.0, 0.0001, 0.0), 1.5),
            // Positions that are not finite. Registration refuses such a range.
            [f32::NAN, 0.0, 3.0, 1.0],
            [3.0, -2.0, f32::NAN, 1.0],
            [f32::INFINITY, -2.0, 3.0, 1.0],
            [3.0, f32::NEG_INFINITY, 3.0, 1.0],
            [3.0, -2.0, f32::NEG_INFINITY, 1.0],
            [3.0, -2.0, f32::INFINITY, 1.0],
            lamp(Vec3::new(0.0, 0.0, -2.0), 0.5),
        ],
        eye: eye(),
        lens: [0.9, 0.1],
        shift: [0.0; 2],
    };
    let (b, _) = bounds(&s, [128, 128]);
    for every_tile in &b[..3] {
        assert_eq!(every_tile[..4], [0, 16, 0, 9]);
    }
    assert_eq!(b[3..6], [[0; 6]; 3]);
    // The crossing sphere takes the right column and not the left one.
    assert!(b[6][0] >= 8 && b[6][1] == 16, "{:?}", b[6]);
    // A tangent sphere lights nothing in view, so either answer is right; neither spreads.
    assert!(b[7] == [0; 6] || b[7][0] >= 8, "{:?}", b[7]);
    assert_eq!(b[8..14], [[0; 6]; 6]);
    // The finite lamp among them keeps its own cells: 0.69 of the half view at its front.
    assert_eq!(b[14][..4], [2, 14, 1, 8]);
}
