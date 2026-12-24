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

/// The two items share one column at automatic height. A definite zero
/// leaves each on its own line, even when padding makes the box taller.
fn balanced_column(
    direction: FlexDirection,
    wrap: FlexWrap,
    nested: bool,
    align: AlignItems,
) -> (SimpleTree, NodeKey, NodeKey, NodeKey) {
    use LengthValue::{Auto, Px};
    let mut tree = SimpleTree::default();
    let row = |width, align_items| BoxStyle {
        size: [Px(width), Auto],
        align_items,
        ..container()
    };
    let page = nested.then(|| tree.insert(None, row(300., AlignItems::Stretch)));
    let row = tree.insert(page, row(200., align));
    let mut style = BoxStyle {
        flex_direction: direction,
        flex_wrap: wrap,
        flex_grow: 1.,
        min_size: [Px(0.), Auto],
        ..wrapping()
    };
    if nested {
        style.padding[0] = Px(2.);
    }
    let column = tree.insert(Some(row), style);
    for _ in 0..2 {
        tree.insert(Some(column), sized(40., 0.));
    }
    let mut sibling = sized(0., 0.);
    sibling.flex_grow = 1.;
    tree.insert(Some(row), sibling);
    (tree, page.unwrap_or(row), row, column)
}

#[test]
fn stretching_to_zero_can_split_a_balanced_column() {
    for direction in [FlexDirection::Column, FlexDirection::ColumnReverse] {
        for wrap in [FlexWrap::Balance, FlexWrap::BalanceReverse] {
            for nested in [true, false] {
                let build = |align| balanced_column(direction, wrap, nested, align);
                let (fast, reference, _) = solve(|| {
                    let (tree, root, _, _) = build(AlignItems::Stretch);
                    (tree, root)
                });
                let (tree, root, row, column) = build(AlignItems::FlexStart);
                let mut stretch = tree.style(row).clone();
                stretch.align_items = AlignItems::Stretch;
                let edited = edits::relaid_by(flex_factory, true, tree, root, &[(row, stretch)]);
                let expected = shapes(&reference);
                // A nested row gets a definite height before sharing free space.
                // Its 80 px basis leaves 60 px for each growing item. The outermost
                // row uses a 40 px basis and shares the remaining 160 px.
                let width = if nested { 140. } else { 120. };
                let (_, size, offsets) = expected.iter().find(|s| s.0 == column).unwrap();
                assert_eq!(size.width, px(width));
                let (first, second) = if wrap.is_reverse() {
                    (width - 40., width / 2. - 40.)
                } else {
                    (0., width / 2.)
                };
                assert_eq!([offsets[0].x, offsets[1].x], [px(first), px(second)]);
                let case = format!("{direction:?} {wrap:?} nested {nested}");
                assert_eq!(shapes(&fast), expected, "cold {case}");
                assert_eq!(edited, expected, "edited {case}");
            }
        }
    }
}

fn in_column(parent: BoxStyle, column: BoxStyle, height: f32, margin: f32) -> [LayoutUnit; 3] {
    column_geometry(parent, |tree, root| {
        let key = tree.insert(Some(root), column.clone());
        tree.insert(Some(key), sized(40., height));
        let mut last = sized(40., height);
        last.margin[2] = LengthValue::Px(margin);
        tree.insert(Some(key), last);
        key
    })
}

fn column_geometry(
    parent: BoxStyle,
    insert: impl Fn(&mut SimpleTree, NodeKey) -> NodeKey,
) -> [LayoutUnit; 3] {
    let build = |align_items| {
        let (mut tree, root) = flat(
            BoxStyle {
                flex_direction: FlexDirection::Column,
                align_items,
                ..parent.clone()
            },
            &[],
        );
        let key = insert(&mut tree, root);
        (tree, root, key)
    };
    let (fast, reference, _) = solve(|| {
        let (tree, root, _) = build(parent.align_items);
        (tree, root)
    });
    let other = if parent.align_items == AlignItems::FlexStart {
        AlignItems::Stretch
    } else {
        AlignItems::FlexStart
    };
    let (tree, root, key) = build(other);
    let mut style = tree.style(root).clone();
    style.align_items = parent.align_items;
    let edited = edits::relaid_by(flex_factory, true, tree, root, &[(root, style)]);
    let expected = shapes(&reference);
    assert_eq!(shapes(&fast), expected, "cold");
    assert_eq!(edited, expected, "edited");
    let (_, size, offsets) = expected.iter().find(|s| s.0 == key).unwrap();
    [size.width, size.height, offsets[1].x]
}

