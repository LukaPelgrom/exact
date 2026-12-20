//! Cross sizes of flex items and their descendants.
mod common;
use common::*;
use exact_layout::*;

#[test]
fn orthogonal_percentages_follow_the_viewport_through_auto_blocks() {
    use LengthValue::{Auto, Percent, Px};
    for (height, max, expected) in [
        (Auto, Auto, [300, 200]),
        (Auto, Px(500.), [250, 200]),
        (Px(160.), Auto, [80, 80]),
        (Px(0.), Auto, [0, 0]),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, sized(120., 240.));
        let frame = tree.insert(
            Some(root),
            BoxStyle {
                size: [Auto, height],
                max_size: [Auto, max],
                ..block()
            },
        );
        tree.insert(
            Some(frame),
            BoxStyle {
                display: Display::Flex,
                writing: Writing {
                    mode: WritingMode::VerticalLr,
                    ..Default::default()
                },
                size: [Percent(0.5), Px(96.)],
                ..block()
            },
        );
        let mut job = session(tree);
        for (viewport, expected_height) in [600, 400].into_iter().zip(expected) {
            let offer = ConstraintSpace::root(
                [800, viewport].map(|n| Available::Definite(px(n))),
                EnvRevision(1),
            );
            job.start(root, offer, Solver::Block).unwrap();
            let mut id = finish(&mut job, 1).root;
            for _ in 0..2 {
                id = job.arena().get(id).children.get(0).unwrap().fragment;
            }
            assert_eq!(
                job.arena().get(id).size.height,
                px(expected_height),
                "{viewport}"
            );
        }
    }
}

#[test]
fn an_empty_orthogonal_items_inline_minimum_sizes_the_flex_line() {
    use LengthValue::Px;
    for budget in [1, u32::MAX] {
        for (mode, sizing, height) in [
            (WritingMode::VerticalRl, BoxSizing::ContentBox, 18),
            (WritingMode::VerticalLr, BoxSizing::BorderBox, 14),
        ] {
            let mut tree = SimpleTree::default();
            let row = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    ..block()
                },
            );
            tree.insert(
                Some(row),
                BoxStyle {
                    writing: Writing {
                        mode,
                        ..Default::default()
                    },
                    box_sizing: sizing,
                    min_size: [Px(14.), Px(12.)],
                    padding: [Px(2.); 4],
                    margin: [Px(3.); 4],
                    ..block()
                },
            );
            let mut job = session(tree);
            job.start(row, space(125), Solver::Flex).unwrap();
            let id = finish(&mut job, budget).root;
            let line = job.arena().get(id);
            assert_eq!(line.size.height, px(height + 6), "{mode:?} {budget}");
            let child = line.children.get(0).unwrap();
            assert_eq!(job.arena().get(child.fragment).size.height, px(height));
        }
    }
}

#[test]
fn percentage_height_through_auto_blocks_uses_the_stretched_item_only_in_quirks_mode() {
    use LengthValue::{Auto, Percent, Px};
    for budget in [1, u32::MAX] {
        for (quirks, wrapper, expected) in [
            (false, Auto, 7),
            (false, Px(40.), 7),
            (true, Auto, 36),
            (true, Px(40.), 20),
        ] {
            let mut tree = SimpleTree::default();
            let row = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    ..block()
                },
            );
            let item = tree.insert(Some(row), block());
            tree.insert(Some(row), sized(30., 72.));
            let outer = tree.insert(
                Some(item),
                BoxStyle {
                    size: [Auto, wrapper],
                    ..block()
                },
            );
            let inner = tree.insert(Some(outer), block());
            tree.insert(
                Some(inner),
                BoxStyle {
                    size: [Px(20.), Percent(0.5)],
                    min_size: [Auto, Px(7.)],
                    ..block()
                },
            );
            let mut registry = registry();
            if quirks {
                registry.block = |_, kind| {
                    Ok(Box::new(
                        exact_layout_block::BlockFrame::new(kind)
                            .with_quirks_percentage_heights(true),
                    ))
                };
            }
            let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
            job.start(row, space(240), Solver::Flex).unwrap();
            let mut id = finish(&mut job, budget).root;
            for height in [
                72,
                if wrapper == Auto { expected } else { 40 },
                expected,
                expected,
            ] {
                id = job.arena().get(id).children.get(0).unwrap().fragment;
                assert_eq!(
                    job.arena().get(id).size.height,
                    px(height),
                    "{quirks} {wrapper:?}, budget {budget}"
                );
            }
        }
    }
}

/// Every item's hypothetical cross size is fit-content at its resolved main
/// size (CSS Flexbox 1 §9.4), stretched or not: a wrapping column item with a
/// 50 px basis holds two 40 px children in two columns.
#[test]
fn a_non_stretched_wrapping_item_fits_its_resolved_main_size() {
    for align in [AlignItems::Start, AlignItems::Center, AlignItems::End] {
        for (direction, wrap, flow) in [
            (Direction::Ltr, FlexWrap::Wrap, FlexDirection::Column),
            (
                Direction::Rtl,
                FlexWrap::WrapReverse,
                FlexDirection::ColumnReverse,
            ),
        ] {
            let writing = Writing {
                direction,
                ..Default::default()
            };
            let mut tree = SimpleTree::default();
            let root = tree.insert(
                None,
                BoxStyle {
                    display: Display::Flex,
                    writing,
                    flex_direction: flow,
                    flex_wrap: wrap,
                    align_items: align,
                    align_content: AlignContent::Start,
                    ..sized(300., 200.)
                },
            );
            let item = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    writing,
                    flex_direction: FlexDirection::Column,
                    flex_wrap: FlexWrap::Wrap,
                    flex_basis: LengthValue::Px(50.),
                    flex_grow: 0.,
                    flex_shrink: 0.,
                    align_content: AlignContent::Start,
                    min_size: [LengthValue::Auto, LengthValue::Px(0.)],
                    ..block()
                },
            );
            for _ in 0..2 {
                tree.insert(
                    Some(item),
                    BoxStyle {
                        flex_shrink: 0.,
                        ..sized(20., 40.)
                    },
                );
            }
            let mut constraint = space(300);
            constraint.writing = writing;
            let mut job = session(tree);
            job.start(root, constraint, Solver::Flex).unwrap();
            let id = finish(&mut job, 1).root;
            let f = job.arena().get(id);
            let placed = f.children.get(0).unwrap();
            let fragment = job.arena().get(placed.fragment);
            assert_eq!(
                (fragment.size.width, fragment.size.height),
                (px(40), px(50)),
                "{align:?} {direction:?}"
            );
            // The single line is as wide as its item, so it sits at the line's start.
            let x = if direction == Direction::Rtl { 260 } else { 0 };
            assert_eq!(placed.offset.x, px(x), "{align:?} {direction:?}");
        }
    }
}
