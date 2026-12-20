//! Parity tests covering `SmallBuf` heap-spill paths (>16 polygon edges, >32
//! slab breaks, >16 crossings, >8 simultaneous shapes) in `exact-layout-shapes`.

#[path = "../../api/tests/support/allocations.rs"]
mod allocations;

use exact_layout_shapes::*;
use exact_layout_unit::{LayoutPoint, LayoutRect, LayoutUnit};

fn px(v: i32) -> LayoutUnit {
    LayoutUnit::from_raw(v * 64)
}

fn pt(x: i32, y: i32) -> LayoutPoint {
    LayoutPoint { x: px(x), y: px(y) }
}

#[test]
fn polygon_with_over_sixteen_edges_and_breaks_spills_cleanly() {
    // 10-tooth comb polygon: 42 vertices, 40+ active edges crossing y in [20, 80].
    let mut points = Vec::new();
    points.push(pt(10, 10));
    points.push(pt(210, 10));
    points.push(pt(210, 90));
    for i in (0..10).rev() {
        let base = 10 + i * 20;
        points.push(pt(base + 16, 90));
        points.push(pt(base + 16, 30 + (i % 4) * 5));
        points.push(pt(base + 4, 30 + (i % 4) * 5));
        points.push(pt(base + 4, 90));
    }
    points.push(pt(10, 90));

    let comb = PlacedShape::new(ShapeOutside::Polygon {
        points: points.clone(),
        even_odd: false,
    });
    let comb_eo = PlacedShape::new(ShapeOutside::Polygon {
        points,
        even_odd: true,
    });

    // Band inside the teeth region [60, 62] leaves 10 open gaps between the 11 solid teeth
    // plus outer margins [0, 10] and [210, 220].
    let free_nz = free_inline_segments(px(220), px(60), px(62), &[comb.clone()]);
    let free_eo = free_inline_segments(px(220), px(60), px(62), &[comb_eo]);
    assert_eq!(free_nz, free_eo);
    assert_eq!(free_nz.first(), Some(&(px(0), px(10))));
    assert_eq!(free_nz.last(), Some(&(px(210), px(220))));
    assert_eq!(free_nz.len(), 12);
    for i in 0..10usize {
        let base = 10 + (i as i32) * 20;
        assert_eq!(free_nz[i + 1], (px(base + 4), px(base + 16)));
    }

    // Wide band spanning all tooth-tip heights forces >32 slab breaks and margin expansion.
    let mut margined = comb;
    margined.shape_margin = px(2);
    let free_wide = free_inline_segments(px(220), px(10), px(90), &[margined]);
    assert_eq!(free_wide, vec![(px(0), px(8)), (px(212), px(220))]);
}

#[test]
fn more_than_eight_excluded_shapes_spill_and_merge_identically() {
    let mut shapes = Vec::new();
    for i in 0..12 {
        shapes.push(PlacedShape::new(ShapeOutside::Inset {
            rect: LayoutRect {
                x: px(10 + i * 20),
                y: px(0),
                width: px(10),
                height: px(40),
            },
            radii: Default::default(),
        }));
    }
    let free = free_inline_segments(px(260), px(10), px(20), &shapes);
    assert_eq!(free.len(), 13);
    assert_eq!(free[0], (px(0), px(10)));
    for i in 0..11usize {
        let n = i as i32;
        assert_eq!(free[i + 1], (px(20 + n * 20), px(30 + n * 20)));
    }
    assert_eq!(free[12], (px(240), px(260)));

    // WrapFlow::Clear collapses all free space.
    shapes[5].wrap_flow = WrapFlow::Clear;
    assert!(free_inline_segments(px(260), px(10), px(20), &shapes).is_empty());
}

#[test]
fn a_rectangle_allocates_only_the_output_segments() {
    let shape = PlacedShape::new(ShapeOutside::Polygon {
        points: vec![pt(2, 0), pt(4, 0), pt(4, 5), pt(2, 5)],
        even_odd: false,
    });
    let (free, calls, bytes, _) =
        allocations::measure(|| free_inline_segments(px(6), px(1), px(2), &[shape]));
    assert_eq!(free, [(px(0), px(2)), (px(4), px(6))]);
    println!("polygon {calls} allocations, {bytes} bytes");
    assert_eq!(calls, 1);
}
