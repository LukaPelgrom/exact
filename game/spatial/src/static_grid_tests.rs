use crate::{Aabb, Grid, StaticGrid};
use exact_game_core::math::Vec3;

struct Level;
impl Grid for Level {
    const CELL: f32 = 64.0;
    const COARSE: u32 = 16;
}

fn bounds(min: [f32; 3], max: [f32; 3]) -> Aabb {
    let point = |[x, y, z]: [f32; 3]| Vec3::new(x, y, z);
    Aabb {
        min: point(min),
        max: point(max),
    }
}

fn scan(boxes: &[Aabb], area: Aabb) -> Vec<usize> {
    (0..boxes.len())
        .filter(|&i| boxes[i].intersects(&area))
        .collect()
}

fn level(
    n: usize,
    query: impl Fn(&[Aabb], Aabb) -> (Vec<usize>, usize),
) -> Result<(), &'static str> {
    let mut boxes = vec![bounds([1024.; 3], [1024.; 3]); 66];
    boxes.extend((66..n).map(|i| {
        let x = 4.0 * i as f32;
        bounds([x, 0., 0.], [x + 1., 2., 0.])
    }));
    let player = bounds([-2.; 3], [2.; 3]);
    boxes[70] = bounds([2.; 3], [3.; 3]); // corner
    boxes[77] = bounds([-3., -3., 0.], [-2., -2., 1.]); // edge
    boxes[80] = bounds([-96., 2., 0.], [96., 3., 0.]); // rail across four cells
    boxes[n - 1] = bounds([-1.; 3], [1.; 3]);
    let expected = scan(&boxes, player);
    assert_eq!(expected, [70, 77, 80, n - 1]);
    let (hits, examined) = query(&boxes, player);
    assert_eq!(hits, expected);
    eprintln!("{n} boxes, {hits:?}, {examined} candidates");
    // One corner cell, one edge cell, two rail cells and eight interior cells.
    if examined > 12 {
        return Err("scanned distant boxes");
    }
    Ok(())
}

fn cutoff(boxes: &[Aabb], area: Aabb) -> (Vec<usize>, usize) {
    for (i, b) in boxes.iter().enumerate() {
        if scan(&boxes[..i], *b).len() > 64 {
            assert_eq!(i, 65);
            return (scan(boxes, area), boxes.len());
        }
    }
    panic!("expected the distant cluster to trip the neighbor limit");
}

#[test]
fn distant_cluster_preserves_local_work_and_contact_order() {
    for n in [1024, 8192] {
        level(n, |boxes, player| {
            let grid = StaticGrid::<Level>::new(boxes);
            let mut hits = Vec::new();
            grid.query(player, |i| hits.push(i));
            (hits, grid.examined.get())
        })
        .unwrap();
    }
}

#[test]
fn seeded_neighbor_cutoff_forces_a_scan() {
    assert_eq!(level(1024, cutoff), Err("scanned distant boxes"));
}

#[test]
fn coarse_and_multi_cell_boxes_match_a_scan_at_finite_limits() {
    let whole = bounds([f32::MIN; 3], [f32::MAX; 3]);
    let boxes = [
        bounds([f32::MAX; 3], [f32::MAX; 3]),
        bounds([-128.; 3], [-64.; 3]),
        whole,
        bounds([64.; 3], [64.; 3]),
        bounds([-64.; 3], [0.; 3]),
        bounds([64.; 3], [64.; 3]),
    ];
    let grid = StaticGrid::<Level>::new(&boxes);
    for area in boxes.into_iter().chain([
        bounds([-64.; 3], [-64.; 3]),
        bounds([1.; 3], [63.; 3]),
        bounds([f32::MIN; 3], [f32::MIN; 3]),
    ]) {
        let mut hits = vec![];
        grid.query(area, |i| hits.push(i));
        assert_eq!(hits, scan(&boxes, area));
    }
    StaticGrid::<Level>::new(&[]).query(whole, |_| panic!("empty level"));
}

#[test]
fn invalid_level_and_query_boxes_are_refused_before_visiting() {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    let point = bounds([0.; 3], [0.; 3]);
    let boxes = [point];
    let grid = StaticGrid::<Level>::new(&boxes);
    for invalid in [
        bounds([0., 1., 0.], [1., 0., 1.]),
        bounds([0.; 3], [1., 1., f32::INFINITY]),
        bounds([f32::NAN; 3], [0.; 3]),
    ] {
        assert!(catch_unwind(|| {
            StaticGrid::<Level>::new(&[point, invalid]);
        })
        .is_err());
        let mut visited = false;
        let result = catch_unwind(AssertUnwindSafe(|| grid.query(invalid, |_| visited = true)));
        assert!(result.is_err() && !visited);
    }
}
