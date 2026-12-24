//! Boxes with a preferred ratio (CSS Sizing 4 §4) at the sizes Chromium and Firefox give.
use super::*;

const MIN_CONTENT: LengthValue = LengthValue::Keyword(SizeKeyword::MinContent);

fn ratio(display: Display, width: f32, height: f32) -> BoxStyle {
    BoxStyle {
        aspect_ratio: Some(AspectRatio::new(width, height)),
        ..style(display)
    }
}

fn block(inside: Node) -> Node {
    node(style(Display::Block), vec![inside])
}

/// The content of an aligned box is a minimum for the width its ratio gives.
#[test]
fn an_aligned_box_is_no_narrower_than_its_content() {
    let mut aligned = justify(ratio(Display::Block, 1., 3.), AlignSelf::Start);
    aligned.size[1] = px(18.);
    let line = [0., 0., 320., 18.];
    let fitted = [0., 0., 40., 18.];
    assert_boxes(block(text(aligned.clone())), &[line, fitted]);
    assert_boxes(
        block(node(aligned, vec![text(style(Display::Block))])),
        &[line, fitted, [0., 0., 40., 80.]],
    );
}

/// Both browsers leave the margin out of the content height, and it does not leave the box
/// either: for collapsing, the height from a ratio is not automatic (CSS Sizing 4 §4.2.1).
#[test]
fn a_last_margin_does_not_lengthen_a_box_that_its_content_does() {
    let mut narrow = ratio(Display::Block, 1., 2.);
    narrow.size[0] = px(19.);
    let mut last = style(Display::Block);
    last.margin[2] = px(3.);
    let mut line = style(Display::Block);
    line.size[1] = px(5.);
    assert_boxes(
        node(
            style(Display::Block),
            vec![node(narrow, vec![text(last)]), node(line, vec![])],
        ),
        &[
            [0., 0., 320., 85.],
            [0., 0., 19., 80.],
            [0., 0., 19., 80.],
            [0., 80., 320., 5.],
        ],
    );
}

#[test]
fn a_texts_keyword_height_limit_is_the_height_from_its_ratio() {
    let mut limited = ratio(Display::Block, 1., 2.);
    limited.max_size[1] = MIN_CONTENT;
    assert_boxes(block(text(limited)), &[[0., 0., 320., 640.]; 2]);
}

/// The limits pass through the ratio to the content width, and a given height replaces it.
#[test]
fn a_texts_min_content_width_reads_its_ratio() {
    let of = |sizes: fn(&mut BoxStyle), ratio_of: (f32, f32), size: [f32; 2]| {
        let mut s = ratio(Display::Block, ratio_of.0, ratio_of.1);
        s.size[0] = MIN_CONTENT;
        sizes(&mut s);
        assert_boxes(
            block(text(s)),
            &[[0., 0., 320., size[1]], [0., 0., size[0], size[1]]],
        );
    };
    of(|s| s.min_size[1] = px(67.), (3., 2.), [100.5, 67.]);
    of(|s| s.max_size[1] = px(20.), (1., 3.), [6.65625, 20.]);
    of(|s| s.size[1] = px(34.), (1., 2.), [40., 34.]);
}

/// A percentage inside waits for the width that its box takes from its content.
#[test]
fn content_is_measured_before_its_percentages_resolve() {
    let mut quarter = style(Display::Block);
    quarter.size[0] = LengthValue::Percent(0.25);
    let mut square = ratio(Display::Block, 1., 1.);
    square.size[1] = px(12.);
    assert_boxes(
        block(node(square, vec![text(quarter)])),
        &[[0., 0., 320., 12.], [0., 0., 40., 12.], [0., 0., 10., 80.]],
    );
    let mut fifth = ratio(Display::Grid, 1., 3.);
    fifth.size[1] = px(39.);
    fifth.grid.columns = vec![GridTrackSize::Length(LengthValue::Percent(0.2))];
    assert_boxes(
        block(node(fifth, vec![text(style(Display::Block))])),
        &[[0., 0., 320., 39.], [0., 0., 40., 39.], [0., 0., 8., 80.]],
    );
}

/// The container's height gives an item its own, and so the width it counts with.
#[test]
fn a_lane_holds_the_width_that_a_percentage_height_gives() {
    let item = |height| {
        let mut s = ratio(Display::Block, 3., 2.);
        s.size[1] = LengthValue::Percent(height);
        node(s, vec![])
    };
    let mut lanes = style(Display::GridLanes);
    lanes.grid.columns = vec![GridTrackSize::Auto; 3];
    lanes.size[1] = px(186.);
    assert_boxes(
        node(lanes.clone(), vec![item(0.5)]),
        &[[0., 0., 320., 186.], [0., 0., 139.5, 93.]],
    );
    let mut half = style(Display::Block);
    half.size[1] = LengthValue::Percent(0.5);
    lanes.grid_container.justify_items = GridAlignment::Standard(AlignSelf::Stretch);
    assert_boxes(
        node(lanes, vec![image(half)]),
        &[[0., 0., 320., 186.], [0., 0., 186., 93.]],
    );
    let mut row = style(Display::Flex);
    row.size[1] = px(68.);
    assert_boxes(
        node(row, vec![node(style(Display::GridLanes), vec![item(1.)])]),
        &[
            [0., 0., 320., 68.],
            [0., 0., 102., 68.],
            [0., 0., 102., 68.],
        ],
    );
}

