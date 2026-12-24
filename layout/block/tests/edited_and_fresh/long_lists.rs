use super::*;

/// The list is as tall as its rows, in a box that scrolls them from the bottom.
fn list_in_a_port(rows: usize) -> Node {
    let row = || {
        let mut line = flex(FlexDirection::Row);
        line.align_items = AlignItems::FlexStart;
        let growing = BoxStyle {
            flex_grow: 1.,
            flex_basis: LengthValue::Percent(0.),
            min_size: [px(0.), LengthValue::Auto],
            ..flex(FlexDirection::Row)
        };
        node(
            line,
            vec![node(growing, vec![text(style(Display::Block), 9)])],
        )
    };
    let list = node(
        flex(FlexDirection::Column),
        (0..rows).map(|_| row()).collect(),
    );
    let page = BoxStyle {
        flex_shrink: 0.,
        min_size: [LengthValue::Auto, LengthValue::Percent(1.)],
        ..flex(FlexDirection::Column)
    };
    let port = BoxStyle {
        flex_grow: 1.,
        flex_basis: LengthValue::Percent(0.),
        min_size: [LengthValue::Auto, px(0.)],
        overflow: [Overflow::Auto; 2],
        ..flex(FlexDirection::ColumnReverse)
    };
    let root = BoxStyle {
        size: [px(300.), px(400.)],
        ..flex(FlexDirection::Column)
    };
    node(root, vec![node(port, vec![node(page, vec![list])])])
}

/// A row that grows has the list measured, then laid out. The records of the other rows
/// still make each a boundary.
#[test]
fn a_contained_edit_after_one_that_grew_a_row_costs_the_same_in_a_longer_list() {
    let words = |row: usize, words| Edit::Text(6 + 3 * row, words);
    let edits = [
        words(1, 60),
        words(2, 60),
        words(3, 8),
        words(4, 60),
        words(5, 8),
        words(6, 8),
    ];
    let contained = |rows| {
        let work = assert_fresh(list_in_a_port(rows), &edits);
        work.map(|charges| [charges[3], charges[5], charges[6]])
    };
    assert_eq!(contained(10), contained(60));
}

/// The list holds a boundary that was laid out since, and a row grows. Only that row is laid
/// out again.
#[test]
fn a_row_that_grows_after_a_contained_edit_does_not_lay_out_the_others() {
    let words = |row: usize, words| Edit::Text(6 + 3 * row, words);
    let edits = [
        words(1, 60),
        words(2, 60),
        words(3, 60),
        words(4, 8),
        words(5, 60),
    ];
    let [work, _] = assert_fresh(list_in_a_port(60), &edits);
    assert!(work[5] * 4 < work[1], "{work:?}");
}

/// The absolute child keeps its place, as in a fresh layout, when an item before it grows.
#[test]
fn an_absolute_child_at_the_end_of_a_long_list_does_not_move_with_the_items() {
    let wrapping = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        ..flex(FlexDirection::Row)
    };
    let lists = [
        flex(FlexDirection::Column),
        wrapping,
        style(Display::Block),
        grid(Display::Grid, 1),
        grid(Display::GridLanes, 1),
    ];
    for list in lists {
        let list = BoxStyle {
            position: Position::Relative,
            ..list
        };
        let badge = BoxStyle {
            position: Position::Absolute,
            inset: [px(7.), LengthValue::Auto, LengthValue::Auto, px(3.)],
            ..sized(px(10.), px(10.))
        };
        let content = |height| sized(LengthValue::Auto, px(height));
        let item = || {
            node(
                sized(px(40.), LengthValue::Auto),
                vec![node(content(10.), vec![])],
            )
        };
        let mut children: Vec<_> = (0..15).map(|_| item()).collect();
        children.push(node(badge, vec![]));
        assert_fresh(node(list, children), &[Edit::Style(2, content(30.))]);
    }
}

/// An item of a width around a box of a height.
fn item(width: f32, height: f32) -> Node {
    node(
        sized(px(width), LengthValue::Auto),
        vec![node(sized(LengthValue::Auto, px(height)), vec![])],
    )
}

/// These items, then others of 20 by 10 to 16 in all.
fn wrapping_row(mut items: Vec<Node>) -> Node {
    let row = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        ..flex(FlexDirection::Row)
    };
    while items.len() < 16 {
        items.push(item(20., 10.));
    }
    node(row, items)
}

/// The item grew to 20, and is 10 wide without that, as in Chromium and Firefox.
#[test]
fn an_item_of_a_long_wrapping_row_that_no_longer_grows_gets_its_own_width() {
    let mut grown = item(10., 10.);
    let narrow = grown.0.clone();
    grown.0.flex_grow = 1.;
    assert_fresh(wrapping_row(vec![grown]), &[Edit::Style(1, narrow)]);
}

