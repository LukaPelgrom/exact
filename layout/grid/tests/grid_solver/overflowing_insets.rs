//! Aligned absolute boxes that overflow the space between their insets (CSS Align 3 §4.4),
//! as Chromium 159 places them.
use super::*;

/// The offsets of boxes in a 100 by 40 grid of two columns and two rows, each box given by
/// its alignment in both axes, its top, right, bottom and left insets and its size.
fn offsets(
    edit: impl Fn(&mut BoxStyle),
    boxes: &[(GridAlignment, [f32; 4], [f32; 2])],
) -> Vec<LayoutPoint> {
    let mut grid = source(vec![length(50.); 2], vec![length(20.); 2]);
    grid.size = [LengthValue::Px(100.), LengthValue::Px(40.)];
    grid.position = Position::Relative;
    edit(&mut grid);
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, grid);
    for &(align, inset, size) in boxes {
        let mut style = BoxStyle {
            position: Position::Absolute,
            inset: inset.map(LengthValue::Px),
            size: size.map(LengthValue::Px),
            ..Default::default()
        };
        style.grid_item.align_self = align;
        style.grid_item.justify_self = align;
        tree.insert(Some(root), style);
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    let (id, _, _) = run(&mut job, root, 16);
    geometry(&job, id).into_iter().map(|(at, _)| at).collect()
}

#[test]
fn an_overflowing_box_stays_in_the_grid() {
    use AlignSelf::{Center, End, Normal};
    use GridAlignment::{Safe, Standard, Unsafe};
    let got = offsets(
        |_| {},
        &[
            (Standard(Center), [10., 0., 10., 60.], [70., 30.]),
            (Standard(Center), [0., 0., 10., 0.], [10., 36.]),
            (Standard(End), [10., 60., 0., 0.], [120., 50.]),
            (Standard(Normal), [0., 60., 20., 0.], [70., 30.]),
            (Safe(Center), [10., 0., 10., 60.], [70., 30.]),
            (Unsafe(Center), [10., 0., 10., 60.], [70., 30.]),
        ],
    );
    let expected = [(30, 5), (45, 0), (0, 0), (0, 0), (60, 10), (45, 5)];
    assert_eq!(got, expected.map(|(x, y)| point(x, y)));
    // A scroll container reaches the boxes past its right and bottom edges only.
    let got = offsets(
        |s| s.overflow = [Overflow::Hidden; 2],
        &[
            (Standard(Center), [10., 0., 10., 60.], [70., 60.]),
            (Standard(End), [10., 60., 0., 0.], [120., 50.]),
        ],
    );
    assert_eq!(got, [(45, 0), (0, 0)].map(|(x, y)| point(x, y)));
}

/// A box in a grid area may leave the area, but not the grid's padding box. Insets that
/// cross leave an empty space at the start one.
#[test]
fn an_overflowing_box_in_a_grid_area_stays_in_the_grid() {
    let left = |columns: [i32; 2], inset: [f32; 2], width, align| {
        let mut grid = source(vec![length(30.), length(20.), length(50.)], vec![]);
        grid.size[0] = LengthValue::Px(100.);
        grid.padding = [LengthValue::Px(4.); 4];
        grid.position = Position::Relative;
        let mut item = BoxStyle {
            position: Position::Absolute,
            ..Default::default()
        };
        item.size[0] = LengthValue::Px(width);
        [item.inset[3], item.inset[1]] = inset.map(LengthValue::Px);
        item.grid_item.placement[0] = columns.map(GridLine::Line);
        item.grid_item.justify_self = GridAlignment::Standard(align);
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, grid);
        tree.insert(Some(root), item);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        let (id, _, _) = run(&mut job, root, 16);
        geometry(&job, id)[0].0.x.raw() as f32 / 64.
    };
    use AlignSelf::{Center, End, Start};
    assert_eq!(left([2, 3], [12., 15.], 41., Center), 25.5);
    assert_eq!(left([2, 3], [12., 15.], 41., End), 5.);
    assert_eq!(left([2, 3], [12., 15.], 41., Start), 46.);
    assert_eq!(left([1, 2], [2., 5.], 80., Center), 0.);
    assert_eq!(left([3, 4], [2., 5.], 80., Center), 28.);
}