/// A percentage height without a basis is automatic, so CSS Sizing 4 §4.3 gives the block
/// and the grid 80px, as Firefox does. Chromium gives neither a minimum.
#[test]
fn a_percentage_height_without_a_basis_has_no_content_minimum() {
    for (display, line) in [
        (Display::Block, 80.),
        (Display::Flex, 58.),
        (Display::Grid, 80.),
    ] {
        let mut of = ratio(display, 3., 2.);
        of.size = [px(87.), LengthValue::Percent(1.)];
        let mut narrow = style(Display::Block);
        narrow.size[0] = px(61.);
        assert_boxes(
            block(node(of, vec![text(narrow)])),
            &[[0., 0., 320., 58.], [0., 0., 87., 58.], [0., 0., 61., line]],
        );
    }
}

/// Such a height is `auto` once the item is laid out, so its content is its minimum too.
#[test]
fn an_item_with_a_ratio_and_a_content_height_grows_to_its_content() {
    let mut item = ratio(Display::Block, 2., 1.);
    item.size = [px(40.), LengthValue::Keyword(SizeKeyword::MinContent)];
    let mut narrow = style(Display::Block);
    narrow.size[0] = px(20.);
    let mut row = style(Display::Flex);
    row.size[1] = px(100.);
    assert_boxes(
        node(row, vec![node(item, vec![text(narrow)])]),
        &[[0., 0., 320., 100.], [0., 0., 40., 80.], [0., 0., 20., 80.]],
    );
}

/// A column measures the content of its item for the automatic minimum. The height that
/// the item's ratio gives is no basis for a percentage in that measure (CSS Sizing 4 §4.3).
/// Firefox reads the percentage from that height, except in a grid.
#[test]
fn a_column_measures_an_item_without_the_height_of_its_ratio() {
    for display in [Display::Block, Display::Flex, Display::Grid] {
        for (percentage, height) in [(0.5, 40.), (2., 160.)] {
            let mut item = ratio(display, 2., 1.);
            item.size[0] = px(120.);
            let mut half = style(Display::Block);
            half.size = [px(20.), LengthValue::Percent(percentage)];
            let mut column = style(Display::Flex);
            column.flex_direction = FlexDirection::Column;
            assert_boxes(
                node(column, vec![node(item, vec![text(half)])]),
                &[
                    [0., 0., 320., 80.],
                    [0., 0., 120., 80.],
                    [0., 0., 20., height],
                ],
            );
        }
    }
}

/// The width of such an item is its height's through the ratio, and no less than its content.
#[test]
fn a_columns_item_with_a_keyword_width_is_no_narrower_than_its_content() {
    let mut item = ratio(Display::Block, 1., 2.);
    item.size = [MIN_CONTENT, px(21.)];
    let mut column = style(Display::Flex);
    column.flex_direction = FlexDirection::Column;
    let line = [0., 0., 320., 21.];
    let fitted = [0., 0., 40., 21.];
    assert_boxes(
        node(column.clone(), vec![text(item.clone())]),
        &[line, fitted],
    );
    assert_boxes(
        node(column, vec![node(item, vec![text(style(Display::Block))])]),
        &[line, fitted, [0., 0., 40., 80.]],
    );
}

/// The row gives the item its width before it stretches the height.
#[test]
fn a_stretched_height_does_not_widen_an_item_with_a_keyword_width() {
    for display in [Display::Block, Display::Flex, Display::Grid] {
        let mut item = ratio(display, 1., 3.);
        item.size[0] = MIN_CONTENT;
        assert_boxes(
            node(
                style(Display::Flex),
                vec![text(style(Display::Block)), node(item, vec![])],
            ),
            &[
                [0., 0., 320., 16.],
                [0., 0., 200., 16.],
                [200., 0., 0., 16.],
            ],
        );
    }
}

/// Firefox leaves the second item at the 50px of the ratio.
#[test]
fn an_item_stretches_to_the_height_that_another_gives_the_box() {
    let mut row = ratio(Display::Flex, 2., 1.);
    row.size[0] = px(100.);
    let mut tall = style(Display::Block);
    tall.size[1] = px(73.);
    let empty = node(style(Display::Block), vec![]);
    assert_boxes(
        block(node(row, vec![node(tall, vec![]), empty])),
        &[
            [0., 0., 320., 73.],
            [0., 0., 100., 73.],
            [0., 0., 0., 73.],
            [0., 0., 0., 73.],
        ],
    );
}

