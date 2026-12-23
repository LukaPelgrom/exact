//! Reversed containers and positioned boxes placed by alignment, on the cold path.

use super::*;

#[test]
fn a_reversed_container_takes_the_fast_path() {
    // Three boxes from the far edge, wrapped or not, one with an automatic margin or
    // not, and a positioned box at its static position. The container and that box scroll
    // or not: a scroll container's origin follows its direction.
    use JustifyContent as J;
    for direction in [FlexDirection::RowReverse, FlexDirection::ColumnReverse] {
        for justify in [J::FlexStart, J::Center, J::FlexEnd, J::SpaceBetween] {
            for wrap in [FlexWrap::Nowrap, FlexWrap::Wrap] {
                for auto_margin in [None, Some(0), Some(1), Some(2), Some(3)] {
                    for overflow in [Overflow::Visible, Overflow::Hidden, Overflow::Auto] {
                        let style = BoxStyle {
                            flex_direction: direction,
                            flex_wrap: wrap,
                            justify_content: justify,
                            align_items: AlignItems::FlexStart,
                            position: Position::Relative,
                            overflow: [overflow; 2],
                            size: [LengthValue::Px(100.), LengthValue::Px(90.)],
                            padding: [
                                LengthValue::Px(1.),
                                LengthValue::Px(2.),
                                LengthValue::Px(3.),
                                LengthValue::Px(4.),
                            ],
                            gap: [LengthValue::Px(5.); 2],
                            ..container()
                        };
                        let build = || {
                            let mut last = item(20.);
                            last.margin = [LengthValue::Px(6.); 4];
                            if let Some(side) = auto_margin {
                                last.margin[side] = LengthValue::Auto;
                            }
                            let mut tall = item(30.);
                            tall.size[1] = LengthValue::Px(25.);
                            let (mut tree, root) = flat(style.clone(), &[item(10.), tall, last]);
                            let placed = BoxStyle {
                                display: Display::Flex,
                                position: Position::Absolute,
                                overflow: [overflow; 2],
                                ..Default::default()
                            };
                            let placed = tree.insert(Some(root), placed);
                            tree.insert(Some(placed), item(15.));
                            (tree, root)
                        };
                        let (fast, reference, took_fast) = solve(build);
                        let case = format!(
                            "{direction:?} {justify:?} {wrap:?} {auto_margin:?} {overflow:?}"
                        );
                        assert_eq!(fast, reference, "{case}");
                        assert!(took_fast, "{case}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_self_aligned_positioned_box_takes_the_fast_path_unless_both_block_insets_place_it() {
    use AlignSelf as A;
    for align in [A::Stretch, A::Center, A::FlexEnd] {
        for direction in [FlexDirection::Row, FlexDirection::Column] {
            for (top, bottom) in [
                (None, None),
                (Some(4.), None),
                (None, Some(4.)),
                (Some(4.), Some(6.)),
            ] {
                let side = |v: Option<f32>| v.map_or(LengthValue::Auto, LengthValue::Px);
                let build = || {
                    let parent = BoxStyle {
                        flex_direction: direction,
                        position: Position::Relative,
                        size: [LengthValue::Px(100.), LengthValue::Px(80.)],
                        ..container()
                    };
                    let (mut tree, root) = flat(parent, &[item(20.)]);
                    let placed = BoxStyle {
                        display: Display::Flex,
                        position: Position::Absolute,
                        align_self: align,
                        inset: [
                            side(top),
                            LengthValue::Auto,
                            side(bottom),
                            LengthValue::Px(3.),
                        ],
                        ..Default::default()
                    };
                    let placed = tree.insert(Some(root), placed);
                    tree.insert(Some(placed), item(15.));
                    (tree, root)
                };
                let (fast, reference, took_fast) = solve(build);
                let case = format!("{align:?} {direction:?} top {top:?} bottom {bottom:?}");
                assert_eq!(shapes(&fast), shapes(&reference), "{case}");
                assert!(took_fast || (top.is_some() && bottom.is_some()), "{case}");
            }
        }
    }
}

#[test]
fn a_positioned_box_at_its_static_position_takes_the_fast_path() {
    // A 10 px box, or an unsized one, with only `left` or only `top` set, or neither, sits
    // where its flex container would place it as its sole item. An unsized box with
    // content is sized in the room its static position leaves.
    use JustifyContent as J;
    let mut cases = 0;
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for justify in [J::FlexStart, J::Center, J::FlexEnd, J::SpaceBetween] {
            for align in [AlignItems::Stretch, AlignItems::Center, AlignItems::FlexEnd] {
                for (inset, sized) in [(0, true), (1, true), (2, true), (2, false)] {
                    for (overflow, kids) in [
                        (Overflow::Visible, false),
                        (Overflow::Hidden, false),
                        (Overflow::Visible, true),
                    ] {
                        let parent = BoxStyle {
                            flex_direction: direction,
                            justify_content: justify,
                            align_items: align,
                            position: Position::Relative,
                            overflow: [overflow; 2],
                            size: [LengthValue::Px(200.), LengthValue::Px(120.)],
                            padding: [
                                LengthValue::Px(3.),
                                LengthValue::Px(5.),
                                LengthValue::Px(7.),
                                LengthValue::Px(9.),
                            ],
                            border: LayoutSides {
                                top: px(1.),
                                right: px(2.),
                                bottom: px(3.),
                                left: px(4.),
                            },
                            ..container()
                        };
                        let mut placed = BoxStyle {
                            display: Display::Flex,
                            position: Position::Absolute,
                            margin: [
                                LengthValue::Px(2.),
                                LengthValue::Px(4.),
                                LengthValue::Px(6.),
                                LengthValue::Px(8.),
                            ],
                            size: if sized {
                                [LengthValue::Px(10.); 2]
                            } else {
                                [LengthValue::Auto; 2]
                            },
                            ..Default::default()
                        };
                        if inset == 0 {
                            placed.inset[3] = LengthValue::Px(-5.);
                        } else if inset == 1 {
                            placed.inset[0] = LengthValue::Px(6.);
                        }
                        let build = || {
                            let (mut tree, root) = flat(parent.clone(), &[item(50.)]);
                            let placed = tree.insert(Some(root), placed.clone());
                            if kids {
                                tree.insert(Some(placed), item(20.));
                            }
                            (tree, root)
                        };
                        let (fast, reference, took_fast) = solve(build);
                        let case = format!(
                            "{direction:?} {justify:?} {align:?} inset {inset} sized {sized} {overflow:?} kids {kids}"
                        );
                        assert_eq!(fast, reference, "{case}");
                        assert!(took_fast, "{case}");
                        cases += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cases, 288);
}
