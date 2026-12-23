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
