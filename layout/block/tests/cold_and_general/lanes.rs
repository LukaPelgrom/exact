//! Grid lanes against Chromium's boxes.
use super::*;

/// Chromium gives lanes without items no height for their rows, whether these are fixed or
/// sized again at the height they give, as flexible and percentage rows are.
#[test]
fn row_lanes_without_items_have_no_height() {
    let percent = GridTrackSize::Length(LengthValue::Percent(0.2));
    let fixed = GridTrackSize::Length(px(40.));
    for (gap, rows) in [
        (0., vec![fixed.clone()]),
        (0., vec![GridTrackSize::Fr(0.5), fixed.clone()]),
        (8., vec![GridTrackSize::Fr(0.5), GridTrackSize::Fr(1.)]),
        (5., vec![percent, fixed]),
    ] {
        let mut lanes = style(Display::GridLanes);
        lanes.gap[1] = px(gap);
        lanes.grid.rows = rows;
        assert_boxes(node(lanes.clone(), vec![]), &[[0., 0., 320., 0.]]);
        lanes.min_size[1] = px(10.);
        assert_boxes(node(lanes.clone(), vec![]), &[[0., 0., 320., 10.]]);
        lanes.size[1] = px(32.);
        assert_boxes(node(lanes.clone(), vec![]), &[[0., 0., 320., 32.]]);
        lanes.max_size[1] = LengthValue::Keyword(SizeKeyword::MaxContent);
        assert_boxes(node(lanes.clone(), vec![]), &[[0., 0., 320., 10.]]);
        lanes.max_size[1] = LengthValue::Auto;
        lanes.min_size[1] = LengthValue::Keyword(SizeKeyword::MaxContent);
        assert_boxes(node(lanes, vec![]), &[[0., 0., 320., 32.]]);
    }
}

/// The rows still have their sizes for an absolute child: a `50%` row is half of the 15px
/// that the rows make first, so the fourth line is at 22.5px.
#[test]
fn row_lanes_without_items_place_absolute_boxes_in_their_rows() {
    let mut lanes = style(Display::GridLanes);
    lanes.position = Position::Relative;
    lanes.grid.rows = vec![
        GridTrackSize::Fr(1.),
        GridTrackSize::Length(LengthValue::Percent(0.5)),
        GridTrackSize::Length(px(15.)),
    ];
    let mut child = style(Display::Block);
    child.position = Position::Absolute;
    child.grid_item.placement[1][0] = GridLine::Line(4);
    assert_boxes(
        node(lanes, vec![node(child, vec![])]),
        &[[0., 0., 320., 0.], [0., 22.5, 0., 0.]],
    );
}

/// Lanes align what they hold, past the gap after it: an item of -7px and a 4px gap leave
/// 48px of 44px, and nothing of an automatic height, which is not negative.
#[test]
fn lanes_align_items_with_negative_margins() {
    let place = |height, content, item: AlignItems, margin: [f32; 2], y| {
        let mut lanes = style(Display::GridLanes);
        lanes.size[1] = height;
        lanes.gap[1] = px(4.);
        lanes.align_content = content;
        lanes.grid_container.align_items = match item {
            AlignItems::FlexEnd => GridAlignment::Standard(AlignSelf::End),
            _ => GridAlignment::Standard(AlignSelf::Normal),
        };
        let mut child = style(Display::Block);
        [child.margin[0], child.margin[2]] = margin.map(px);
        let height = if height == LengthValue::Auto { 0. } else { 44. };
        assert_boxes(
            node(lanes, vec![node(child, vec![])]),
            &[[0., 0., 320., height], [0., y, 320., 0.]],
        );
    };
    let (own, auto) = (px(44.), LengthValue::Auto);
    use AlignItems::{FlexEnd, Stretch};
    place(own, AlignContent::FlexEnd, Stretch, [-7., 0.], 41.);
    place(own, AlignContent::Center, Stretch, [0., -7.], 24.);
    place(own, AlignContent::FlexEnd, Stretch, [-3., 0.], 44.);
    place(auto, AlignContent::Stretch, FlexEnd, [0., -7.], 0.);
    place(auto, AlignContent::Stretch, FlexEnd, [0., -4.], 0.);
}

