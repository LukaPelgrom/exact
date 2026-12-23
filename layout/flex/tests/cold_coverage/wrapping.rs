//! Wrapping columns on the cold path.

use super::*;

fn wrapping() -> BoxStyle {
    BoxStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        flex_wrap: FlexWrap::Wrap,
        ..Default::default()
    }
}

fn sized(width: f32, height: f32) -> BoxStyle {
    BoxStyle {
        display: Display::Flex,
        size: [LengthValue::Px(width), LengthValue::Px(height)],
        flex_shrink: 0.,
        ..Default::default()
    }
}

/// A 300 px page of `height`, and `levels` rows inside each other, whose minimum width makes
/// their container read their content's. The innermost holds a wrapping column of two
/// boxes, 30 px and 50 px wide and 40 px tall, and each a box that reads its height, so that
/// it is laid out again once that is definite.
fn in_rows(
    height: LengthValue,
    levels: usize,
    edit: impl Fn(&mut BoxStyle),
) -> (SimpleTree, NodeKey) {
    let page = BoxStyle {
        size: [LengthValue::Px(300.), height],
        ..container()
    };
    let (mut tree, mut parent) = flat(page, &[]);
    let root = parent;
    for _ in 0..levels {
        let row = BoxStyle {
            display: Display::Flex,
            min_size: [LengthValue::Px(1.), LengthValue::Px(0.)],
            ..Default::default()
        };
        parent = tree.insert(Some(parent), row);
        let mut capped = sized(10., 10.);
        capped.max_size[1] = LengthValue::Percent(1.);
        tree.insert(Some(parent), capped);
    }
    let mut column = BoxStyle {
        size: [LengthValue::Percent(1.), LengthValue::Auto],
        flex_shrink: 0.,
        ..wrapping()
    };
    edit(&mut column);
    let column = tree.insert(Some(parent), column);
    for width in [30., 50.] {
        tree.insert(Some(column), sized(width, 40.));
    }
    (tree, root)
}

#[test]
fn a_wrapping_column_in_rows_of_automatic_height_takes_the_fast_path() {
    // Each row stretches the next to its own content height, which breaks no line.
    for levels in 1..3 {
        let (fast, reference, took_fast) = solve(|| in_rows(LengthValue::Auto, levels, |_| {}));
        assert_eq!(shapes(&fast), shapes(&reference), "{levels} levels");
        assert!(took_fast, "{levels} levels");
    }
}

#[test]
fn a_height_that_breaks_a_wrapping_column_sets_its_width() {
    // 60 px of height holds one of the boxes, so the column's content is as wide as both.
    let heights: [(LengthValue, fn(&mut BoxStyle)); 3] = [
        (LengthValue::Px(60.), |_| {}),
        (LengthValue::Auto, |s| s.size[1] = LengthValue::Px(60.)),
        (LengthValue::Auto, |s| s.max_size[1] = LengthValue::Px(60.)),
    ];
    for (i, (page, edit)) in heights.into_iter().enumerate() {
        for levels in 0..4 {
            for width in [70., 300.] {
                let build = || {
                    let (mut tree, root) = in_rows(page, levels, edit);
                    let mut style = tree.style(root).clone();
                    style.size[0] = LengthValue::Px(width);
                    tree.set_style(root, style);
                    (tree, root)
                };
                let (fast, reference, _) = solve(build);
                let case = format!("height {i}, {levels} levels, {width} px");
                assert_eq!(shapes(&fast), shapes(&reference), "{case}");
            }
        }
    }
}

