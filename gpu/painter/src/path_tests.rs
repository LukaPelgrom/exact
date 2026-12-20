use super::*;
use crate::{FillRule, rasterize};

#[test]
fn crossing_the_coordinate_box_preserves_the_edge_slope() {
    let mut path = Path::new();
    path.move_to(0., 0.)
        .line_to(2_097_152., 1_048_576.)
        .line_to(0., 32.)
        .close();
    let contours = path.flatten(Transform::identity());
    let points = &contours[0].points;
    assert!(points.contains(&[1_048_576., 524_288.]), "{points:?}");
}

#[test]
fn antipodal_arc_has_a_finite_half_circle() {
    let mut points = vec![[8., 0.]];
    arc(
        &mut points,
        [0., 0.],
        [8., 0.],
        [-8., 0.],
        Transform::identity(),
        0,
        &mut Allowance::unlimited(),
    )
    .unwrap();
    assert!(half_circle(&points), "{points:?}");
}
/// The upper half circle of radius 8 from (8, 0): through (0, 8), finite.
fn half_circle(points: &[Point]) -> bool {
    points.contains(&[0., 8.]) && points.iter().flatten().all(|n| n.is_finite())
}
#[test]
fn seeded_an_antipodal_arc_that_divides_by_its_zero_chord_midpoint_is_refused() {
    let (a, b) = ([8f32, 0.], [-8f32, 0.]);
    let chord_mid = times(add(a, b), 0.5);
    let scale = chord_mid[0].abs().max(chord_mid[1].abs());
    // The bisector found by normalising the chord's midpoint, which is zero.
    let dir = chord_mid.map(|v| v / scale);
    let bisector = times(dir, (dot(a, a) / dot(dir, dir)).sqrt());
    assert!(!half_circle(&[a, bisector, b]));
}

#[test]
fn seeded_a_diagonal_far_outside_the_box_keeps_its_crossing() {
    let far = 2f32.powi(80);
    let mut path = Path::new();
    path.move_to(-far, -far)
        .line_to(far, far)
        .line_to(-far, far)
        .close();
    let mask = rasterize(&path, FillRule::NonZero, Transform::identity(), 64, 64);
    let alpha = |x, y| {
        mask.spans
            .iter()
            .find(|s| s.y == y && s.x <= x && x < s.end())
            .map_or(0, |s| s.at(x))
    };
    let check = |below: u8, above: u8| below == 255 && above == 0;
    assert!(check(alpha(10, 20), alpha(20, 10)));
    // The interpolation the box used before: both distances lose the offset.
    let (u, v) = (-far as f64 + 1_048_576., far as f64 + 1_048_576.);
    let lossy = (-far as f64 * v - far as f64 * u) / (v - u);
    assert_eq!(lossy, 0.);
    assert_eq!(
        crossing([-far as f64; 2], [far as f64; 2], 0, -1_048_576.),
        -1_048_576.
    );
}

fn flattening_law(far: f32) {
    let mut path = Path::new();
    path.move_to(0., 0.).cubic_to(far, 0., -far, far, far, far);
    let n = path.user_contours(Transform::identity())[0].points.len();
    let mut exact = Allowance(n);
    assert!(
        path.user_contours_within(Transform::identity(), &mut exact)
            .is_ok()
    );
    assert_eq!(exact, Allowance(0));
    let short = path.user_contours_within(Transform::identity(), &mut Allowance(n - 1));
    assert!(matches!(short, Err(Exhausted)));
}
#[test]
fn seeded_flattening_stops_when_its_allowance_is_spent() {
    flattening_law(1e4)
}
#[test]
#[ignore = "hourly: gpu-painter-sweeps"]
fn seeded_flattening_stops_when_its_allowance_is_spent_at_1e30() {
    flattening_law(1e30)
}

#[test]
fn in_bounds_transform_and_raster_row_scratch_reuse_match_edges_across_strips() {
    // Disjoint shapes separated by empty rows exercise empty-row early exit and RowScratch reuse,
    // plus coincident x-crossings for deterministic unstable-sort tie-breaking.
    let mut path = Path::new();
    path.move_to(4.0, 2.0)
        .line_to(20.0, 2.0)
        .line_to(20.0, 10.0)
        .line_to(4.0, 10.0)
        .close();
    // Bowtie with coinciding edges in a later strip (> 16 rows down).
    path.move_to(8.0, 40.0)
        .line_to(24.0, 56.0)
        .line_to(24.0, 40.0)
        .line_to(8.0, 56.0)
        .close();
    let mask = rasterize(&path, FillRule::NonZero, Transform::identity(), 32, 64);
    // Rows 12..38 must be completely empty.
    assert!(mask.spans.iter().all(|s| s.y < 10 || s.y >= 40));
    // Row 5 inside top rect is solid 255 at x = 10.
    let hit = |x, y| {
        mask.spans
            .iter()
            .find(|s| s.y == y && s.x <= x && x < s.end())
            .map_or(0, |s| s.at(x))
    };
    assert_eq!(hit(10, 5), 255);
    assert_eq!(hit(2, 5), 0);
    // Symmetric bowtie at row 42 has symmetric coverage on left/right triangles.
    assert_eq!(hit(10, 42), hit(21, 42));
    assert!(hit(10, 42) > 0);
}