/// Row lanes export the baselines of the first item in their first and last rows, whether or
/// not others share one there. A grid exports the shared one (CSS Grid 2 §11.6).
#[test]
fn row_lanes_export_the_baseline_of_an_item() {
    let below = |items: &[(i32, f32, bool)], last, offset| {
        let mut grid = columns(Display::Grid, &[160., 160.]);
        grid.align_items = if last {
            AlignItems::LastBaseline
        } else {
            AlignItems::Baseline
        };
        let mut lanes = style(Display::GridLanes);
        lanes.grid.rows = vec![
            GridTrackSize::Length(px(20.)),
            GridTrackSize::Length(px(30.)),
        ];
        let items = items.iter().map(|&(row, height, shares)| {
            let mut item = style(Display::Block);
            item.size[1] = px(height);
            item.grid_item.placement[1][0] = GridLine::Line(row);
            if shares {
                item.grid_item.align_self = GridAlignment::Standard(AlignSelf::Baseline);
            }
            node(item, vec![])
        });
        let mut tall = style(Display::Block);
        tall.size[1] = px(60.);
        let grid = node(grid, vec![node(lanes, items.collect()), node(tall, vec![])]);
        assert_root(grid, |f| f.children[0].y, units(offset));
    };
    let shared = [
        (2, 3., false),
        (1, 5., false),
        (1, 7., true),
        (2, 11., true),
    ];
    below(&shared, false, 55);
    below(&shared, true, 37);
    below(&[(1, 9., true), (1, 19., true)], false, 41);
}

/// Column lanes export the first baseline of an item where the lanes placed it: aligning it
/// in its space does not move the line, aligning the content does.
#[test]
fn column_lanes_export_baselines_before_items_align() {
    let line = |align: fn(&mut BoxStyle), y| {
        let mut grid = columns(Display::Grid, &[160., 160.]);
        grid.align_items = AlignItems::Baseline;
        let mut lanes = columns(Display::GridLanes, &[80., 80.]);
        lanes.size[1] = px(100.);
        align(&mut lanes);
        let item = |height| {
            let mut item = style(Display::Block);
            item.size[1] = px(height);
            text(item)
        };
        let lanes = node(lanes, vec![item(16.), item(40.)]);
        let empty = node(style(Display::Block), vec![]);
        assert_root(
            node(grid, vec![lanes, empty]),
            |f| f.children[1].y,
            units(y),
        );
    };
    line(|_| {}, 16);
    line(
        |s| s.grid_container.align_items = GridAlignment::Standard(AlignSelf::End),
        16,
    );
    line(|s| s.align_content = AlignContent::End, 76);
}

/// Lanes align their content in a minimum height that a flex row or a column of definite
/// height gives them, and not in one that they only reach themselves.
#[test]
fn lanes_align_their_content_in_the_height_a_flex_container_gives() {
    use FlexDirection::{Column, Row};
    let auto = LengthValue::Auto;
    for (direction, height, used, y) in [
        (Row, auto, 40., 20.),
        (Column, px(60.), 60., 20.),
        (Column, auto, 40., 0.),
    ] {
        let mut parent = style(Display::Flex);
        parent.flex_direction = direction;
        parent.size[1] = height;
        let mut lanes = columns(Display::GridLanes, &[20.]);
        lanes.align_content = AlignContent::Center;
        lanes.min_size[1] = px(40.);
        lanes.flex_grow = if direction == Row { 1. } else { 0. };
        let lanes = node(lanes, vec![node(style(Display::Block), vec![])]);
        assert_boxes(
            node(parent, vec![lanes]),
            &[[0., 0., 320., used], [0., 0., 320., 40.], [0., y, 20., 0.]],
        );
    }
}

/// Lanes at their maximum height align in it once a column's items have their heights.
#[test]
fn lanes_cut_by_their_maximum_height_align_in_a_column() {
    let mut column = style(Display::Flex);
    column.flex_direction = FlexDirection::Column;
    column.size[1] = px(203.);
    let mut lanes = columns(Display::GridLanes, &[72.]);
    lanes.max_size[1] = px(36.);
    lanes.align_content = AlignContent::SpaceAround;
    assert_boxes(
        node(column, vec![node(lanes, vec![text(style(Display::Block))])]),
        &[
            [0., 0., 320., 203.],
            [0., 0., 320., 36.],
            [0., -22., 72., 80.],
        ],
    );
}

