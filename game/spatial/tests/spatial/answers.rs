//! Check 1: every query's answer is a brute scan's, over random worlds, including
//! order, ties and bits; and a box contains its oriented box.
//!
//! The brute scans compare in `f64` with arithmetic of their own (`oracle` in
//! `main.rs`), where no comparison can overflow or underflow.

use super::*;

/// Worlds, rounds of change in each, and requests of each of six kinds a round:
/// 20 worlds of 5 rounds of 6 kinds of 20 requests make 12,000.
const WORLDS: u64 = 20;
const ROUNDS: u32 = 5;
const EACH: u32 = 20;

/// Asks every kind of query of random worlds as they change, and compares each
/// answer with a brute scan of the world's boxes. Returns the requests asked.
fn answers(seeds: &[Seed]) -> Result<u32, String> {
    let mut asked = 0;
    for world in 0..WORLDS {
        let flat = world % 4 == 3;
        let args = Scatter {
            seed: world * 7919 + 1,
            entities: 60 + (world as u32 * 37) % 300,
            flat,
        };
        let mut sim = Sim::new::<Scattered>(args, world, Identity::default()).map_err(text)?;
        inject(&mut sim, seeds);
        let mut rng = Rng(world ^ 0x5eed);
        for round in 0..ROUNDS {
            if round > 0 {
                let changes = 1 + rng.below(40) as u32;
                sim.edit(|w| churn(w, &mut rng, flat, changes));
            }
            let at = format!("in world {world}, round {round}");
            asked += sim.edit(|w| ask(w, &mut rng, flat, &at))?;
            sim.edit(|w| proven(w, &at))?;
        }
    }
    Ok(asked)
}

/// One round's requests, each compared with the brute scan.
fn ask(w: &mut World, rng: &mut Rng, flat: bool, at: &str) -> Result<u32, String> {
    let all = boxes(w);
    let bounds: Vec<_> = all.iter().map(|(_, b, _)| *b).collect();
    let level = spatial::StaticGrid::<Two>::new(&bounds);
    let mut asked = 0;
    for _ in 0..EACH {
        let f = filter(w, rng);
        let plane = flat && rng.chance(80);
        let c = rng.point(30.0, plane);
        let r = match rng.below(6) {
            0 => 0.0,
            1 => rng.below(5) as f32 * CELL,
            _ => rng.range(0.0, 9.0),
        };
        let found = spatial::of(w).within(c, r, f.filter);
        let brute = brute_within(&all, c, r, &f);
        ensure!(
            found == brute,
            "within({c:?}, {r}) {at}: the index found {found:?}, a scan {brute:?}"
        );

        let (a, b) = (rng.point(30.0, false), rng.point(30.0, false));
        let q = Aabb {
            min: Vec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)),
            max: Vec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)),
        };
        let q = if rng.chance(30) {
            Aabb {
                min: q.min,
                max: q.min,
            }
        } else {
            q
        };
        let mut offsets = Vec::new();
        level.query(q, |i| offsets.push(i));
        let scan = (0..bounds.len()).filter(|&i| bounds[i].intersects(&q));
        ensure!(
            offsets.iter().copied().eq(scan),
            "static query {q:?} {at}: offsets {offsets:?} differ from a scan"
        );
        let found = spatial::of(w).in_box(q.min, q.max, f.filter);
        let brute = brute_in_box(&all, q, &f);
        ensure!(
            found == brute,
            "in_box({q:?}) {at}: the index found {found:?}, a scan {brute:?}"
        );

        let k = rng.below(9) as usize;
        let max = if rng.chance(30) {
            None
        } else {
            Some(if rng.chance(20) {
                0.0
            } else {
                rng.range(0.0, 20.0)
            })
        };
        let found = spatial::of(w).nearest(c, max, k, f.filter);
        let brute = brute_nearest(&all, c, max, k, &f);
        ensure!(
            same_near(&found, &brute),
            "nearest({c:?}, {max:?}, {k}) {at}: the index found {found:?}, a scan {brute:?}"
        );

        let plane = flat && rng.chance(50);
        let o = rng.point(30.0, plane);
        let d = match rng.below(3) {
            0 => [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X, -Vec3::Y][rng.below(5) as usize],
            _ => Vec3::new(
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
            ),
        };
        let d = if d.length_squared() < 1e-6 {
            Vec3::X
        } else {
            d
        };
        let max = if rng.chance(30) {
            None
        } else {
            Some(rng.range(0.0, 60.0))
        };
        let found = spatial::of(w).ray(o, d, max, f.filter);
        let brute = brute_ray(&all, o, d, max, &f);
        ensure!(
            same_hits(&found, &brute),
            "ray({o:?}, {d:?}, {max:?}) {at}: the index found {found:?}, a scan {brute:?}"
        );
        let first = spatial::of(w).ray_first(o, d, max, f.filter);
        ensure!(
            same_hits(first.as_slice(), &brute[..brute.len().min(1)]),
            "ray_first({o:?}, {d:?}, {max:?}) {at}: the index found {first:?}, a scan {:?}",
            brute.first()
        );
        asked += 6;
    }
    Ok(asked)
}