/// CSS Grid 2 §12.1 sizes the columns again once the rows are known, if that changes what an
/// item needs. Firefox does not: it leaves the column at the 40px of the text.
#[test]
fn a_column_is_sized_again_for_a_ratio_inside_its_item() {
    let mut narrow = style(Display::Block);
    narrow.size[0] = px(40.);
    let item = || {
        let square = node(ratio(Display::Block, 1., 1.), vec![]);
        node(style(Display::Flex), vec![square, text(narrow.clone())])
    };
    let mut grid = style(Display::Grid);
    grid.justify_content = JustifyContent::Start;
    let first = [[0., 0., 120., 80.], [0., 0., 80., 80.], [80., 0., 40., 80.]];
    assert_boxes(
        node(grid.clone(), vec![item()]),
        &[&[[0., 0., 320., 80.]], &first[..]].concat(),
    );
    // The rows then share the height that the maximum leaves the grid.
    grid.max_size[1] = px(100.);
    let mut clipped = narrow.clone();
    clipped.overflow = [Overflow::Hidden; 2];
    assert_boxes(
        node(grid, vec![item(), text(clipped)]),
        &[&[[0., 0., 320., 100.]], &first[..], &[[0., 80., 40., 20.]]].concat(),
    );
}

/// Before the rows are known, an item's percentage height is automatic. It refers to the
/// row after that, never to the grid.
#[test]
fn a_column_does_not_read_an_items_height_from_the_grid() {
    let mut item = style(Display::Flex);
    item.size[1] = LengthValue::Percent(1.);
    let mut grid = style(Display::Grid);
    grid.size = [px(161.), px(218.)];
    grid.grid_container.auto_tracks[1] = vec![GridTrackSize::Length(px(53.))];
    assert_boxes(
        node(
            grid,
            vec![node(
                item,
                vec![node(ratio(Display::Block, 1., 1.), vec![])],
            )],
        ),
        &[
            [0., 0., 161., 218.],
            [0., 0., 161., 53.],
            [0., 0., 53., 53.],
        ],
    );
}

/// A stretched item's width follows its row, so Chromium sizes the rows again within the
/// grid's maximum height. Firefox never does.
#[test]
fn rows_are_sized_again_only_for_an_item_with_a_ratio_that_stretches() {
    let grid = |item: BoxStyle| {
        let mut grid = style(Display::Grid);
        grid.max_size[1] = px(100.);
        let mut clipped = style(Display::Block);
        clipped.size[0] = px(40.);
        clipped.overflow = [Overflow::Hidden; 2];
        node(grid, vec![node(item, vec![]), text(clipped)])
    };
    let wide = ratio(Display::Block, 4., 1.);
    let mut centered = wide.clone();
    centered.align_self = AlignSelf::Center;
    let mut pushed = wide.clone();
    pushed.margin[0] = LengthValue::Auto;
    for (item, second) in [(wide, 20.), (centered, 80.), (pushed, 80.)] {
        assert_boxes(
            grid(item),
            &[
                [0., 0., 320., 100.],
                [0., 0., 320., 80.],
                [0., 80., 40., second],
            ],
        );
    }
}

/// The space that `align-content` puts between rows counts for an item's percentage height
/// when the columns are sized again only if the grid's own height is given.
#[test]
fn columns_are_sized_again_without_the_space_between_the_rows_of_an_automatic_height() {
    let mut grid = style(Display::Grid);
    grid.grid.columns = [GridTrackSize::Auto, GridTrackSize::Auto].into();
    grid.justify_content = JustifyContent::Start;
    grid.align_content = AlignContent::SpaceBetween;
    let mut half = style(Display::Block);
    half.size[1] = LengthValue::Percent(0.5);
    half.grid_item.placement[1][0] = GridLine::Span(2);
    let mut narrow = style(Display::Block);
    narrow.size[0] = px(10.);
    let (mut least, mut given) = (grid.clone(), grid);
    least.min_size[1] = px(100.);
    given.size[1] = px(100.);
    for (grid, second) in [(least, 20.), (given, 100.)] {
        assert_boxes(
            node(
                grid,
                vec![image(half.clone()), node(narrow.clone(), vec![])],
            ),
            &[
                [0., 0., 320., 100.],
                [0., 0., 100., 50.],
                [second, 0., 10., 0.],
            ],
        );
    }
}

/// Firefox keeps the column 40px wide, though the image in it is 80px wide.
#[test]
fn a_column_is_sized_again_for_an_image_inside_its_item() {
    let mut grid = style(Display::Grid);
    grid.grid.columns = [GridTrackSize::Auto, GridTrackSize::Auto].into();
    grid.justify_content = JustifyContent::Start;
    let mut half = style(Display::Block);
    half.size[1] = LengthValue::Percent(0.5);
    let mut half = image(half);
    // The host alone gives the ratio.
    half.0.aspect_ratio = None;
    let mut tall = style(Display::Block);
    tall.size = [px(10.), px(80.)];
    let item = node(style(Display::Block), vec![half]);
    assert_boxes(
        node(grid, vec![item, node(tall, vec![])]),
        &[
            [0., 0., 320., 80.],
            [0., 0., 80., 80.],
            [0., 0., 80., 40.],
            [80., 0., 10., 80.],
        ],
    );
}

