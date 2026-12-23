//! `align-content` beside `min-height` and `max-height` keywords, against Chromium's boxes.
use super::*;

/// Chromium aligns a grid's rows in the height it has before a keyword minimum or maximum
/// applies: 50px in 30px, and 10px in 72px.
#[test]
fn a_grids_rows_are_aligned_before_a_keyword_height_limit() {
    let mut grid = style(Display::Grid);
    grid.align_content = AlignContent::Center;
    grid.size[1] = px(30.);
    grid.min_size[1] = LengthValue::Keyword(SizeKeyword::MaxContent);
    let item = |height| {
        let mut item = style(Display::Block);
        item.size[1] = px(height);
        node(item, vec![])
    };
    assert_boxes(
        node(grid.clone(), vec![item(50.)]),
        &[[0., 0., 320., 50.], [0., -10., 320., 50.]],
    );
    grid.align_content = AlignContent::End;
    grid.size[1] = px(72.);
    grid.min_size[1] = LengthValue::Auto;
    grid.max_size[1] = LengthValue::Keyword(SizeKeyword::MinContent);
    assert_boxes(
        node(grid, vec![item(10.)]),
        &[[0., 0., 320., 10.], [0., 62., 320., 10.]],
    );
}

/// The space between rows counts in the content height that a keyword limit refers to.
#[test]
fn a_keyword_maximum_height_holds_the_space_between_rows() {
    use AlignContent::{Center, SpaceAround, SpaceBetween, SpaceEvenly};
    let boxes = |display, align, height, rows: [f32; 2]| {
        let mut grid = style(display);
        grid.align_content = align;
        grid.size[1] = px(50.);
        grid.max_size[1] = LengthValue::Keyword(SizeKeyword::MinContent);
        let mut item = style(Display::Block);
        item.size[1] = px(10.);
        let row = |y| [0., y, 320., 10.];
        assert_boxes(
            node(grid, vec![node(item.clone(), vec![]), node(item, vec![])]),
            &[[0., 0., 320., height], row(rows[0]), row(rows[1])],
        );
    };
    boxes(Display::Grid, SpaceBetween, 50., [0., 40.]);
    boxes(Display::Grid, SpaceEvenly, 30., [10., 30.]);
    boxes(Display::Grid, SpaceAround, 35., [7.5, 32.5]);
    boxes(Display::Grid, Center, 20., [15., 25.]);
    boxes(Display::GridLanes, SpaceEvenly, 20., [15., 25.]);
}

/// Without a height of its own, a grid is as high as its content before it aligns.
#[test]
fn an_automatic_height_takes_its_keyword_minimum_before_it_aligns() {
    let mut grid = style(Display::Grid);
    grid.align_content = AlignContent::Center;
    grid.max_size[1] = px(20.);
    let mut item = style(Display::Block);
    item.size[1] = px(80.);
    let root = |grid: &BoxStyle| node(grid.clone(), vec![node(item.clone(), vec![])]);
    let item_at = |y| [0., y, 320., 80.];
    assert_boxes(root(&grid), &[[0., 0., 320., 20.], item_at(-30.)]);
    grid.min_size[1] = LengthValue::Keyword(SizeKeyword::MinContent);
    assert_boxes(root(&grid), &[[0., 0., 320., 80.], item_at(0.)]);
}