#[test]
fn a_balanced_column_keeps_one_line_at_its_own_content_height() {
    use LengthValue::{Auto, Px};
    for direction in [FlexDirection::Column, FlexDirection::ColumnReverse] {
        let mut column = BoxStyle {
            flex_direction: direction,
            flex_wrap: FlexWrap::Balance,
            min_size: [Auto, Px(0.)],
            ..wrapping()
        };
        let mut parent = container();
        assert_eq!(
            in_column(parent.clone(), column.clone(), 0., 0.),
            [100., 0., 0.].map(px)
        );
        parent.max_size[1] = Px(0.);
        assert_eq!(
            in_column(parent, column.clone(), 10., 0.),
            [100., 0., 50.].map(px)
        );
        column.min_size[1] = Px(5.);
        assert_eq!(
            in_column(container(), column, 10., -20.),
            [100., 5., 0.].map(px)
        );
    }
}

#[test]
fn intrinsic_height_bounds_preserve_an_automatic_columns_measured_lines() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    use SizeKeyword::{FitContent, MaxContent, MinContent};
    let parent = BoxStyle {
        align_items: AlignItems::FlexStart,
        ..container()
    };
    for flex_wrap in [FlexWrap::Wrap, FlexWrap::Balance] {
        for (min, max, cap, width, second) in [
            (Keyword(MinContent), Auto, Auto, 40., 0.),
            (Auto, Keyword(MaxContent), Auto, 40., 0.),
            (Keyword(MinContent), Percent(0.8), Px(40.), 40., 0.),
            (Keyword(MinContent), Percent(0.8), Auto, 80., 40.),
        ] {
            let column = BoxStyle {
                flex_wrap,
                min_size: [Auto, min],
                max_size: [cap, max],
                ..wrapping()
            };
            let actual = column_geometry(parent.clone(), |tree, root| {
                let key = tree.insert(Some(root), column.clone());
                for margin in [0., 0., -20.] {
                    let mut item = sized(40., 10.);
                    item.margin[2] = Px(margin);
                    tree.insert(Some(key), item);
                }
                key
            });
            assert_eq!(
                actual,
                [width, 10., second].map(px),
                "{flex_wrap:?} {min:?} {max:?} {cap:?}"
            );
        }
    }
    let empty = BoxStyle {
        flex_wrap: FlexWrap::Balance,
        min_size: [Auto, Keyword(FitContent)],
        ..wrapping()
    };
    assert_eq!(in_column(parent, empty, 0., 0.), [40., 0., 0.].map(px));
}

#[test]
fn an_indefinite_column_refits_only_when_the_line_breaks_change_its_width() {
    use LengthValue::{Auto, Percent, Px};
    let parent = BoxStyle {
        align_items: AlignItems::FlexStart,
        ..container()
    };
    let mut column = BoxStyle {
        flex_wrap: FlexWrap::Balance,
        max_size: [Auto, Percent(0.8)],
        ..wrapping()
    };
    assert_eq!(
        in_column(parent.clone(), column.clone(), 0., 0.),
        [80., 0., 40.].map(px)
    );
    column.max_size[0] = Px(40.);
    assert_eq!(
        in_column(parent.clone(), column.clone(), 0., 0.),
        [40., 0., 0.].map(px)
    );
    column.max_size[0] = Auto;
    column.gap[1] = Percent(0.1);
    assert_eq!(in_column(parent, column, 10., 0.), [40., 20., 0.].map(px));
}