/// A grid whose content is taller than its ratio asks for keeps the height that its rows
/// had before the columns were sized again.
#[test]
fn a_grid_with_a_ratio_keeps_the_height_of_its_first_rows() {
    let mut start = ratio(Display::Grid, 8., 1.);
    start.justify_content = JustifyContent::Start;
    let mut half = ratio(Display::Block, 1., 1.);
    half.size[1] = LengthValue::Percent(0.5);
    half.min_size[0] = px(0.);
    let mut wide = style(Display::Block);
    wide.size = [px(80.), px(10.)];
    assert_boxes(
        node(start, vec![node(half, vec![node(wide, vec![])])]),
        &[[0., 0., 320., 80.], [0., 0., 40., 40.], [0., 0., 80., 10.]],
    );
    // Firefox leaves both columns 160px wide.
    let mut second = style(Display::Block);
    second.grid_item.placement[0][0] = GridLine::Line(-3);
    let square = ratio(Display::Block, 1., 1.);
    assert_boxes(
        node(
            ratio(Display::Grid, 4., 1.),
            vec![node(second, vec![]), node(square, vec![])],
        ),
        &[
            [0., 0., 320., 160.],
            [0., 0., 80., 240.],
            [80., 0., 240., 240.],
        ],
    );
}

/// The content of an item with a ratio is measured again within the item's new height.
#[test]
fn a_column_is_sized_again_for_a_ratio_inside_an_item_with_a_ratio() {
    let mut grid = style(Display::Grid);
    grid.justify_content = JustifyContent::Start;
    let mut half = ratio(Display::Block, 1., 1.);
    half.size[1] = LengthValue::Percent(0.5);
    let mut tall = ratio(Display::Block, 1., 2.);
    tall.size[1] = px(80.);
    tall.max_size[1] = LengthValue::Percent(1.);
    let item = node(half, vec![node(tall, vec![])]);
    assert_boxes(
        node(grid, vec![node(style(Display::Block), vec![]), item]),
        &[
            [0., 0., 320., 40.],
            [0., 0., 20., 10.],
            [0., 10., 15., 15.],
            [0., 0., 7.5, 15.],
        ],
    );
}

/// An explicit minimum keeps the width that sized the row its item now depends on.
#[test]
fn an_explicit_minimum_is_not_measured_again_for_a_ratio_inside_its_item() {
    let mut grid = style(Display::Grid);
    grid.size[0] = px(200.);
    grid.grid.columns = [GridTrackSize::Auto, GridTrackSize::Fr(2.)].into();
    let mut free = style(Display::Block);
    free.min_size[0] = px(0.);
    let mut line = style(Display::Block);
    line.size[0] = px(200.);
    let mut quarter = style(Display::Block);
    quarter.min_size[0] = LengthValue::Keyword(SizeKeyword::MaxContent);
    quarter.max_size[1] = LengthValue::Percent(0.25);
    let mut wide = ratio(Display::Block, 2., 1.);
    wide.size[1] = px(80.);
    wide.max_size[1] = LengthValue::Percent(1.);
    assert_boxes(
        node(
            grid,
            vec![
                node(free, vec![node(line, vec![])]),
                node(quarter, vec![node(wide, vec![])]),
            ],
        ),
        &[
            [0., 0., 200., 80.],
            [0., 0., 40., 80.],
            [0., 0., 200., 0.],
            [40., 0., 160., 20.],
            [0., 0., 40., 20.],
        ],
    );
}

/// An item over several tracks has no automatic minimum if one of them is flexible (CSS
/// Grid 2 §6.6), so its column does not read its height, and the rows keep theirs. A track
/// that asks for the item's content does.
#[test]
fn rows_are_not_sized_again_for_an_image_over_a_flexible_track() {
    let flexible = GridTrackSize::Fr(1.);
    let content =
        GridTrackSize::MinMax(Box::new((GridTrackSize::MinContent, GridTrackSize::Fr(1.))));
    for (column, span, second) in [
        (flexible.clone(), 1, 10.),
        (flexible, 2, 20.),
        (content, 2, 10.),
    ] {
        let mut grid = style(Display::Grid);
        grid.max_size[1] = px(30.);
        grid.grid.columns = [column].into();
        let mut stretched = style(Display::Block);
        stretched.align_self = AlignSelf::Stretch;
        stretched.grid_item.placement[0][0] = GridLine::Span(span);
        let mut clipped = style(Display::Block);
        clipped.size[0] = px(40.);
        clipped.overflow = [Overflow::Hidden; 2];
        let mut tall = style(Display::Block);
        tall.size[1] = px(20.);
        let clipped = node(clipped, vec![node(tall, vec![])]);
        assert_boxes(
            node(grid, vec![image(stretched), clipped]),
            &[
                [0., 0., 320., 30.],
                [0., 0., 40., 20.],
                [0., 20., 40., second],
                [0., 0., 40., 20.],
            ],
        );
    }
}

/// In Chromium an explicit minimum alone does not size the columns again, but follows its
/// row if another item does. Firefox never lets a stretched row set the width.
#[test]
fn an_explicit_minimum_is_measured_again_if_another_item_repeats_the_columns() {
    let mut least = ratio(Display::Block, 2., 1.);
    least.min_size[0] = MIN_CONTENT;
    let mut tall = style(Display::Block);
    tall.size[1] = px(40.);
    for (second, at) in [(tall, 40.), (ratio(Display::Block, 1., 1.), 80.)] {
        let mut grid = style(Display::Grid);
        grid.size[0] = px(80.);
        grid.grid.columns = [GridTrackSize::Fr(1.), GridTrackSize::Fr(1.)].into();
        assert_boxes(
            node(
                grid,
                vec![node(least.clone(), vec![]), node(second, vec![])],
            ),
            &[[0., 0., 80., 40.], [0., 0., 80., 40.], [at, 0., 40., 40.]],
        );
    }
}