/// A maximum height that a column of definite height gives lanes again is one they align in.
#[test]
fn lanes_align_their_content_in_a_maximum_height_a_column_gives() {
    for (height, used, y) in [(px(60.), 60., -30.), (LengthValue::Auto, 10., 0.)] {
        let mut parent = style(Display::Flex);
        parent.flex_direction = FlexDirection::Column;
        parent.size[1] = height;
        let mut lanes = columns(Display::GridLanes, &[20.]);
        lanes.align_content = AlignContent::End;
        lanes.max_size[1] = px(10.);
        let mut item = style(Display::Block);
        item.size[1] = px(40.);
        let lanes = node(lanes, vec![node(item, vec![])]);
        assert_boxes(
            node(parent, vec![lanes]),
            &[[0., 0., 320., used], [0., 0., 320., 10.], [0., y, 20., 40.]],
        );
    }
}

/// Row lanes without a width size their rows first, and are then as wide as their items are in
/// those rows, one after another. A percentage width counts as automatic there.
#[test]
fn row_lanes_are_as_wide_as_their_items_in_their_rows() {
    let square = |width| {
        let mut square = style(Display::Block);
        square.aspect_ratio = Some(AspectRatio::new(1., 1.));
        square.size[0] = width;
        square
    };
    let sized = |width, height| {
        let mut sized = style(Display::Block);
        sized.size = [width, height];
        sized
    };
    let auto = LengthValue::Auto;
    let half = LengthValue::Percent(0.5);
    let mut wide = square(auto);
    wide.aspect_ratio = Some(AspectRatio::new(2., 1.));
    let mut slim = sized(auto, half);
    slim.aspect_ratio = Some(AspectRatio::new(1., 2.));
    let fixed = || vec![GridTrackSize::Length(px(60.))];
    let one = || vec![GridTrackSize::Auto];
    let boxes = |rows: Vec<GridTrackSize>, items: Vec<Node>, expected: &[[f32; 4]]| {
        let mut lanes = justify(style(Display::GridLanes), AlignSelf::Start);
        lanes.grid.rows = rows;
        let mut all = vec![[0., 0., 320., expected[0][3]]];
        all.extend(expected);
        assert_boxes(node(style(Display::Grid), vec![node(lanes, items)]), &all);
    };
    boxes(
        fixed(),
        vec![node(wide, vec![]), node(sized(px(10.), auto), vec![])],
        &[
            [0., 0., 130., 60.],
            [0., 0., 120., 60.],
            [120., 0., 10., 60.],
        ],
    );
    boxes(
        fixed(),
        vec![
            node(square(half), vec![]),
            node(sized(px(100.), px(10.)), vec![]),
        ],
        &[
            [0., 0., 160., 60.],
            [0., 0., 80., 80.],
            [80., 0., 100., 10.],
        ],
    );
    boxes(
        fixed(),
        vec![node(sized(px(20.), half), vec![]), node(slim, vec![])],
        &[[0., 0., 35., 60.], [0., 0., 20., 30.], [20., 0., 15., 30.]],
    );
    boxes(
        [one(), one()].concat(),
        vec![
            node(sized(px(20.), px(30.)), vec![]),
            node(square(auto), vec![]),
            node(square(auto), vec![]),
        ],
        &[
            [0., 0., 50., 60.],
            [0., 0., 20., 30.],
            [0., 30., 30., 30.],
            [20., 0., 30., 30.],
        ],
    );
    boxes(
        one(),
        vec![node(square(LengthValue::Percent(1.)), vec![])],
        &[[0., 0., 0., 0.], [0., 0., 0., 0.]],
    );
    boxes(
        one(),
        vec![
            node(
                sized(half, auto),
                vec![node(sized(px(40.), px(10.)), vec![])],
            ),
            node(sized(px(60.), px(20.)), vec![]),
        ],
        &[
            [0., 0., 100., 20.],
            [0., 0., 50., 20.],
            [0., 0., 40., 10.],
            [50., 0., 60., 20.],
        ],
    );
}
