//! Absolutely positioned boxes against Chromium's.
use super::*;

/// Content that reaches into the scrollport can be scrolled to, though its box ends before
/// it: 82px of content in 70px above a bottom edge (CSS Overflow 3 §2.2).
#[test]
fn content_of_a_box_out_of_reach_scrolls_where_it_can_be_reached() {
    let mut content = style(Display::Block);
    content.size[1] = px(82.);
    for display in [
        Display::Block,
        Display::Flex,
        Display::Grid,
        Display::GridLanes,
    ] {
        for (bottom, height, scrolled) in [(0., 70., 12), (1., 70., 11), (0., 90., 0)] {
            let mut scroller = style(display);
            scroller.position = Position::Relative;
            scroller.overflow = [Overflow::Hidden; 2];
            let mut above = style(Display::Block);
            above.position = Position::Absolute;
            above.inset[2] = px(bottom);
            above.size = [px(80.), px(height)];
            let child = node(above, vec![node(content.clone(), vec![])]);
            assert_root(
                node(scroller, vec![child]),
                |f| f.scroll.as_ref().unwrap().overflow.height,
                units(scrolled),
            );
        }
    }
}

/// A fixed box takes no room in the box around it, so it widens neither the item that holds it nor
/// the tracks (CSS Position 3 §2.1). The boxes are Chromium's and Firefox's.
#[test]
fn a_fixed_box_in_a_grid_item_does_not_widen_its_column() {
    let fixed = BoxStyle {
        position: Position::Fixed,
        size: [px(40.), px(4.)],
        ..style(Display::Block)
    };
    let mut item = style(Display::Block);
    item.size[1] = px(16.);
    let mut grid = style(Display::Grid);
    grid.grid.columns = vec![GridTrackSize::Length(px(80.)), GridTrackSize::Auto];
    let fitted = BoxStyle {
        size: [
            LengthValue::Keyword(SizeKeyword::FitContent),
            LengthValue::Auto,
        ],
        ..style(Display::Block)
    };
    let items = vec![
        node(style(Display::Block), vec![]),
        node(item, vec![node(fixed, vec![])]),
    ];
    assert_boxes(
        node(
            style(Display::Block),
            vec![node(fitted, vec![node(grid, items)])],
        ),
        &[
            [0., 0., 320., 16.],
            [0., 0., 80., 16.],
            [0., 0., 80., 16.],
            [0., 0., 80., 16.],
            [80., 0., 0., 16.],
            [80., 0., 40., 4.],
        ],
    );
}

#[test]
fn an_absolute_text_wraps_again_after_an_edit_or_a_resize() {
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for inset in [[Some(0.), None, None, Some(0.)], [None; 4]] {
            let root = || absolute_texts(style(display), &[inset]);
            for width in [60., 300.] {
                let mut resized = root().0;
                resized.size[0] = px(width);
                assert_edit(root(), &[], resized);
            }
            let mut moved = root().2[0].0.clone();
            moved.inset = [px(0.), px(30.), LengthValue::Auto, LengthValue::Auto];
            assert_edit(root(), &[0], moved);
        }
    }
}