/// A grid sized to its content counts its columns against the width limits that its height
/// limits give through its ratio.
#[test]
fn a_ratio_grid_counts_its_columns_against_its_height_limits() {
    for (min, max, width) in [
        (74., LengthValue::Auto, 92.),
        (0., px(120.), 92.),
        (74., px(160.), 138.),
    ] {
        let mut grid = ratio(Display::Grid, 1., 1.);
        grid.min_size[1] = px(min);
        grid.max_size[1] = max;
        grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
            at: 0,
            tracks: vec![GridTrackSize::Length(px(46.))],
            fit: false,
        });
        let mut parent = style(Display::Grid);
        parent.grid_container.justify_items = GridAlignment::Standard(AlignSelf::Start);
        assert_boxes(
            node(parent, vec![node(grid, vec![])]),
            &[[0., 0., 320., width], [0., 0., width, width]],
        );
    }
}

/// A column's item that is as wide as its content measures its automatic minimum at the
/// width it has without its own height (CSS Flexbox 1 §4.5). The ratio box is 14.5px wide at
/// half of 58px and has no width of its own, so the item shrinks to the column.
#[test]
fn a_columns_content_minimum_does_not_read_the_items_height() {
    let boxes = |align, width, expected: [[f32; 4]; 2]| {
        let mut column = style(Display::Flex);
        column.flex_direction = FlexDirection::Column;
        column.align_items = align;
        column.size = [px(200.), px(20.)];
        let mut item = style(Display::Block);
        item.size = [width, px(58.)];
        let mut half = ratio(Display::Block, 1., 2.);
        half.size[1] = LengthValue::Percent(0.5);
        let [item_box, half_box] = expected;
        assert_boxes(
            node(column, vec![node(item, vec![node(half, vec![])])]),
            &[[0., 0., 200., 20.], item_box, half_box],
        );
    };
    let auto = LengthValue::Auto;
    let shrunk = [[195., 0., 5., 20.], [0., 0., 5., 10.]];
    boxes(AlignItems::FlexEnd, auto, shrunk);
    boxes(
        AlignItems::FlexEnd,
        LengthValue::Keyword(SizeKeyword::MaxContent),
        shrunk,
    );
    let whole = [[0., 0., 200., 58.], [0., 0., 14.5, 29.]];
    boxes(AlignItems::Stretch, auto, whole);
}

/// A row gives its item one width: the one that the item's height and ratio give, or its
/// content's narrowest. Firefox counts 30px for the second row, though its item is 40px wide.
#[test]
fn a_row_counts_an_item_at_the_width_of_its_ratio() {
    for (height, width) in [(60., 60.), (30., 40.)] {
        let mut row = style(Display::Flex);
        row.size[1] = px(height);
        let mut square = ratio(Display::Flex, 1., 1.);
        square.flex_wrap = FlexWrap::Wrap;
        let mut small = style(Display::Block);
        small.size = [px(40.), px(10.)];
        let items = [0, 1].map(|_| node(small.clone(), vec![])).into();
        let middle = node(style(Display::Flex), vec![node(square, items)]);
        assert_boxes(
            node(row, vec![middle]),
            &[
                [0., 0., 320., height],
                [0., 0., width, height],
                [0., 0., width, height],
                [0., 0., 40., 10.],
                [0., height / 2., 40., 10.],
            ],
        );
    }
}

#[test]
fn a_wrapping_column_makes_a_line_as_wide_as_an_items_ratio() {
    for display in [Display::Block, Display::Flex, Display::Grid] {
        let mut column = style(Display::Flex);
        column.flex_direction = FlexDirection::Column;
        column.flex_wrap = FlexWrap::Wrap;
        column.align_content = AlignContent::End;
        let mut item = ratio(display, 2., 1.);
        item.size[1] = px(100.);
        assert_boxes(
            node(column, vec![node(item, vec![])]),
            &[[0., 0., 320., 100.], [120., 0., 200., 100.]],
        );
    }
}

/// It breaks them there also while the column around it measures the height of its content.
#[test]
fn a_wrapping_column_breaks_its_lines_at_the_height_of_its_ratio() {
    let mut outer = style(Display::Flex);
    outer.flex_direction = FlexDirection::Column;
    let mut square = ratio(Display::Flex, 1., 1.);
    square.flex_direction = FlexDirection::Column;
    square.flex_wrap = FlexWrap::Wrap;
    square.size[0] = px(60.);
    let mut item = style(Display::Block);
    item.size[1] = px(40.);
    let items = [0, 1].map(|_| node(item.clone(), vec![])).into();
    assert_boxes(
        node(outer, vec![node(square, items)]),
        &[
            [0., 0., 320., 60.],
            [0., 0., 60., 60.],
            [0., 0., 30., 40.],
            [30., 0., 30., 40.],
        ],
    );
}