/// The item is 40 wide, as its content, then 30, as its basis, as in Chromium and Firefox.
#[test]
fn an_item_of_a_long_wrapping_row_returns_to_its_basis_when_its_content_gets_narrower() {
    let mut first = item(0., 0.);
    (first.0.size[0], first.0.flex_basis) = (LengthValue::Auto, px(30.));
    first.2[0].0 = sized(px(40.), px(10.));
    assert_fresh(
        wrapping_row(vec![first]),
        &[Edit::Style(2, sized(px(20.), px(10.)))],
    );
}

/// All items get 30 tall, as in Chromium and Firefox. The item without a width starts where the
/// next one does.
#[test]
fn an_item_without_a_width_is_on_the_line_of_the_items_around_it() {
    let items = vec![item(20., 10.), item(0., 10.), item(20., 10.)];
    assert_fresh(
        wrapping_row(items),
        &[Edit::Style(6, sized(LengthValue::Auto, px(30.)))],
    );
}

/// The line gets as tall as the content, 40, and the percentage is 20 of it, as in Chromium and
/// Firefox.
#[test]
fn a_percentage_reads_the_height_of_an_item_that_gives_its_line_one() {
    let mut first = item(20., 0.);
    let half = sized(LengthValue::Auto, LengthValue::Percent(0.5));
    let content = |height| sized(LengthValue::Auto, px(height));
    first.2 = vec![node(half, vec![node(content(10.), vec![])])];
    assert_fresh(wrapping_row(vec![first]), &[Edit::Style(3, content(40.))]);
}

/// The second item moves from 5 to -5, as in Chromium and Firefox, above the top of the list.
#[test]
fn an_item_that_moves_above_a_long_list_overflows_it() {
    let row = |s| node(s, vec![node(sized(LengthValue::Auto, px(20.)), vec![])]);
    let block = || style(Display::Block);
    let mut raised = block();
    raised.margin[0] = px(-15.);
    let items = [block(), raised].into_iter();
    let items = items.chain((0..14).map(|_| block())).map(row).collect();
    // The first edit records the layout that the second one can keep.
    let height = |at, height| Edit::Style(at, sized(LengthValue::Auto, px(height)));
    assert_fresh(
        node(flex(FlexDirection::Column), items),
        &[height(2, 21.), height(2, 10.)],
    );
}

/// A box that holds this many words, one on a line where it is 40 wide, and `below` them.
fn words(s: BoxStyle, words: i32, below: Vec<Node>) -> Node {
    let first = text(style(Display::Block), words);
    node(s, core::iter::once(first).chain(below).collect())
}

/// Twenty items beside a text. The text of item `i` is box `3 + 2 * i`.
fn in_a_column(column: BoxStyle, align: AlignItems, item: impl Fn(usize) -> Node) -> Node {
    let row = BoxStyle {
        align_items: align,
        ..flex(FlexDirection::Row)
    };
    let column = node(column, (0..20).map(item).collect());
    node(row, vec![column, text(style(Display::Block), 1)])
}

fn narrow() -> BoxStyle {
    BoxStyle {
        flex_shrink: 0.,
        ..sized(px(40.), LengthValue::Auto)
    }
}

/// A line holds six items of four words.
fn column(flex_wrap: FlexWrap) -> BoxStyle {
    BoxStyle {
        flex_wrap,
        flex_shrink: 0.,
        size: [px(200.), px(400.)],
        ..flex(FlexDirection::Column)
    }
}

#[test]
fn one_item_of_a_long_column_of_given_height_is_laid_out_alone() {
    for wrap in [FlexWrap::Nowrap, FlexWrap::Wrap] {
        for align in [AlignItems::Baseline, AlignItems::LastBaseline] {
            for at in [0, 7, 19] {
                // No item changes its line.
                let edits = [5, 3, 4].map(|n| Edit::Text(3 + 2 * at, n));
                let list = in_a_column(column(wrap), align, |_| words(narrow(), 4, vec![]));
                let [work, _] = assert_fresh(list, &edits);
                assert!(work[1..].iter().all(|w| w * 3 < work[0]), "{at} {work:?}");
            }
        }
    }
}

