//! Percentage heights that resolve against a height an item stretched to.

use super::widths::{column, root, row, text};
use super::*;

const HALF: LengthValue = LengthValue::Percent(0.5);

fn size_of(layout: &[Shape], node: NodeKey) -> LayoutSize {
    layout.iter().find(|s| s.0 == node).unwrap().1
}

#[test]
fn a_text_with_a_percentage_minimum_reads_its_columns_stretched_height() {
    // Unresolved, the minimum is zero and the column is 48 px tall. It then stretches to
    // that height in its row, where half of it is more than the first text's one line.
    let (mut tree, root) = root();
    let line = tree.insert(Some(root), row(|_| ()));
    let both = tree.insert(Some(line), column(|_| ()));
    text(&mut tree, both, 1, |s| s.min_size[1] = HALF);
    let first = tree.children(both)[0];
    text(&mut tree, both, 5, |s| s.size[0] = LengthValue::Px(120.));
    let layout = shapes(&turn(tree, root, general_flex_factory, false));
    assert_eq!(size_of(&layout, both).height, px(48.));
    assert_eq!(size_of(&layout, first).height, px(24.));
}

#[test]
fn a_percentage_minimum_holds_when_a_sibling_gets_content() {
    // The edit shows a 10 px box beside the box whose minimum is half the column.
    let hidden = || row(|s| s.display = Display::None);
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        column(|s| s.size = [LengthValue::Px(300.), LengthValue::Px(400.)]),
    );
    let line = tree.insert(Some(root), row(|_| ()));
    let both = tree.insert(Some(line), column(|_| ()));
    let half = tree.insert(Some(both), row(|s| s.min_size[1] = HALF));
    tree.insert(Some(half), hidden());
    let sibling = tree.insert(Some(both), row(|_| ()));
    let shown = tree.insert(Some(sibling), hidden());
    tree.insert(Some(shown), row(|s| s.min_size[1] = LengthValue::Px(10.)));
    let edits = [(shown, row(|_| ()))];
    let layout = edits::relaid_by(general_flex_factory, true, tree, root, &edits);
    assert_eq!(size_of(&layout, half).height, px(5.));
}

#[test]
fn a_percentage_height_set_by_an_edit_reads_the_stretched_height() {
    // The root reads a percentage before the edit, so only the boxes between it and the
    // text get their first one.
    let (mut tree, root) = root();
    tree.insert(Some(root), row(|s| s.max_size[1] = HALF));
    let line = tree.insert(Some(root), row(|_| ()));
    text(&mut tree, line, 1, |_| ());
    let word = tree.children(line)[0];
    let mut style = tree.style(word).clone();
    style.size[1] = HALF;
    let layout = edits::relaid_by(general_flex_factory, true, tree, root, &[(word, style)]);
    assert_eq!(size_of(&layout, line).height, px(16.));
    assert_eq!(size_of(&layout, word).height, px(8.));
}

#[test]
fn a_column_item_with_a_maximum_height_takes_the_fast_path_unless_its_line_shrinks() {
    // A 120 px card at most `max` tall above a 50 px box, in a column of `height` px or
    // automatic height. A capped card's flex base size, which a shrinking line weighs, is
    // unknown.
    let maximums = [
        LengthValue::Px(80.),
        LengthValue::Px(150.),
        LengthValue::Percent(0.5),
        LengthValue::Percent(1.),
    ];
    for height in [Some(300.), Some(90.), None] {
        for max in maximums {
            for shrink in [0., 1.] {
                let build = || {
                    let column = BoxStyle {
                        flex_direction: FlexDirection::Column,
                        size: [
                            LengthValue::Px(100.),
                            height.map_or(LengthValue::Auto, LengthValue::Px),
                        ],
                        ..container()
                    };
                    let (mut tree, root) = flat(column, &[]);
                    let card = tree.insert(
                        Some(root),
                        BoxStyle {
                            display: Display::Flex,
                            min_size: [LengthValue::Px(0.); 2],
                            max_size: [LengthValue::Auto, max],
                            flex_shrink: shrink,
                            ..Default::default()
                        },
                    );
                    for parent in [card, root] {
                        let height = if parent == card { 120. } else { 50. };
                        tree.insert(
                            Some(parent),
                            BoxStyle {
                                display: Display::Flex,
                                size: [LengthValue::Px(40.), LengthValue::Px(height)],
                                flex_shrink: shrink,
                                ..Default::default()
                            },
                        );
                    }
                    (tree, root)
                };
                let (fast, reference, took_fast) = solve(build);
                let case = format!("height {height:?} max {max:?} shrink {shrink}");
                assert_eq!(shapes(&fast), shapes(&reference), "{case}");
                assert!(took_fast || (height == Some(90.) && shrink == 1.), "{case}");
            }
        }
    }
}