/// The row is stretched to the height it has already, which gives its item a definite height
/// and so a least width. An explicit minimum takes that width away.
#[test]
fn a_stretched_row_gives_a_ratio_with_a_definite_basis_its_least_width() {
    for (minimum, width) in [(LengthValue::Auto, 15.), (px(0.), 0.)] {
        let mut row = style(Display::Flex);
        row.size[0] = px(50.);
        let mut item = ratio(Display::Block, 1., 2.);
        item.flex_basis = px(0.);
        item.min_size[0] = minimum;
        let mut tall = style(Display::Block);
        tall.size[1] = px(30.);
        let row = node(row, vec![node(item, vec![]), node(tall, vec![])]);
        assert_boxes(
            node(style(Display::Flex), vec![row]),
            &[
                [0., 0., 320., 30.],
                [0., 0., 50., 30.],
                [0., 0., width, 30.],
                [width, 0., 0., 30.],
            ],
        );
    }
}

/// The row is as wide as its item's greatest height allows. The item itself is not narrower
/// than its content; Firefox makes it 10px wide.
#[test]
fn a_row_counts_an_item_at_the_width_of_its_greatest_height() {
    let displays = [Display::Block, Display::Flex, Display::Grid];
    let widest = [LengthValue::Auto, px(160.)];
    for (display, widest) in displays.into_iter().flat_map(|d| widest.map(|w| (d, w))) {
        let mut item = ratio(display, 1., 1.);
        item.max_size = [widest, px(10.)];
        let mut wide = style(Display::Block);
        wide.size = [px(20.), px(5.)];
        let item = node(item, vec![node(wide, vec![])]);
        let row = node(style(Display::Flex), vec![item]);
        assert_boxes(
            node(style(Display::Flex), vec![row]),
            &[
                [0., 0., 320., 10.],
                [0., 0., 10., 10.],
                [0., 0., 20., 10.],
                [0., 0., 20., 5.],
            ],
        );
    }
}

/// An image keeps a row as wide as its natural width, whatever part of the row its own width
/// is. At its narrowest the row leaves the image nothing, unless the image does not shrink.
/// Firefox makes the third image and the last row 0px wide.
#[test]
fn an_image_with_a_percentage_width_keeps_its_row_as_wide_as_it_is() {
    let auto = LengthValue::Auto;
    for (row_width, width, basis, shrink, outer, size) in [
        (auto, 0.25, 30., 1., 40., [30., 15.]),
        (auto, 1., 30., 1., 40., [40., 20.]),
        (auto, 0.25, 0., 1., 40., [10., 5.]),
        (MIN_CONTENT, 0.25, 30., 1., 0., [0., 0.]),
        (MIN_CONTENT, 0.25, 30., 0., 40., [30., 15.]),
    ] {
        let mut part = style(Display::Block);
        part.size[0] = LengthValue::Percent(width);
        part.flex_basis = px(basis);
        part.flex_shrink = shrink;
        let mut row = style(Display::Flex);
        row.size[0] = row_width;
        assert_boxes(
            node(style(Display::Flex), vec![node(row, vec![image(part)])]),
            &[
                [0., 0., 320., size[1]],
                [0., 0., outer, size[1]],
                [0., 0., size[0], size[1]],
            ],
        );
    }
}

/// A percentage maximum takes an image out of its row's narrowest width, not out of its widest.
#[test]
fn an_image_with_a_percentage_maximum_keeps_its_row_as_wide_as_it_is() {
    let auto = LengthValue::Auto;
    for (row_width, max, basis, shrink, outer, size) in [
        (auto, 1., 0., 1., 40., [40., 20.]),
        (auto, 0.5, 10., 1., 40., [20., 10.]),
        (auto, 0.5, 0., 0., 40., [20., 10.]),
        (MIN_CONTENT, 1., 0., 1., 0., [0., 0.]),
        (MIN_CONTENT, 0.5, 0., 0., 0., [0., 0.]),
    ] {
        let mut part = style(Display::Block);
        part.max_size[0] = LengthValue::Percent(max);
        part.flex_basis = px(basis);
        part.flex_shrink = shrink;
        let mut row = style(Display::Flex);
        row.size[0] = row_width;
        assert_boxes(
            node(style(Display::Flex), vec![node(row, vec![image(part)])]),
            &[
                [0., 0., 320., size[1]],
                [0., 0., outer, size[1]],
                [0., 0., size[0], size[1]],
            ],
        );
    }
}

/// The height limit of an item with a ratio limits what the item adds to a row that fits its
/// content, for each kind of item. The item is then wider, as its content keeps it from
/// shrinking. In Firefox it is 10px wide.
#[test]
fn a_height_limit_and_a_ratio_limit_what_an_item_adds_to_its_row() {
    for display in [Display::Flex, Display::Grid, Display::Block] {
        let mut item = ratio(display, 1., 2.);
        item.max_size[1] = px(20.);
        let mut inside = style(Display::Block);
        inside.size = [px(60.), px(5.)];
        let row = node(
            style(Display::Flex),
            vec![node(item, vec![node(inside, vec![])])],
        );
        assert_boxes(
            node(style(Display::Flex), vec![row]),
            &[
                [0., 0., 320., 20.],
                [0., 0., 10., 20.],
                [0., 0., 60., 20.],
                [0., 0., 60., 5.],
            ],
        );
    }
}

