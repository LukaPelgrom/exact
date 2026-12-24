//! Track sizes against Chromium's.
use super::*;

/// A text with an authored minimum counts with that minimum while its grid's intrinsic width
/// is measured, not with its longest word. (CSS Grid 2 §12.5, step 3, has the longest word.)
#[test]
fn an_authored_minimum_width_holds_while_a_grid_is_measured() {
    let text = |span, minimum| {
        let mut item = style(Display::Block);
        item.grid_item.placement[0][0] = GridLine::Span(span);
        item.min_size[0] = minimum;
        text(item)
    };
    // The 40px of the text over three columns leave 13.3px in each of the last two, past
    // the 200px of the first.
    let fitted = |minimum, width: f32, last: f32| {
        let items = vec![text(3, LengthValue::Auto), text(1, minimum)];
        assert_boxes(
            node(
                style(Display::Flex),
                vec![node(style(Display::Grid), items)],
            ),
            &[
                [0., 0., 320., 32.],
                [0., 0., width, 32.],
                [0., 0., width, 16.],
                [0., 16., last, 16.],
            ],
        );
    };
    fitted(px(0.), 226.671875, 200.);
    fitted(LengthValue::Auto, 200., 200.);
    for (minimum, width) in [(px(12.), 30.), (LengthValue::Auto, 40.)] {
        let mut narrow = style(Display::Grid);
        narrow.size[0] = px(30.);
        let grid = node(style(Display::Grid), vec![text(3, minimum)]);
        assert_boxes(
            node(narrow, vec![grid]),
            &[
                [0., 0., 30., 80.],
                [0., 0., width, 80.],
                [0., 0., width, 80.],
            ],
        );
    }
}

/// An item in a fixed track moves one that shares its baseline and spans on (CSS Grid 2
/// §12.5): an empty item starts 39px down, so its rows hold 39px.
#[test]
fn a_baseline_in_a_fixed_track_moves_a_spanning_item() {
    let mut rows = columns(Display::Grid, &[70., 70.]);
    rows.grid.rows = vec![GridTrackSize::Length(px(19.))];
    rows.align_items = AlignItems::Baseline;
    let mut spanning = style(Display::Block);
    spanning.grid_item.placement[1][0] = GridLine::Span(3);
    let mut tall = style(Display::Block);
    tall.size[1] = px(39.);
    assert_boxes(
        node(rows, vec![node(spanning, vec![]), node(tall, vec![])]),
        &[[0., 0., 320., 39.], [0., 39., 70., 0.], [70., 0., 70., 39.]],
    );

    let mut fitted = columns(Display::Grid, &[30.]);
    fitted.grid.columns.push(GridTrackSize::MaxContent);
    fitted.grid_container.justify_items = GridAlignment::Standard(AlignSelf::Baseline);
    let mut spanning = style(Display::Block);
    spanning.grid_item.placement[0] = [GridLine::Line(1), GridLine::Line(3)];
    let mut moved = style(Display::Block);
    moved.margin[3] = px(10.);
    let mut last = style(Display::Block);
    last.grid_item.placement[0][0] = GridLine::Line(2);
    last.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Stretch);
    let children = vec![text(spanning), node(moved, vec![]), node(last, vec![])];
    assert_boxes(
        node(fitted, children),
        &[
            [0., 0., 320., 16.],
            [10., 0., 200., 16.],
            [10., 16., 0., 0.],
            [30., 16., 180., 0.],
        ],
    );
}

/// A nested grid counts no wider than its maximum width, also when its minimum is a keyword.
#[test]
fn a_nested_grid_contributes_its_clamped_width() {
    for kind in [Display::Grid, Display::Flex, Display::Block] {
        let mut grid = style(Display::Grid);
        grid.size[0] = px(320.);
        grid.grid.columns = vec![GridTrackSize::Auto, GridTrackSize::Fr(1.)];
        let mut nested = style(kind);
        nested.size[0] = px(92.);
        nested.min_size[0] = LengthValue::Keyword(SizeKeyword::MinContent);
        nested.max_size[0] = px(6.);
        let next = node(style(Display::Block), vec![]);
        assert_boxes(
            node(grid, vec![node(nested, vec![]), next]),
            &[[0., 0., 320., 0.], [0., 0., 6., 0.], [6., 0., 314., 0.]],
        );
    }
}