#[test]
fn a_maximum_breaks_the_column_before_its_parent_measures_the_basis() {
    use LengthValue::{Auto, Percent, Px};
    for flex_wrap in [FlexWrap::Wrap, FlexWrap::Balance] {
        let mut column = BoxStyle {
            flex_wrap,
            max_size: [Auto, Px(50.)],
            ..wrapping()
        };
        let parent = BoxStyle {
            align_items: AlignItems::FlexStart,
            ..container()
        };
        assert_eq!(
            in_column(parent, column.clone(), 30., 0.),
            [80., 30., 40.].map(px)
        );
        // The parent applies a percentage maximum after measuring the basis.
        let mut fixed = container();
        fixed.size[1] = Px(60.);
        column.max_size[1] = Percent(0.8);
        assert_eq!(in_column(fixed, column, 30., 0.), [100., 48., 50.].map(px));
    }
}

#[test]
fn only_an_independent_maximum_breaks_lines_for_the_automatic_minimum() {
    use LengthValue::{Auto, Calc, Percent, Px};
    let parent = BoxStyle {
        align_items: AlignItems::FlexStart,
        size: [Px(100.); 2],
        ..container()
    };
    for flex_wrap in [FlexWrap::Wrap, FlexWrap::Balance] {
        for (maximum, height) in [(Some(Px(40.)), 25.), (Some(Percent(0.4)), 40.), (None, 40.)] {
            let actual = column_geometry(parent.clone(), |tree, root| {
                let limit = maximum.unwrap_or_else(|| {
                    Calc(tree.calc.insert(CalcExpression {
                        px: 20.,
                        fraction: 0.2,
                        ..Default::default()
                    }))
                });
                let column = BoxStyle {
                    flex_wrap,
                    size: [Auto, Px(60.)],
                    max_size: [Auto, limit],
                    ..wrapping()
                };
                let key = tree.insert(Some(root), column);
                for _ in 0..3 {
                    tree.insert(Some(key), sized(20., 25.));
                }
                tree.insert(Some(root), sized(20., 100.));
                key
            });
            assert_eq!(
                actual,
                [60., height, 20.].map(px),
                "{flex_wrap:?} {maximum:?}"
            );
        }
    }
}

#[test]
fn a_ratio_limits_column_lines_while_a_percentage_height_is_indefinite() {
    use LengthValue::{Auto, Percent, Px};
    let parent = BoxStyle {
        align_items: AlignItems::FlexStart,
        size: [Px(100.); 2],
        ..container()
    };
    for flex_wrap in [FlexWrap::Wrap, FlexWrap::Balance] {
        for (height, width, max, expected) in [
            (Px(55.), Px(60.), Auto, [60., 45., 0.]),
            (Percent(0.55), Px(60.), Auto, [60., 30., 0.]),
            (Percent(0.55), Auto, Auto, [30., 15., 20.]),
            (Percent(0.55), Auto, Percent(0.4), [30., 15., 20.]),
        ] {
            let actual = column_geometry(parent.clone(), |tree, root| {
                let column = BoxStyle {
                    flex_wrap,
                    size: [width, height],
                    max_size: [Auto, max],
                    aspect_ratio: Some(AspectRatio::new(2., 1.)),
                    ..wrapping()
                };
                let key = tree.insert(Some(root), column);
                for _ in 0..3 {
                    tree.insert(Some(key), sized(20., 15.));
                }
                tree.insert(Some(root), sized(20., 95.));
                key
            });
            assert_eq!(
                actual,
                expected.map(px),
                "{flex_wrap:?} {height:?} {width:?} {max:?}"
            );
        }
    }
}

#[test]
fn a_column_gap_can_break_the_line_once_the_height_is_definite() {
    let mut parent = container();
    parent.size[1] = LengthValue::Px(60.);
    let mut column = wrapping();
    column.gap[1] = LengthValue::Percent(0.1);
    assert_eq!(in_column(parent, column, 10., 0.), [100., 20., 50.].map(px));
}