#[test]
fn every_query_answers_as_a_brute_scan_does() {
    let asked = answers(&[]).unwrap();
    assert_eq!(asked, 12_000);
}

#[cfg(debug_assertions)]
mod seeded {
    use super::*;

    #[test]
    fn seeded_a_box_placed_without_its_rotation_is_refused() {
        refused(answers(&[Seed::AxisBox]).map(drop), "a scan");
    }

    #[test]
    fn seeded_a_query_that_skips_the_coarse_list_is_refused() {
        refused(answers(&[Seed::NoCoarse]).map(drop), "a scan");
    }

    #[test]
    fn seeded_a_query_that_reaches_one_cell_short_is_refused() {
        refused(answers(&[Seed::CellRangeShort]).map(drop), "a scan");
    }

    #[test]
    fn seeded_ties_ordered_as_found_are_refused() {
        refused(answers(&[Seed::TiesByArrival]).map(drop), "a scan");
    }

    #[test]
    fn seeded_a_filter_that_finds_every_layer_is_refused() {
        refused(answers(&[Seed::FilterIgnored]).map(drop), "a scan");
    }

    #[test]
    fn seeded_a_normal_that_points_inward_is_refused() {
        refused(answers(&[Seed::NormalInward]).map(drop), "ray(");
    }
}

/// A box placed by a pose or a matrix, as a function the check is given.
type Place = fn(&Pose, Option<&[[f32; 4]; 4]>, Vec3) -> Aabb;

fn rotate64(q: Quat, v: [f64; 3]) -> [f64; 3] {
    let (x, y, z, w) = (q.x as f64, q.y as f64, q.z as f64, q.w as f64);
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross([x, y, z], v).map(|c| c * 2.0);
    let u = cross([x, y, z], t);
    [0, 1, 2].map(|i| v[i] + t[i] * w + u[i])
}

/// Places random boxes, by poses and by matrices, and compares each with the
/// least and greatest of its eight corners placed in f64: equal within a part in
/// ten thousand of the box's reach, and containing every corner within it.
fn bounds(place: Place) -> Check {
    let mut rng = Rng(77);
    for case in 0..2000 {
        let pose = rng.pose(50.0, false);
        let half = rng.half();
        let matrix = (case % 3 == 0).then(|| {
            let mut m = [[0.0f32; 4]; 4];
            for (j, column) in m.iter_mut().enumerate() {
                for value in column.iter_mut().take(3) {
                    *value = rng.range(-2.0, 2.0);
                }
                column[3] = if j == 3 { 1.0 } else { 0.0 };
            }
            m[3][..3].copy_from_slice(&[
                rng.range(-50.0, 50.0),
                rng.range(-50.0, 50.0),
                rng.range(-50.0, 50.0),
            ]);
            m
        });
        let corner = |s: [f64; 3]| -> [f64; 3] {
            let local = [0, 1, 2].map(|i| s[i] * [half.x, half.y, half.z][i] as f64);
            match &matrix {
                Some(m) => [0, 1, 2].map(|i| {
                    (0..3).map(|j| m[j][i] as f64 * local[j]).sum::<f64>() + m[3][i] as f64
                }),
                None => {
                    let scaled = [0, 1, 2]
                        .map(|i| local[i] * [pose.scale.x, pose.scale.y, pose.scale.z][i] as f64);
                    let r = rotate64(pose.rotation, scaled);
                    let t = [pose.translation.x, pose.translation.y, pose.translation.z];
                    [0, 1, 2].map(|i| r[i] + t[i] as f64)
                }
            }
        };
        let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
        for s in 0..8 {
            let sign = |b: u32| if s >> b & 1 == 1 { 1.0 } else { -1.0 };
            let c = corner([sign(0), sign(1), sign(2)]);
            for i in 0..3 {
                lo[i] = lo[i].min(c[i]);
                hi[i] = hi[i].max(c[i]);
            }
        }
        let got = place(&pose, matrix.as_ref(), half);
        let (gl, gh) = (
            [got.min.x, got.min.y, got.min.z],
            [got.max.x, got.max.y, got.max.z],
        );
        for i in 0..3 {
            let tolerance = 1e-4 * (1.0 + lo[i].abs().max(hi[i].abs()));
            ensure!(
                (gl[i] as f64 - lo[i]).abs() <= tolerance && (gh[i] as f64 - hi[i]).abs() <= tolerance,
                "case {case}: the box of {half:?} placed by {pose:?} or {matrix:?} is {got:?}, and its \
                 corners reach from {lo:?} to {hi:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_box_contains_its_oriented_box_and_no_more() {
    bounds(Aabb::of).unwrap();
}

#[test]
fn seeded_a_box_placed_without_its_rotation_is_refused_by_its_corners() {
    refused(
        bounds(|pose, matrix, half| {
            let unturned = Pose {
                rotation: Quat::IDENTITY,
                ..*pose
            };
            Aabb::of(&unturned, matrix, half)
        }),
        "corners reach",
    );
}