/// An item in one `minmax(min-content, 1fr)` row sizes it together with an item over both
/// rows, not before it (CSS Grid 2 §12.5, step 4): 22px and half of 32px make both rows 22px.
#[test]
fn flexible_min_content_rows_grow_for_all_their_items_at_once() {
    let rows = |tall, heights: [f32; 2]| {
        let mut grid = columns(Display::Grid, &[160., 160.]);
        let row = |factor| {
            GridTrackSize::MinMax(Box::new((
                GridTrackSize::MinContent,
                GridTrackSize::Fr(factor),
            )))
        };
        grid.grid.rows = vec![row(1.), row(heights[1] / heights[0])];
        let item = |column, row, height| {
            let mut item = style(Display::Block);
            item.grid_item.placement = [[GridLine::Line(column), GridLine::Auto], row];
            let mut content = style(Display::Block);
            content.size[1] = px(height);
            node(item, vec![node(content, vec![])])
        };
        let both = heights[0] + heights[1];
        let children = vec![
            item(1, [GridLine::Line(1), GridLine::Auto], 22.),
            item(2, [GridLine::Line(1), GridLine::Line(3)], tall),
        ];
        assert_boxes(
            node(grid, children),
            &[
                [0., 0., 320., both],
                [0., 0., 160., heights[0]],
                [0., 0., 160., 22.],
                [160., 0., 160., both],
                [0., 0., 160., tall],
            ],
        );
    };
    rows(32., [22., 22.]);
    rows(62., [31., 31.]);
    rows(62., [22., 44.]);
}

/// A spanning item's minimum goes to the `0.5fr` column beside the least width of the other,
/// 20%, not the width free space gives that one (CSS Grid 2 §12.5).
#[test]
fn a_spanning_minimum_meets_the_least_width_of_flexible_columns() {
    for display in [Display::Grid, Display::GridLanes] {
        let mut grid = style(display);
        grid.size[0] = px(50.);
        let share = GridTrackSize::Length(LengthValue::Percent(0.2));
        let second = GridTrackSize::MinMax(Box::new((share, GridTrackSize::Fr(1.))));
        grid.grid.columns = vec![GridTrackSize::Fr(0.5), second];
        let mut spanning = style(Display::Block);
        spanning.grid_item.placement[0] = [GridLine::Line(1), GridLine::Line(3)];
        spanning.size[0] = px(50.);
        spanning.size[1] = px(9.);
        let mut last = style(Display::Block);
        last.grid_item.placement[0][0] = GridLine::Line(2);
        assert_boxes(
            node(grid, vec![node(spanning, vec![]), node(last, vec![])]),
            &[[0., 0., 50., 9.], [0., 0., 50., 9.], [40., 9., 10., 0.]],
        );
    }
}

/// A negative margin in a flex row takes its width from the row's contribution, also when
/// its own item is empty: 43px less 1px.
#[test]
fn a_flex_row_contributes_its_items_and_their_negative_margins() {
    for margins in [[-5., 4.], [-50., 0.]] {
        let mut grid = style(Display::Grid);
        grid.size[0] = px(119.);
        grid.grid.columns = vec![GridTrackSize::Auto, GridTrackSize::Fr(1.)];
        let mut empty = style(Display::Block);
        [empty.margin[1], empty.margin[3]] = margins.map(px);
        let mut wide = style(Display::Block);
        wide.size[0] = px(43.);
        let row = node(
            style(Display::Flex),
            vec![node(empty, vec![]), node(wide, vec![])],
        );
        let width = (43. + margins[0] + margins[1]).max(0.);
        assert_root(
            node(grid, vec![row, node(style(Display::Block), vec![])]),
            |f| f.children[1].x,
            units(width as i32),
        );
    }
}

/// A flex column of automatic height gives its items no definite height (CSS Flexbox 1 §9.8),
/// so the rows of a grid in it size to their items even past its `max-height`. A definite
/// column height caps them.
#[test]
fn rows_do_not_shrink_to_a_height_from_an_automatic_flex_column() {
    for (height, row) in [(LengthValue::Auto, 80.), (px(200.), 50.)] {
        let mut item = style(Display::Block);
        item.min_size[1] = px(50.);
        let mut grid = style(Display::Grid);
        grid.max_size[1] = px(50.);
        grid.grid.columns = vec![GridTrackSize::Length(px(50.))];
        let mut column = style(Display::Flex);
        column.flex_direction = FlexDirection::Column;
        column.size[1] = height;
        assert_boxes(
            node(column, vec![node(grid, vec![text(item)])]),
            &[
                [0., 0., 320., if row == 80. { 50. } else { 200. }],
                [0., 0., 320., 50.],
                [0., 0., 50., row],
            ],
        );
    }
}