#[test]
fn a_content_basis_measures_wrapped_lines_at_the_preferred_height() {
    use LengthValue::{Auto, Keyword, Percent, Px};
    let parent = BoxStyle {
        align_items: AlignItems::FlexStart,
        ..container()
    };
    let mut column = BoxStyle {
        flex_wrap: FlexWrap::Balance,
        size: [Auto, Px(0.)],
        flex_basis: Keyword(SizeKeyword::Content),
        min_size: [Auto, Px(0.)],
        ..wrapping()
    };
    assert_eq!(
        in_column(parent, column.clone(), 10., 0.),
        [80., 10., 40.].map(px)
    );
    // Without a percentage basis, 0% uses the content too. A 40 px
    // preference fits one column but the items contribute only 20 px.
    column.size[1] = Px(40.);
    column.flex_basis = Percent(0.);
    assert_eq!(
        in_column(container(), column.clone(), 10., 0.),
        [100., 20., 0.].map(px)
    );
    // The preferred height fits both empty items. At the assigned
    // height of zero, balancing gives each item its own line.
    assert_eq!(
        in_column(container(), column.clone(), 0., 0.),
        [100., 0., 50.].map(px)
    );
    column.flex_wrap = FlexWrap::Wrap;
    assert_eq!(
        in_column(container(), column, 30., 0.),
        [100., 30., 50.].map(px)
    );
}

#[test]
fn an_item_uses_its_fitted_parents_width_for_a_calculated_minimum() {
    use LengthValue::{Auto, Calc, Px};
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for wrap in [FlexWrap::Nowrap, FlexWrap::Wrap, FlexWrap::Balance] {
            let build = || {
                let (mut tree, root) = flat(container(), &[]);
                let parent = tree.insert(
                    Some(root),
                    BoxStyle {
                        flex_wrap: wrap,
                        flex_direction: direction,
                        size: [Auto; 2],
                        ..container()
                    },
                );
                let minimum = tree.calc.insert(CalcExpression {
                    px: 20.,
                    fraction: 0.5,
                    ..Default::default()
                });
                let child = BoxStyle {
                    min_size: [Calc(minimum), Auto],
                    size: [Px(5.), Px(10.)],
                    ..container()
                };
                let item = tree.insert(Some(parent), child);
                (tree, root, parent, item)
            };
            let (tree, root, parent, item) = build();
            let expected = shapes(&turn(tree, root, general_flex_factory, false));
            for (node, width) in [(parent, 20.), (item, 30.)] {
                let (_, size, _) = expected.iter().find(|s| s.0 == node).unwrap();
                assert_eq!(size.width, px(width), "{direction:?} {wrap:?}");
            }
            for whole in [true, false] {
                let (tree, root, _, _) = build();
                let fresh = turn(tree, root, flex_factory, whole);
                assert_eq!(
                    shapes(&fresh),
                    expected,
                    "{direction:?} {wrap:?} whole {whole}"
                );
                let (mut tree, root, _, item) = build();
                let style = tree.style(item).clone();
                let mut before = style.clone();
                before.min_size[0] = Auto;
                tree.set_style(item, before);
                let edited = edits::relaid_by(flex_factory, whole, tree, root, &[(item, style)]);
                assert_eq!(edited, expected, "{direction:?} {wrap:?} whole {whole}");
            }
        }
    }
}

#[test]
fn a_flex_box_keeps_the_fixed_part_of_a_cyclic_block_minimum() {
    use FlexDirection::{Column, Row};
    use FlexWrap::{Balance, Nowrap, Wrap};
    use LengthValue::{Auto, Calc, Px};
    for (flex_direction, flex_wrap) in [
        (Row, Balance),
        (Row, Wrap),
        (Row, Nowrap),
        (Column, Balance),
        (Column, Wrap),
        (Column, Nowrap),
    ] {
        for (nested, empty, minimum, maximum) in [
            (false, false, 50., Auto),
            (true, true, 5., Px(2.)),
            (true, false, 50., Auto),
        ] {
            let build = || {
                let mut tree = SimpleTree::default();
                let calc = tree.calc.insert(CalcExpression {
                    px: f64::from(minimum),
                    fraction: 0.2,
                    ..Default::default()
                });
                let parent = BoxStyle {
                    flex_direction: FlexDirection::Column,
                    ..container()
                };
                let page = nested.then(|| tree.insert(None, parent));
                let style = BoxStyle {
                    min_size: [Auto, Calc(calc)],
                    max_size: [Auto, maximum],
                    flex_basis: if nested && !empty { Px(0.) } else { Auto },
                    flex_direction,
                    flex_wrap,
                    ..container()
                };
                let node = tree.insert(page, style);
                if !empty {
                    tree.insert(Some(node), sized(40., 10.));
                }
                (tree, page.unwrap_or(node), node)
            };
            let (tree, root, _) = build();
            let expected = shapes(&turn(tree, root, general_flex_factory, false));
            let case = format!("{flex_direction:?} {flex_wrap:?} nested {nested} empty {empty}");
            for whole in [true, false] {
                let (tree, root, _) = build();
                let fast = turn(tree, root, flex_factory, whole);
                assert_eq!(shapes(&fast), expected, "whole {whole} {case}");
            }
            let (mut tree, root, node) = build();
            let style = tree.style(node).clone();
            let mut before = style.clone();
            before.min_size[1] = Auto;
            tree.set_style(node, before);
            let edited = edits::relaid_by(flex_factory, true, tree, root, &[(node, style)]);
            let (_, size, _) = expected.iter().find(|s| s.0 == node).unwrap();
            assert_eq!(size.height, px(minimum), "{case}");
            assert_eq!(edited, expected, "edited {case}");
        }
    }
}

