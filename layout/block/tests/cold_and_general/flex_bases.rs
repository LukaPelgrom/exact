//! Flex base sizes, against the browsers' boxes.
use super::*;

/// A percentage minimum is no part of an item's flex base size. The first item is held at its
/// minimum before the others shrink, so the label and the last item share the overflow. The
/// numbers are Chromium's and Firefox's.
#[test]
fn a_percentage_minimum_height_is_not_an_items_base() {
    let mut column = style(Display::Flex);
    column.flex_direction = FlexDirection::Column;
    column.size[1] = px(93.);
    let mut held = style(Display::Block);
    held.min_size[1] = LengthValue::Percent(1.);
    let mut label = style(Display::Block);
    label.padding = [px(6.), px(0.), px(6.), px(0.)];
    let mut clipped = style(Display::Block);
    clipped.flex_shrink = 0.5;
    clipped.margin[0] = px(7.);
    clipped.overflow = [Overflow::Hidden; 2];
    let mut content = style(Display::Block);
    content.size[1] = px(48.);
    assert_boxes(
        node(
            column,
            vec![
                node(held, vec![]),
                text(label),
                node(clipped, vec![node(content, vec![])]),
            ],
        ),
        &[
            [0., 0., 320., 93.],
            [0., 0., 320., 93.],
            [0., 93., 320., 28.],
            [0., 128., 320., 0.],
            [0., 0., 320., 48.],
        ],
    );
}

/// A percentage limit counts no repeated rows in a grid's flex base size, and one in pixels does.
/// The numbers are Chromium's, and for the percentages Firefox's too.
#[test]
fn a_percentage_limit_repeats_no_rows_in_an_items_base() {
    let rows = |limit: fn(&mut BoxStyle), height: f32, item: f32| {
        let mut column = style(Display::Flex);
        column.flex_direction = FlexDirection::Column;
        column.size[1] = px(154.);
        let mut grid = style(Display::Grid);
        limit(&mut grid);
        grid.grid_container.auto_repeat[1] = Some(GridAutoRepeat {
            at: 0,
            tracks: vec![GridTrackSize::Length(px(20.))],
            fit: false,
        });
        let mut spanning = style(Display::Block);
        spanning.grid_item.placement[1][0] = GridLine::Span(2);
        assert_boxes(
            node(column, vec![node(grid, vec![node(spanning, vec![])])]),
            &[
                [0., 0., 320., 154.],
                [0., 0., 320., height],
                [0., 0., 320., item],
            ],
        );
    };
    rows(
        |grid| grid.max_size[1] = LengthValue::Percent(0.25),
        20.,
        20.,
    );
    rows(
        |grid| grid.max_size[1] = LengthValue::Percent(0.5),
        20.,
        20.,
    );
    rows(
        |grid| grid.min_size[1] = LengthValue::Percent(0.5),
        77.,
        40.,
    );
    rows(|grid| grid.max_size[1] = px(50.), 40., 40.);
    rows(|grid| grid.min_size[1] = px(77.), 80., 40.);
}
