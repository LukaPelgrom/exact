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