#[test]
fn the_automatic_minimum_breaks_columns_at_the_height_from_the_ratio() {
    use LengthValue::{Auto, Percent, Px};
    let parent = BoxStyle {
        align_items: AlignItems::FlexStart,
        ..container()
    };
    for (flex_wrap, ratio, expected) in [
        (FlexWrap::Nowrap, 2., [80., 40., 0.]),
        (FlexWrap::Wrap, 2., [40., 20., 40.]),
        (FlexWrap::Balance, 2., [40., 20., 40.]),
        (FlexWrap::Balance, 1., [40., 40., 0.]),
        (FlexWrap::Balance, 4., [80., 20., 40.]),
    ] {
        let column = BoxStyle {
            aspect_ratio: Some(AspectRatio::new(ratio, 1.)),
            flex_wrap,
            ..wrapping()
        };
        let actual = in_column(parent.clone(), column.clone(), 20., 0.);
        assert_eq!(actual, expected.map(px), "{flex_wrap:?} {ratio}");
        if flex_wrap != FlexWrap::Nowrap {
            let capped = BoxStyle {
                max_size: [Auto, Px(25.)],
                ..parent.clone()
            };
            let cyclic = BoxStyle {
                max_size: [Auto, Percent(0.8)],
                ..column
            };
            assert_eq!(in_column(capped, cyclic, 20., 0.), actual);
        }
    }
}

#[test]
fn a_wrapped_columns_fitted_width_can_raise_its_automatic_minimum() {
    use LengthValue::{Auto, Keyword, Px};
    let parent = BoxStyle {
        size: [Px(140.), Px(10.)],
        align_items: AlignItems::FlexStart,
        ..container()
    };
    for flex_wrap in [FlexWrap::Wrap, FlexWrap::Balance] {
        for (width, height, expected) in [
            (Auto, 25., [80., 40., 40.]),
            (Auto, 15., [60., 30., 0.]),
            (Px(40.), 25., [40., 25., 40.]),
            (Keyword(SizeKeyword::MinContent), 25., [50., 25., 40.]),
            (Keyword(SizeKeyword::MaxContent), 25., [80., 40., 40.]),
        ] {
            let column = BoxStyle {
                flex_wrap,
                flex_basis: Px(0.),
                size: [width, Px(40.)],
                aspect_ratio: Some(AspectRatio::new(2., 1.)),
                ..wrapping()
            };
            let actual = in_column(parent.clone(), column, height, 0.);
            assert_eq!(actual, expected.map(px), "{flex_wrap:?} {width:?} {height}");
        }
        let capped = BoxStyle {
            flex_wrap,
            flex_basis: Px(0.),
            max_size: [Auto, Px(50.)],
            aspect_ratio: Some(AspectRatio::new(2., 1.)),
            ..wrapping()
        };
        assert_eq!(
            in_column(parent.clone(), capped, 30., 0.),
            [80., 40., 40.].map(px)
        );
    }
}