/// An item stretched in a row of definite height has a definite height too (CSS Flexbox 1 §9.8),
/// so its height limit does not limit its content, and the row holds the item as it is laid
/// out. A minimum of zero, or a row that does not stretch its item to its own height, leaves
/// the width of the greatest height.
#[test]
fn a_stretched_item_with_a_ratio_adds_its_content_to_a_row_of_definite_height() {
    let set: [(fn(&mut BoxStyle, &mut BoxStyle), f32); 7] = [
        (|_, _| {}, 60.),
        (|row, _| row.size[1] = LengthValue::Percent(1.), 60.),
        (|_, item| item.min_size[0] = px(0.), 10.),
        (|_, item| item.margin[0] = LengthValue::Auto, 10.),
        (|row, _| row.align_items = AlignItems::FlexStart, 10.),
        (|row, _| row.flex_wrap = FlexWrap::Wrap, 10.),
        (
            |row, _| (row.size[1], row.min_size[1]) = (LengthValue::Auto, px(30.)),
            10.,
        ),
    ];
    for display in [Display::Flex, Display::Grid, Display::Block] {
        for (case, (change, width)) in set.into_iter().enumerate() {
            let mut outer = style(Display::Flex);
            (outer.size[1], outer.align_items) = (px(30.), AlignItems::FlexStart);
            let mut row = style(Display::Flex);
            row.size[1] = px(30.);
            let mut item = ratio(display, 1., 2.);
            item.max_size[1] = px(20.);
            change(&mut row, &mut item);
            let mut inside = style(Display::Block);
            inside.size = [px(60.), px(5.)];
            inside.flex_shrink = 0.;
            let top = if case == 3 { 10. } else { 0. };
            let row = node(row, vec![node(item, vec![node(inside, vec![])])]);
            assert_boxes(
                node(outer, vec![row]),
                &[
                    [0., 0., 320., 30.],
                    [0., 0., width, 30.],
                    [0., top, width, 20.],
                    [0., 0., 60., 5.],
                ],
            );
        }
    }
}

/// The content that keeps an item of a column from shrinking is measured without the item's
/// own height, which here makes the content 25px wide.
#[test]
fn the_minimum_of_an_item_with_a_ratio_does_not_read_its_height() {
    let mut item = ratio(Display::Flex, 2., 1.);
    item.size[1] = px(50.);
    for (wrap, height) in [(FlexWrap::Wrap, 10.), (FlexWrap::Nowrap, 50.)] {
        let mut column = style(Display::Flex);
        column.flex_direction = FlexDirection::Column;
        column.flex_wrap = wrap;
        column.max_size[1] = px(10.);
        let inside = node(ratio(Display::Block, 1., 2.), vec![]);
        assert_boxes(
            node(column, vec![node(item.clone(), vec![inside])]),
            &[
                [0., 0., 320., 10.],
                [0., 0., 320., height],
                [0., 0., height / 2., height],
            ],
        );
    }
}

/// The columns of a table read percentage heights in a cell from the cell's own height, also in a
/// higher row. The widths of the columns are Chromium's and Firefox's.
#[test]
fn a_ratio_in_a_table_cell_gives_its_column_a_width_by_the_cells_height() {
    let cell = |height, content| {
        let mut cell = style(Display::Block);
        cell.part = Some(BoxPart::TableCell);
        cell.min_size[1] = height;
        node(cell, vec![content])
    };
    let table = |neighbour: f32| {
        let mut ratio = style(Display::Block);
        ratio.size[1] = LengthValue::Percent(0.5);
        ratio.aspect_ratio = Some(AspectRatio::new(14., 1.));
        let mut plain = style(Display::Block);
        plain.size = [px(10.), px(neighbour)];
        let mut table = style(Display::Grid);
        table.grid.columns = vec![GridTrackSize::MaxContent; 2];
        node(
            table,
            vec![
                cell(px(32.), text(ratio)),
                cell(LengthValue::Auto, node(plain, vec![])),
            ],
        )
    };
    // In the higher row the box itself is as wide as in Chromium. Firefox keeps it at 224.
    for (row, width) in [(32., 224.), (64., 448.)] {
        assert_boxes(
            table(row),
            &[
                [0., 0., 320., row],
                [0., 0., 224., row],
                [0., 0., width, row / 2.],
                [224., 0., 10., row],
                [0., 0., 10., row],
            ],
        );
    }
}