#[test]
fn an_edit_in_a_long_column_moves_every_item_it_makes_room_for() {
    // Item 6, alone or like all others, has this style. The item `at` has `from` words, as they
    // all do, and then each number of `to`.
    let change = |column: &BoxStyle, s: BoxStyle, at: usize, from: i32, to: &[i32]| {
        let edits: Vec<_> = to.iter().map(|&n| Edit::Text(3 + 2 * at, n)).collect();
        for other in [narrow(), s.clone()] {
            let items = |i| words(if i == 6 { &s } else { &other }.clone(), from, vec![]);
            assert_fresh(
                in_a_column(column.clone(), AlignItems::Stretch, items),
                &edits,
            );
        }
    };
    let [straight, wrapping] = [FlexWrap::Nowrap, FlexWrap::Wrap].map(column);
    // An item leaves its line and comes back, and the first of a line joins the one before.
    change(&wrapping, narrow(), 2, 4, &[6, 4, 1, 4]);
    change(&wrapping, narrow(), 6, 4, &[1, 4, 30, 4]);
    change(&column(FlexWrap::WrapReverse), narrow(), 2, 4, &[5, 3]);
    // With five gaps, six items fill the height exactly once item 2 has three words.
    let mut spaced = wrapping.clone();
    spaced.gap[1] = px(6.4);
    change(&spaced, narrow(), 2, 4, &[3]);
    // The lines of a row share its height.
    let row = BoxStyle {
        flex_direction: FlexDirection::Row,
        ..wrapping.clone()
    };
    change(&row, narrow(), 2, 4, &[6, 1]);
    // It joins that line too where it is drawn further down.
    let lowered = BoxStyle {
        position: Position::Relative,
        inset: [
            px(500.),
            LengthValue::Auto,
            LengthValue::Auto,
            LengthValue::Auto,
        ],
        ..narrow()
    };
    change(&wrapping, lowered, 2, 4, &[1]);
    // The items share what is left or missing.
    for (flex_grow, flex_shrink) in [(1., 0.), (0., 1.)] {
        let s = BoxStyle {
            flex_grow,
            flex_shrink,
            min_size: [LengthValue::Auto, px(0.)],
            ..narrow()
        };
        change(&straight, s.clone(), 2, 4, &[6, 1, 40]);
        change(&wrapping, s, 2, 4, &[5, 3, 40]);
    }
    let centered = BoxStyle {
        justify_content: JustifyContent::Center,
        ..straight.clone()
    };
    change(&centered, narrow(), 2, 4, &[6, 1]);
    let mut pushed = narrow();
    pushed.margin[0] = LengthValue::Auto;
    change(&straight, pushed, 2, 1, &[2, 1]);
    // The content of its items sets the width of a line.
    let mut fitted = sized(LengthValue::Auto, LengthValue::Auto);
    fitted.padding[0] = px(20.);
    change(&wrapping, fitted, 2, 1, &[2, 3, 1]);

    // A box in the item is half as high as the item turns out.
    let half = || node(sized(px(10.), LengthValue::Percent(0.5)), vec![]);
    let items = |_| words(narrow(), 4, vec![half()]);
    let list = in_a_column(straight, AlignItems::Stretch, items);
    assert_fresh(list, &[Edit::Text(3, 6)]);
    // An item without a height begins no line.
    let mut free = wrapping;
    free.size[1] = LengthValue::Auto;
    let items = |i| words(narrow(), if i == 5 { 0 } else { 4 }, vec![]);
    let list = in_a_column(free, AlignItems::FlexStart, items);
    assert_fresh(list, &[Edit::Text(7, 6)]);
}

/// The first edit in an item keeps its size, so the list is not laid out for it. The next one
/// moves another item by its inset, and the list has both to see to.
#[test]
fn an_item_with_a_new_inset_moves_though_another_is_laid_out() {
    let wrapping = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        ..flex(FlexDirection::Row)
    };
    let lists = [
        flex(FlexDirection::Column),
        column(FlexWrap::Nowrap),
        column(FlexWrap::Wrap),
        wrapping,
        style(Display::Block),
        grid(Display::Grid, 1),
        grid(Display::GridLanes, 1),
    ];
    let own = BoxStyle {
        flex_shrink: 0.,
        ..sized(px(40.), LengthValue::Auto)
    };
    let relative = |top| BoxStyle {
        position: Position::Relative,
        inset: [px(top), LengthValue::Auto, LengthValue::Auto, px(0.)],
        ..own.clone()
    };
    for list in lists {
        for moved in [3, 15] {
            let item = |i| {
                let inside = node(sized(px(3.), px(3.)), vec![]);
                let held = node(sized(LengthValue::Auto, px(10.)), vec![inside]);
                let own = if i == moved {
                    relative(0.)
                } else {
                    own.clone()
                };
                node(own, vec![held])
            };
            let above = flex(FlexDirection::Column);
            let root = node(
                above.clone(),
                vec![node(list.clone(), (0..16).map(item).collect())],
            );
            let padded = BoxStyle {
                padding: [px(1.); 4],
                ..above
            };
            // Item i is box 2 + 3 i.
            let edits = [
                Edit::Style(0, padded),
                Edit::Style(2 + 3 * 5 + 2, sized(px(4.), px(4.))),
                Edit::Style(2 + 3 * moved, relative(-4.)),
            ];
            assert_fresh(root, &edits);
        }
    }
}

