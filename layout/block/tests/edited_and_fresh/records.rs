//! An edit shows in a box whose record holds a part of what it was asked.
use super::*;

/// A positioned box is laid out at the width it is offered, then at the width its content
/// takes there. At the second the inner box is as wide with an automatic width as before.
#[test]
fn an_edit_shows_in_the_layout_that_only_sized_its_container() {
    let tree = block(vec![positioned(vec![positioned(vec![block(vec![
        block(vec![]),
    ])])])]);
    let wide = sized(px(200.), LengthValue::Auto);
    let edits = [Edit::Style(4, wide), Edit::Style(4, style(Display::Block))];
    assert_fresh(tree, &edits);
}

/// The first edit has the row place an earlier layout of the inner row again, and not ask
/// for the box in it.
#[test]
fn an_edit_shows_where_its_container_has_an_earlier_layout() {
    let mut margin = style(Display::Block);
    margin.margin[2] = px(-8.);
    let mut aligned = margin.clone();
    aligned.align_items = AlignItems::FlexStart;
    let tall = node(least(LengthValue::Auto, px(50.)), vec![]);
    let tree = row(vec![tall, row(vec![node(margin, vec![])])]);
    let edits = [
        Edit::Style(1, style(Display::Block)),
        Edit::Style(3, aligned),
    ];
    assert_fresh(tree, &edits);
}

/// After the first edit the inner row's answers are not all of its last run.
#[test]
fn an_edit_shows_where_its_container_answered_from_two_runs() {
    let half = BoxStyle {
        min_size: [LengthValue::Auto, LengthValue::Percent(0.5)],
        ..flex(FlexDirection::Row)
    };
    let tree = block(vec![row(vec![row(vec![
        node(sized(LengthValue::Auto, px(60.)), vec![]),
        node(half, vec![block(vec![hidden(vec![]), hidden(vec![])])]),
    ])])]);
    let mut padded = style(Display::Block);
    padded.padding[2] = px(3.);
    let edits = [Edit::Style(3, style(Display::None)), Edit::Style(6, padded)];
    assert_fresh_in(ConstraintSpace::default(), tree, &edits);
}

/// The second edit asks the box two questions. The run that answers the second does not ask
/// the unedited text again.
#[test]
fn an_edit_shows_in_a_box_that_an_earlier_edit_did_not_ask() {
    let text = |display| {
        let unshrinking = BoxStyle {
            flex_shrink: 0.,
            ..style(display)
        };
        text(unshrinking, 5)
    };
    let tree = block(vec![positioned(vec![
        hidden(vec![text(Display::Block)]),
        text(Display::None),
    ])]);
    let shrinking = BoxStyle {
        leaf_sizing: LeafSizing::BlockText,
        ..style(Display::Block)
    };
    let edits = [
        Edit::Style(2, flex(FlexDirection::Row)),
        Edit::Text(4, 6),
        Edit::Style(3, shrinking),
    ];
    assert_fresh_in(ConstraintSpace::default(), tree, &edits);
}

/// Another run of the innermost row comes between two that share a serial, and its record
/// of the block no longer holds what the first asked.
#[test]
fn an_edit_shows_in_a_box_asked_by_another_run_in_between() {
    let grows = |height| BoxStyle {
        flex_grow: 1.,
        size: [LengthValue::Auto, height],
        ..flex(FlexDirection::Row)
    };
    let mut padded = style(Display::Block);
    padded.padding[2] = px(4.);
    let inner = node(
        grows(LengthValue::Auto),
        vec![block(vec![node(padded, vec![])])],
    );
    let outer = node(grows(LengthValue::Auto), vec![hidden(vec![]), inner]);
    let tree = block(vec![block(vec![row(vec![outer])])]);
    let edits = [
        Edit::Style(5, grows(LengthValue::Percent(1.))),
        Edit::Style(7, style(Display::Block)),
    ];
    assert_fresh_in(ConstraintSpace::default(), tree, &edits);
}

/// At its content height the inner column has a line for each item, and at the row's a
/// second one. It asks its last item more questions than a record holds.
#[test]
fn an_edit_shows_in_a_box_asked_more_than_its_record_holds() {
    let mut top = flex(FlexDirection::Row);
    top.align_items = AlignItems::FlexStart;
    let columns = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        max_size: [LengthValue::Percent(0.6), LengthValue::Auto],
        ..flex(FlexDirection::Column)
    };
    let mut pushed = style(Display::Block);
    pushed.margin[2] = LengthValue::Auto;
    let tree = node(
        top,
        vec![node(
            columns,
            vec![row(vec![
                node(least(LengthValue::Auto, px(10.)), vec![]),
                node(
                    pushed,
                    vec![node(least(px(10.), LengthValue::Auto), vec![])],
                ),
            ])],
        )],
    );
    let edits = [Edit::Style(4, flex(FlexDirection::Column))];
    assert_fresh_in(ConstraintSpace::default(), tree, &edits);
}

/// The first box is stretched to 48, is as tall as its line in the turn's first layout, and is
/// stretched to 64 in the second. What it was asked for its own height still counts.
#[test]
fn an_edit_shows_after_a_turn_laid_out_twice() {
    let clip = |display, words| {
        let clip = BoxStyle {
            size: [px(60.), LengthValue::Auto],
            overflow: [Overflow::Hidden; 2],
            ..style(display)
        };
        node(clip, vec![text(style(Display::Block), words)])
    };
    let row = |inside| node(style(Display::Flex), inside);
    let first = row(vec![clip(Display::Flex, 1)]);
    assert_fresh_in(
        ConstraintSpace::default(),
        block(vec![row(vec![first, clip(Display::Block, 3)])]),
        &[
            Edit::Together(vec![Edit::Text(6, 1), Edit::Text(6, 4)]),
            Edit::Text(4, 7),
        ],
    );
}

/// In the first layout the fast path finds content widths for the outer row, then has the
/// general solver lay out the block with the table. The rows in its cells find more. None of
/// them may answer a later turn.
#[test]
fn an_edit_shows_beside_and_inside_a_table_in_a_row() {
    // Its base size is its max-content width.
    let label = |words| {
        let mut label = flex(FlexDirection::Row);
        label.min_size[0] = px(0.);
        label.flex_grow = 1.;
        node(label, vec![text(style(Display::Block), words)])
    };
    let mut table = style(Display::Table);
    table.grid.columns = vec![GridTrackSize::Auto; 2];
    let cell = || block(vec![row(vec![label(1), label(2)])]);
    let mut rest = least(px(0.), LengthValue::Auto);
    rest.flex_grow = 1.;
    rest.flex_basis = px(0.);
    let tree = block(vec![row(vec![
        label(2),
        node(rest, vec![node(table, vec![cell(), cell()])]),
        label(1),
    ])]);
    // The texts before the table, in its cells and after it.
    let [before, cells @ .., after] = [3, 9, 11, 15, 17, 19];
    assert_fresh(
        tree,
        &[
            Edit::Text(cells[0], 3),
            Edit::Text(after, 2),
            Edit::Text(before, 1),
            Edit::Undone(vec![Edit::Text(cells[1], 1), Edit::Text(after, 1)]),
            Edit::Together(vec![Edit::Text(cells[2], 2), Edit::Text(cells[3], 1)]),
            Edit::Text(cells[2], 1),
        ],
    );
}