/// The box's own padding is a least height, so it gives the box a least width through the
/// ratio, whatever the box holds (CSS Sizing 4 §5.1): an item grows and shrinks from it.
#[test]
fn an_items_own_padding_gives_it_a_width_through_its_ratio() {
    let row = |width: f32| {
        let mut row = style(Display::Flex);
        row.size[0] = px(width);
        row.align_items = AlignItems::Start;
        row
    };
    let item = |display, wide: f32, edit: fn(&mut BoxStyle)| {
        let mut item = ratio(display, wide, 1.);
        item.box_sizing = BoxSizing::BorderBox;
        item.padding[0] = px(6.);
        edit(&mut item);
        item
    };
    let small = |width| {
        let mut small = style(Display::Block);
        small.size = [px(width), px(1.)];
        node(small, vec![])
    };
    let grows: fn(&mut BoxStyle) = |s| s.flex_grow = 0.5;
    let no_minimum: fn(&mut BoxStyle) = |s| s.min_size[0] = px(0.);
    for display in [Display::Block, Display::Flex, Display::Grid] {
        let whole = [0., 0., 90., 25.5];
        let grown = [0., 0., 51., 25.5];
        assert_boxes(
            node(row(90.), vec![node(item(display, 2., grows), vec![])]),
            &[whole, grown],
        );
        assert_boxes(
            node(
                row(90.),
                vec![node(item(display, 2., grows), vec![small(4.)])],
            ),
            &[whole, grown, [0., 6., 4., 1.]],
        );
        assert_boxes(
            node(row(90.), vec![node(item(display, 2., no_minimum), vec![])]),
            &[[0., 0., 90., 6.], [0., 0., 12., 6.]],
        );
        let shrunk = node(item(display, 4., no_minimum), vec![]);
        let share = 853. / 64.;
        assert_boxes(
            node(row(20.), vec![shrunk, small(12.)]),
            &[
                [0., 0., 20., 6.],
                [0., 0., share, 6.],
                [share, 0., 20. - share, 1.],
            ],
        );
        let mut column = row(90.);
        column.size[0] = LengthValue::Keyword(SizeKeyword::FitContent);
        column.flex_direction = FlexDirection::Column;
        assert_boxes(
            node(
                style(Display::Block),
                vec![node(column, vec![node(item(display, 2., |_| {}), vec![])])],
            ),
            &[[0., 0., 320., 6.], [0., 0., 12., 6.], [0., 0., 12., 6.]],
        );
    }
}

/// The ratio of an item gives it a height from the narrowest width of its content. The content can
/// read that height and get wider, which then widens the item (CSS Flexbox 1 §9.4 and CSS Sizing 4
/// §5.1). The widths are Chromium's and Firefox's.
#[test]
fn a_column_items_minimum_width_follows_the_height_its_ratio_gives() {
    let check = |edit: fn(&mut BoxStyle, &mut BoxStyle), [width, height, content]: [f32; 3]| {
        let mut column = BoxStyle {
            flex_direction: FlexDirection::Column,
            size: [px(300.), LengthValue::Auto],
            ..style(Display::Flex)
        };
        let mut item = BoxStyle {
            size: [LengthValue::Auto, LengthValue::Percent(0.75)],
            align_self: AlignSelf::Start,
            ..ratio(Display::Block, 1., 2.)
        };
        edit(&mut column, &mut item);
        let mut reads_height = ratio(Display::Block, 16., 9.);
        reads_height.min_size[1] = LengthValue::Percent(0.5);
        let mut inner = style(Display::Block);
        inner.size = [px(10.), px(4.)];
        let reads_height = node(reads_height, vec![node(inner, vec![])]);
        assert_boxes(
            node(column, vec![node(item, vec![reads_height])]),
            &[
                [0., 0., 300., height],
                [0., 0., width, height],
                [0., 0., content, height / 2.],
                [0., 0., 10., 4.],
            ],
        );
    };
    let wide = 17.765625;
    check(|_, _| {}, [wide, 20., wide]);
    check(|_, item| item.min_size[0] = px(0.), [10., 20., wide]);
    check(|_, item| item.max_size[0] = px(15.), [15., 20., wide]);
    check(|_, item| item.size[0] = MIN_CONTENT, [wide, 20., wide]);
    check(
        |_, item| item.min_size[1] = px(40.),
        [35.546875, 40., 35.546875],
    );
    check(
        |_, item| item.max_size[1] = px(12.),
        [10.65625, 12., 10.65625],
    );
    check(
        |column, _| column.flex_wrap = FlexWrap::Wrap,
        [wide, 20., wide],
    );
    let grown = |column: &mut BoxStyle, item: &mut BoxStyle| {
        column.min_size[1] = px(30.);
        item.flex_grow = 1.;
    };
    check(grown, [26.65625, 30., 26.65625]);
}

/// A wrapping column looks for its content width before it gives its items a height. An item whose
/// height is a percentage has no width then, as in Chromium and Firefox.
#[test]
fn a_wrapping_columns_content_width_reads_no_height_that_it_distributes() {
    let item = BoxStyle {
        size: [LengthValue::Auto, LengthValue::Percent(0.5)],
        flex_basis: px(160.),
        align_self: AlignSelf::Baseline,
        ..ratio(Display::Block, 3., 2.)
    };
    let column = BoxStyle {
        flex_direction: FlexDirection::Column,
        flex_wrap: FlexWrap::Wrap,
        ..style(Display::Flex)
    };
    let empty = node(style(Display::Block), vec![]);
    let column = node(column, vec![node(item, vec![]), empty]);
    assert_boxes(
        node(style(Display::Flex), vec![column]),
        &[
            [0., 0., 320., 160.],
            [0., 0., 0., 160.],
            [0., 0., 240., 160.],
            [0., 160., 240., 0.],
        ],
    );
}
