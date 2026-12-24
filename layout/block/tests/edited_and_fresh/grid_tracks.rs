//! The rows and columns of a grid share its free space again when the content of one changes.
use super::*;

/// Two columns, whose rows share what a height of 60 leaves.
fn root(s: BoxStyle, heights: &[f32]) -> Node {
    let item = |&height| {
        let content = node(sized(LengthValue::Auto, px(height)), vec![]);
        node(style(Display::Block), vec![content])
    };
    node(s, heights.iter().map(item).collect())
}

/// The new content is as tall as its row was, which had grown to that by its share.
#[test]
fn content_as_tall_as_its_stretched_row_takes_from_the_other_rows() {
    let base = grid(Display::Grid, 2);
    let tall = BoxStyle {
        size: [LengthValue::Auto, px(60.)],
        ..base.clone()
    };
    let least = BoxStyle {
        min_size: [LengthValue::Auto, px(60.)],
        ..base
    };
    let mut dense = tall.clone();
    dense.grid_container.auto_flow.packing = GridPacking::Dense;
    // The rows are 26 and 34, then 32 and 28.
    for s in [tall.clone(), least, dense] {
        let root = root(s, &[10., 14., 22., 0.]);
        assert_fresh(root, &[Edit::Style(4, sized(LengthValue::Auto, px(26.)))]);
    }
    // The row in the middle is as tall as its content, and takes no share. The others are 21 and
    // 29, then 24.5 and 25.5.
    let mut fixed = tall;
    fixed.grid.rows = vec![
        GridTrackSize::Auto,
        GridTrackSize::Length(px(10.)),
        GridTrackSize::Auto,
    ];
    let root = root(fixed, &[10., 14., 10., 10., 22., 0.]);
    assert_fresh(root, &[Edit::Style(4, sized(LengthValue::Auto, px(21.)))]);
}

/// The new content is as wide as its column was, which had grown to that by its share. The columns
/// are 120 and 200, then 160 each, as in Chromium and Firefox.
#[test]
fn content_as_wide_as_its_stretched_column_takes_from_the_other_columns() {
    let mut s = style(Display::Grid);
    s.grid.columns = vec![GridTrackSize::Auto; 2];
    s.grid.rows = vec![GridTrackSize::Length(px(16.)); 2];
    let items = [1, 2, 1, 3].map(|words| text(style(Display::Block), words));
    assert_fresh(node(s, items.into()), &[Edit::Text(3, 3)]);
}