#[test]
fn a_wrapping_column_of_automatic_height_takes_the_fast_path() {
    // Nothing breaks its line: each card fits its content, then stretches to the line.
    let sized = |w: f32, h: f32| BoxStyle {
        display: Display::Flex,
        size: [LengthValue::Px(w), LengthValue::Px(h)],
        ..Default::default()
    };
    for align in [AlignItems::Stretch, AlignItems::Center, AlignItems::FlexEnd] {
        for width in [Some(150.), None] {
            let build = || {
                let page = BoxStyle {
                    flex_direction: FlexDirection::Column,
                    size: [LengthValue::Px(300.), LengthValue::Auto],
                    ..container()
                };
                let (mut tree, root) = flat(page, &[]);
                let column = BoxStyle {
                    align_items: align,
                    size: [
                        width.map_or(LengthValue::Auto, LengthValue::Px),
                        LengthValue::Auto,
                    ],
                    ..wrapping()
                };
                let column = tree.insert(Some(root), column);
                for w in [60., 90.] {
                    let card = BoxStyle {
                        display: Display::Flex,
                        ..Default::default()
                    };
                    let card = tree.insert(Some(column), card);
                    tree.insert(Some(card), sized(w, 20.));
                }
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("{align:?} width {width:?}");
            assert_eq!(shapes(&fast), shapes(&reference), "{case}");
            assert!(took_fast, "{case}");
        }
    }
}

/// A 300 px page, a row that aligns its content by `align`, and a wrapping column in it of
/// three boxes 10 px, 0 and 0 tall, the last with -3 px of margin: 7 px of content. The
/// column's zero minimum, and the row's when `row_reads` is set, let its width be asked for.
fn negative_room(align: AlignItems, row_reads: bool) -> (SimpleTree, NodeKey, NodeKey) {
    let page = BoxStyle {
        size: [LengthValue::Px(300.), LengthValue::Auto],
        ..container()
    };
    let (mut tree, root) = flat(page, &[]);
    let mut row = BoxStyle {
        display: Display::Flex,
        align_items: align,
        ..Default::default()
    };
    if row_reads {
        row.min_size = [LengthValue::Px(0.); 2];
    }
    let row = tree.insert(Some(root), row);
    let column = BoxStyle {
        flex_shrink: 0.,
        min_size: [LengthValue::Px(0.); 2],
        ..wrapping()
    };
    let column = tree.insert(Some(row), column);
    for (width, height, margin) in [(30., 10., 0.), (50., 0., 0.), (20., 0., -3.)] {
        let mut boxed = sized(width, height);
        boxed.margin[2] = LengthValue::Px(margin);
        tree.insert(Some(column), boxed);
    }
    (tree, root, row)
}

#[test]
fn a_wrapping_column_with_a_negative_margin_breaks_at_its_content_height() {
    // The first two boxes are taller than the 7 px the row stretches the column to.
    for row_reads in [false, true] {
        let (fast, reference, _) = solve(|| {
            let (tree, root, _) = negative_room(AlignItems::Stretch, row_reads);
            (tree, root)
        });
        assert_eq!(shapes(&fast), shapes(&reference), "first layout");

        let (tree, root, row) = negative_room(AlignItems::FlexStart, row_reads);
        let mut stretch = tree.style(row).clone();
        stretch.align_items = AlignItems::Stretch;
        let edited = edits::relaid_by(flex_factory, true, tree, root, &[(row, stretch)]);
        assert_eq!(edited, shapes(&reference), "edited to stretch");
    }
}

#[test]
fn a_wrapping_column_keeps_its_lines_after_an_edit_gives_it_a_negative_margin() {
    let page = BoxStyle {
        flex_direction: FlexDirection::Column,
        size: [LengthValue::Px(300.), LengthValue::Auto],
        ..container()
    };
    let (mut tree, root) = flat(page, &[]);
    let level = BoxStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.,
        ..Default::default()
    };
    let level = tree.insert(Some(root), level);
    let column = tree.insert(Some(level), wrapping());
    tree.insert(Some(column), sized(30., 16.));
    tree.insert(Some(column), sized(0., 0.));
    let last = tree.insert(Some(column), sized(0., 0.));
    let mut style = tree.style(last).clone();
    style.margin = [-3., 0., 0., 4.].map(LengthValue::Px);

    let edited = edits::relaid_by(flex_factory, true, tree, root, &[(last, style)]);
    let (_, size, offsets) = edited.iter().find(|s| s.0 == column).unwrap();
    // Chromium 159's numbers. The first box is taller than the 13 px of content.
    assert_eq!(size.height, px(13.));
    let expected =
        [(0., 0.), (0., 16.), (4., 13.)].map(|(x, y)| LayoutPoint { x: px(x), y: px(y) });
    assert_eq!(offsets[..], expected);
}
