//! Sums of a length and a percentage, against the browsers' boxes.
use super::*;

/// `calc(30px - 10%)` is -2px in a box 320px wide, and as a padding it is zero. The numbers are
/// Chromium's and Firefox's.
#[test]
fn a_calculated_padding_below_zero_is_zero() {
    let below = calculations(&mut CalcTable::default())[1];
    let padded = |display| {
        let mut padded = style(display);
        padded.padding = [below; 4];
        padded
    };
    for display in [
        Display::Block,
        Display::FlowRoot,
        Display::Flex,
        Display::Grid,
        Display::GridLanes,
    ] {
        let mut inside = padded(display);
        inside.size[1] = px(10.);
        assert_boxes(
            node(
                padded(Display::Block),
                vec![node(inside, vec![]), text(padded(Display::Block))],
            ),
            &[
                [0., 0., 320., 26.],
                [0., 0., 320., 10.],
                [0., 10., 320., 16.],
            ],
        );
    }
}

/// A calculated margin counts with its pixels in the least width of a column. The numbers are
/// Chromium's and Firefox's.
#[test]
fn a_calculated_margin_keeps_its_pixels_in_a_columns_minimum() {
    let mut grid = style(Display::Grid);
    grid.grid.columns = vec![
        GridTrackSize::Fr(1.),
        GridTrackSize::Length(px(56.)),
        GridTrackSize::Length(px(59.)),
        GridTrackSize::Fr(2.),
    ];
    let mut pushed = style(Display::Block);
    pushed.margin[3] = calculations(&mut CalcTable::default())[1];
    assert_boxes(
        node(style(Display::Flex), vec![node(grid, vec![text(pushed)])]),
        &[
            [0., 0., 320., 80.],
            [0., 0., 320., 80.],
            [23., 0., 47., 80.],
        ],
    );
}
