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