/// The given height of a wrapping column breaks its lines, whose widths add up.
#[test]
fn a_track_holds_every_line_of_a_wrapping_column() {
    let mut grid = style(Display::Grid);
    grid.grid.columns = vec![GridTrackSize::Auto, GridTrackSize::Fr(1.)];
    let mut column = style(Display::Flex);
    column.flex_direction = FlexDirection::Column;
    column.flex_wrap = FlexWrap::Wrap;
    column.size[1] = px(88.);
    let item = |width, height| {
        let mut item = style(Display::Block);
        item.size = [px(width), px(height)];
        node(item, vec![])
    };
    let column = node(column, vec![item(35., 80.), item(100., 16.)]);
    assert_root(
        node(grid, vec![column, node(style(Display::Block), vec![])]),
        |f| f.children[1].x,
        units(135),
    );
}

/// The rows of a grid shrink to its `max-height` in a column of definite height, also when
/// the column wraps and stretches the grid to another width than its content's.
#[test]
fn rows_shrink_to_a_height_in_a_column_that_stretches_the_grid() {
    let mut item = style(Display::Block);
    item.min_size[1] = px(28.);
    item.max_size[0] = px(100.);
    let mut grid = style(Display::Grid);
    grid.grid.columns = vec![GridTrackSize::Auto];
    grid.max_size[1] = px(6.);
    let mut wide = style(Display::Block);
    wide.size = [px(150.), px(10.)];
    wide.padding[1] = LengthValue::Percent(0.1);
    let mut column = style(Display::Flex);
    column.flex_direction = FlexDirection::Column;
    column.flex_wrap = FlexWrap::Wrap;
    let column = node(
        column,
        vec![node(wide, vec![]), node(grid, vec![text(item)])],
    );
    assert_boxes(
        node(style(Display::Flex), vec![column]),
        &[
            [0., 0., 320., 16.],
            [0., 0., 150., 16.],
            [0., 0., 165., 10.],
            [0., 10., 165., 6.],
            [0., 0., 100., 28.],
        ],
    );
}

/// The least width of a row is the sum of its items' in either direction.
#[test]
fn a_reversed_row_widens_a_flexible_track() {
    let mut grid = style(Display::Grid);
    grid.size[0] = px(30.);
    grid.grid.columns = vec![GridTrackSize::Fr(1.)];
    let mut row = style(Display::Flex);
    row.flex_direction = FlexDirection::RowReverse;
    let item = || {
        let mut item = style(Display::Block);
        item.size = [px(20.), px(10.)];
        item.flex_shrink = 0.;
        node(item, vec![])
    };
    assert_boxes(
        node(grid, vec![node(row, vec![item(), item()])]),
        &[
            [0., 0., 30., 10.],
            [0., 0., 40., 10.],
            [20., 0., 20., 10.],
            [0., 0., 20., 10.],
        ],
    );
}

/// An item's percentage height is a part of its row, which only a fixed row gives while
/// the columns are sized. The height of the grid gives none.
#[test]
fn a_columns_item_reads_its_height_from_a_fixed_row() {
    for (rows, [width, height]) in [
        (vec![], [40., 20.]),
        (vec![GridTrackSize::Length(px(10.))], [20., 10.]),
    ] {
        let mut grid = style(Display::Grid);
        grid.size[1] = px(10.);
        grid.justify_content = JustifyContent::Start;
        grid.grid.rows = rows;
        let mut full = style(Display::Block);
        full.size[1] = LengthValue::Percent(1.);
        let item = node(full.clone(), vec![image(full)]);
        assert_boxes(
            node(grid, vec![item]),
            &[
                [0., 0., 320., 10.],
                [0., 0., width, height],
                [0., 0., width, height],
            ],
        );
    }
}

/// An item with a percentage height shares the baseline it has without that height, if its
/// rows are fixed. The item beside it then grows the automatic rows it also spans.
#[test]
fn a_percentage_height_in_a_fixed_row_shares_its_baseline() {
    for (rows, height, item, at) in [
        (vec![GridTrackSize::Length(px(10.))], 20., [5., 2.5], 2.5),
        (vec![], 20., [10., 5.], 0.),
    ] {
        let mut grid = columns(Display::Grid, &[77., 77.]);
        grid.align_items = AlignItems::Baseline;
        grid.grid.rows = rows;
        let mut picture = style(Display::Block);
        picture.size[1] = LengthValue::Percent(0.25);
        let mut beside = style(Display::Block);
        beside.grid_item.placement[1][0] = GridLine::Span(3);
        assert_boxes(
            node(grid, vec![image(picture), node(beside, vec![])]),
            &[
                [0., 0., 320., height],
                [0., 0., item[0], item[1]],
                [77., at, 77., 0.],
            ],
        );
    }
}

