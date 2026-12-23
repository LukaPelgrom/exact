//! Scroll extents of block content against Chromium's.
use super::*;

/// A negative margin that collapses out of a child takes its part of the end padding, as one
/// of the child's own does: 16px of text, 6px less and 5px of padding.
#[test]
fn a_collapsed_negative_margin_shortens_the_scroll_extent() {
    let extent = |padding, own, nested, scrolled| {
        let mut scroller = style(Display::Block);
        scroller.overflow = [Overflow::Hidden; 2];
        scroller.padding[2] = px(padding);
        let mut wrapper = style(Display::Block);
        wrapper.margin[2] = px(own);
        let mut last = style(Display::Block);
        last.margin[2] = px(nested);
        assert_root(
            node(scroller, vec![node(wrapper, vec![text(last)])]),
            |f| f.scroll.as_ref().unwrap().overflow.height,
            units(scrolled),
        );
    };
    extent(5., -6., 0., 16);
    extent(5., 0., -6., 16);
    extent(5., -2., -6., 16);
    extent(15., 0., -6., 25);
    extent(5., 0., 6., 27);
}

/// A box that margins collapse through scrolls to where they end below it, though a later
/// negative margin pulls the end of the content up.
#[test]
fn margins_collapsed_through_a_box_count_where_they_end() {
    let extent = |padding, before: Option<f32>, own: [f32; 2], next, scrolled| {
        let block = |top, bottom, height| {
            let mut style = style(Display::Block);
            [style.margin[0], style.margin[2]] = [px(top), px(bottom)];
            style.size[1] = height;
            node(style, vec![])
        };
        let mut scroller = style(Display::Block);
        scroller.overflow = [Overflow::Hidden; 2];
        scroller.padding[2] = px(padding);
        let first = before.map(|margin| block(0., margin, px(5.)));
        let rest = [
            block(own[0], own[1], LengthValue::Auto),
            block(next, 0., LengthValue::Auto),
        ];
        assert_root(
            node(scroller, first.into_iter().chain(rest).collect()),
            |f| f.scroll.as_ref().unwrap().overflow.height,
            units(scrolled),
        );
    };
    extent(0., None, [0., 32.], -3., 32);
    extent(4., None, [0., 32.], -3., 36);
    extent(0., None, [12., 32.], -3., 32);
    extent(0., None, [-12., 32.], -3., 20);
    extent(0., Some(0.), [0., 32.], -3., 37);
    extent(0., Some(-2.), [0., 32.], -3., 35);
    extent(0., Some(-4.), [0., 32.], -3., 33);
    extent(0., Some(10.), [-4., 32.], -30., 33);
    extent(0., Some(10.), [7., 32.], -30., 37);
}

/// Content alignment brings a box above the top into reach: it lies 28px down and scrolls
/// 10px to the right.
#[test]
fn a_box_that_content_alignment_brings_into_reach_scrolls() {
    let extent = |align, scrolled| {
        let mut scroller = style(Display::Block);
        scroller.overflow = [Overflow::Hidden; 2];
        scroller.size[1] = px(36.);
        scroller.align_content = align;
        let mut child = style(Display::Block);
        child.position = Position::Relative;
        child.inset[3] = px(10.);
        child.margin[0] = px(-8.);
        child.padding[2] = px(3.);
        assert_root(
            node(scroller, vec![node(child, vec![])]),
            |f| f.scroll.as_ref().unwrap().overflow.width,
            units(scrolled),
        );
    };
    extent(AlignContent::Start, 320);
    extent(AlignContent::Center, 330);
    extent(AlignContent::End, 330);
}

/// In a right-to-left container the left side is the end: a negative left margin stops at
/// the box's right edge, as a negative right margin stops at the left edge in the other
/// direction.
#[test]
fn a_negative_end_margin_stops_at_the_start_edge_in_both_directions() {
    let bounds = |direction, sides: [f32; 2], x, width| {
        let directed = |mut style: BoxStyle| {
            style.writing.direction = direction;
            style
        };
        let mut scroller = directed(style(Display::Flex));
        scroller.overflow = [Overflow::Hidden; 2];
        let mut child = directed(style(Display::Block));
        child.size[0] = px(10.);
        child.margin = [px(0.), px(sides[0]), px(9.), px(sides[1])];
        child.flex_shrink = 0.;
        let mut full = directed(style(Display::Block));
        full.size[0] = px(320.);
        full.flex_shrink = 0.;
        let children = vec![node(full, vec![]), node(child, vec![])];
        let extent = |f: &Fragment| {
            let overflow = f.scroll.as_ref().unwrap().overflow;
            (overflow.x, overflow.width)
        };
        assert_root(node(scroller, children), extent, (units(x), units(width)));
    };
    bounds(Direction::Ltr, [-15., 5.], 0, 325);
    bounds(Direction::Ltr, [-5., 5.], 0, 330);
    bounds(Direction::Rtl, [5., -15.], -5, 325);
    bounds(Direction::Rtl, [5., -5.], -10, 330);
}

/// Lines below the box of a flex item are in reach, however its height came to be less than
/// theirs. The text is 48px high in 100px and 80px in 50px, and its first line fits the box.
#[test]
fn lines_below_a_flex_item_scroll() {
    let extent = |mut flex: BoxStyle, item: BoxStyle, scrolled| {
        let mut scroller = style(Display::Block);
        scroller.overflow = [Overflow::Hidden; 2];
        scroller.position = Position::Relative;
        flex.display = Display::Flex;
        assert_root(
            node(scroller, vec![node(flex, vec![text(item)])]),
            |f| f.scroll.as_ref().unwrap().overflow.height,
            units(scrolled),
        );
    };
    let mut row = BoxStyle::default();
    row.size[0] = px(100.);
    let mut limited = BoxStyle::default();
    limited.max_size[1] = px(20.);
    extent(row.clone(), limited.clone(), 48);
    limited.overflow = [Overflow::Hidden; 2];
    extent(row.clone(), limited, 20);
    row.max_size[1] = px(20.);
    let mut stretched = BoxStyle::default();
    extent(row.clone(), stretched.clone(), 48);
    stretched.padding[0] = px(3.);
    extent(row, stretched, 51);
    let mut column = BoxStyle::default();
    column.flex_direction = FlexDirection::Column;
    column.position = Position::Absolute;
    let mut sized = BoxStyle::default();
    [sized.max_size[0], sized.size[1]] = [px(50.), px(20.)];
    extent(column.clone(), sized.clone(), 80);
    column.size[0] = px(100.);
    extent(column, sized, 80);
}