/// A relative inset moves a box and not the baseline of its list. In Chromium, beside a box of
/// 40, the list stands at 27 by its first baseline, and by its last at 171 of the row's 200.
#[test]
fn a_moved_line_at_either_end_of_a_long_block_leaves_its_baseline() {
    let line = |inset| {
        let s = BoxStyle {
            position: Position::Relative,
            inset,
            ..flex(FlexDirection::Row)
        };
        node(s, vec![node(sized(px(10.), px(12.)), vec![])])
    };
    let auto = LengthValue::Auto;
    let up = [auto, auto, px(3.), auto];
    let share = [LengthValue::Percent(0.1), auto, auto, auto];
    for (align, at) in [(AlignItems::Baseline, 1), (AlignItems::LastBaseline, 14)] {
        for inset in [[px(2.), auto, auto, auto], up, share] {
            let row = BoxStyle {
                align_items: align,
                size: [auto, px(200.)],
                ..flex(FlexDirection::Row)
            };
            let empty = || node(sized(auto, px(1.)), vec![]);
            let mut items: Vec<_> = (0..17).map(|_| empty()).collect();
            items.insert(at, line(inset));
            let list = node(sized(px(100.), auto), items);
            let beside = node(sized(px(5.), px(40.)), vec![]);
            let grown = sized(auto, px(4.));
            assert_fresh(
                node(row, vec![list, beside]),
                &[Edit::Style(12, grown.clone()), Edit::Style(13, grown)],
            );
        }
    }
}

/// An item that moves takes its own width and margins to its new place.
#[test]
fn an_item_that_moves_in_a_long_column_keeps_its_own_size() {
    let content = || vec![node(sized(LengthValue::Auto, px(10.)), vec![])];
    let mut wide = style(Display::Block);
    wide.margin[2] = px(4.);
    for height in [LengthValue::Auto, px(900.)] {
        let list = BoxStyle {
            size: [LengthValue::Auto, height],
            ..flex(FlexDirection::Column)
        };
        let mut children = vec![
            node(wide.clone(), content()),
            node(sized(px(40.), LengthValue::Auto), content()),
        ];
        children.extend((0..16).map(|_| node(style(Display::Block), content())));
        let root = node(style(Display::Block), vec![node(list, children)]);
        assert_fresh(root, &[Edit::Move(4, 1, 0), Edit::Move(2, 1, 2)]);
    }
}

/// The last item of the list takes the place of a positioned one that moves into another item.
#[test]
fn a_positioned_box_that_moves_into_an_item_is_still_laid_out() {
    let list = BoxStyle {
        position: Position::Relative,
        ..style(Display::Block)
    };
    let positioned = BoxStyle {
        position: Position::Absolute,
        ..style(Display::Block)
    };
    let mut children: Vec<_> = (0..15)
        .map(|_| node(style(Display::Block), vec![]))
        .collect();
    children.insert(7, node(positioned, vec![]));
    children[15] = node(sized(LengthValue::Auto, px(16.)), vec![]);
    let root = node(flex(FlexDirection::Column), vec![node(list, children)]);
    let added = Edit::Add(1, sized(LengthValue::Auto, px(16.)));
    let edits = [Edit::Move(9, 4, 0), added];
    assert_fresh(root, &edits);
}

/// Content that overflows an item shows below the list once the last item leaves it.
#[test]
fn an_item_overflows_a_long_list_that_ends_earlier_after_an_edit() {
    let line = |words| text(style(Display::Block), words);
    let mut children: Vec<_> = (0..16)
        .map(|_| node(style(Display::Block), vec![line(1)]))
        .collect();
    children.push(node(sized(LengthValue::Auto, px(0.)), vec![line(1)]));
    children.push(line(1));
    let root = node(
        flex(FlexDirection::Column),
        vec![node(style(Display::Block), children)],
    );
    let edits = [
        Edit::Text(3, 9),
        Edit::Style(4, sized(px(320.), LengthValue::Auto)),
        Edit::Move(36, 0, 1),
    ];
    assert_fresh(root, &edits);
}