/// While a grid has no width, a repeated track's percentage is a part of the grid's minimum
/// width, or of zero, and not of its maximum. Firefox does not take the minimum either.
#[test]
fn a_maximum_width_is_no_basis_for_a_repeated_track() {
    for (min, max, width) in [
        (0., px(80.), 40.),
        (16., px(80.), 40.),
        (16., LengthValue::Auto, 20.),
    ] {
        let mut grid = style(Display::Grid);
        grid.size[0] = LengthValue::Keyword(SizeKeyword::MaxContent);
        grid.min_size[0] = px(min);
        grid.max_size[0] = max;
        grid.grid_container.auto_repeat[0] = Some(GridAutoRepeat {
            at: 0,
            tracks: vec![GridTrackSize::Length(LengthValue::Percent(0.5))],
            fit: false,
        });
        let item = || {
            let mut item = style(Display::Block);
            item.size = [px(10.); 2];
            node(item, vec![])
        };
        let mut boxes = vec![[0., 0., width, 20.]];
        for y in [0., 10.] {
            boxes.extend([[0., y, 10., 10.], [width / 2., y, 10., 10.]]);
        }
        assert_boxes(node(grid, vec![item(), item(), item(), item()]), &boxes);
    }
}

/// A flex column that is itself too low shrinks a grid below its rows, which then share the
/// height they get. The numbers are Chromium's.
#[test]
fn a_flex_column_shrinks_the_rows_of_a_grid() {
    for (height, limit) in [(60., LengthValue::Auto), (60., px(70.)), (40., px(70.))] {
        let mut item = style(Display::Block);
        item.min_size[1] = px(50.);
        let mut grid = style(Display::Grid);
        grid.overflow = [Overflow::Hidden; 2];
        grid.max_size[1] = limit;
        grid.grid.columns = vec![GridTrackSize::Length(px(50.))];
        let mut column = style(Display::Flex);
        column.flex_direction = FlexDirection::Column;
        column.max_size[1] = px(height);
        assert_boxes(
            node(column, vec![node(grid, vec![text(item)])]),
            &[
                [0., 0., 320., height],
                [0., 0., 320., height],
                [0., 0., 50., height.max(50.)],
            ],
        );
    }
}

/// An item with a row and no column goes past the earlier ones that start in the same row, and
/// not past one that only reaches into it. The numbers are Chromium's and Firefox's.
#[test]
fn an_item_in_a_row_can_go_before_one_that_starts_above_it() {
    let item = |row: i32, end| {
        let mut item = style(Display::Block);
        item.size[1] = px(10.);
        item.grid_item.placement[1] = [GridLine::Line(row), GridLine::Line(end)];
        node(item, vec![])
    };
    assert_boxes(
        node(
            style(Display::Grid),
            vec![item(1, 2), item(1, 3), item(2, 3)],
        ),
        &[
            [0., 0., 320., 20.],
            [0., 0., 160., 10.],
            [160., 0., 160., 10.],
            [0., 10., 160., 10.],
        ],
    );
}

/// Columns are sized first as if rows had their fixed maximum, so an image stretched over such
/// rows does not have them sized again within the maximum height. The numbers are Chromium's and
/// Firefox's.
#[test]
fn an_image_over_rows_with_a_fixed_maximum_leaves_their_heights() {
    let mut grid = style(Display::Grid);
    grid.max_size[1] = px(144.);
    grid.grid_container.auto_tracks[1] = vec![GridTrackSize::MinMax(Box::new((
        GridTrackSize::Auto,
        GridTrackSize::Length(px(29.)),
    )))];
    let mut picture = style(Display::Block);
    picture.grid_item.placement[1][0] = GridLine::Span(2);
    picture.grid_item.align_self = GridAlignment::Standard(AlignSelf::Stretch);
    let mut high = style(Display::Block);
    high.size[1] = px(64.);
    let last = style(Display::Block);
    assert_boxes(
        node(
            grid,
            vec![image(picture), node(high, vec![]), node(last, vec![])],
        ),
        &[
            [0., 0., 320., 144.],
            [0., 0., 116., 58.],
            [0., 58., 320., 64.],
            [0., 122., 320., 29.],
        ],
    );
}
