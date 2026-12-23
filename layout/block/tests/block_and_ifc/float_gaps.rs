use super::*;

#[test]
fn a_centered_block_uses_the_first_bounded_gap_that_still_fits() {
    for (first, short, later, last, expected) in [
        (20., 10., 20., 170., 95),
        (20., 10., 20., 10., 105),
        (100., 40., 20., 170., 145),
        (100., 40., 50., 170., 120),
        (100., 40., 100., 170., 145),
    ] {
        for height in [0., 10.] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = centered_root(&mut tree);
                tree.insert(Some(root), float(first, 50., FloatSide::Left));
                tree.insert(Some(root), float(short, height, FloatSide::Right));
                for (width, side) in [(later, FloatSide::Right), (last, FloatSide::Left)] {
                    let mut next = float(width, 50., side);
                    next.clear = ClearSide::Both;
                    tree.insert(Some(root), next);
                }
                let mut item = sized(10., 10.);
                item.display = Display::FlowRoot;
                item.margin[0] = LengthValue::Px(height + 1.);
                tree.insert(Some(root), item);
                let mut job = aligned_job(tree);
                let id = run(&mut job, root, 200, budget).root;
                let (at, _) = child(&job, id, 4);
                assert_eq!([at.x, at.y], [px(expected), px(height as i32 + 1)]);
            }
        }
    }
}

#[test]
fn clearing_a_float_can_change_the_gap_without_moving_the_float() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = centered_root(&mut tree);
        tree.insert(Some(root), float(170., 10., FloatSide::Left));
        let wrapper = tree.insert(Some(root), block());
        let next = tree.insert(Some(wrapper), float(40., 10., FloatSide::Left));
        for (side, width, height) in [
            (FloatSide::Right, 90., 50.),
            (FloatSide::Left, 90., 30.),
            (FloatSide::Right, 120., 30.),
        ] {
            let mut other = float(width, height, side);
            other.clear = ClearSide::Both;
            tree.insert(Some(root), other);
        }
        let mut item = sized(10., 10.);
        item.display = Display::FlowRoot;
        item.margin[0] = LengthValue::Px(21.);
        tree.insert(Some(root), item);
        let mut job = aligned_job(tree);
        for (clear, expected) in [
            (ClearSide::Both, 50),
            (ClearSide::None, 95),
            (ClearSide::Both, 50),
        ] {
            let mut style = float(40., 10., FloatSide::Left);
            style.clear = clear;
            assert_eq!(
                job.write(move |t| t.set_style(next, style)),
                WriteDisposition::Applied
            );
            let id = run(&mut job, root, 200, budget).root;
            let (at, wrapper) = child(&job, id, 1);
            assert_eq!(at.y + wrapper.children.get(0).unwrap().offset.y, px(10));
            let (at, _) = child(&job, id, 5);
            assert_eq!([at.x, at.y], [px(expected), px(21)], "{clear:?}");
        }
    }
}

fn cleared_bands(tree: &mut SimpleTree, root: NodeKey, range: core::ops::Range<usize>) {
    let floats = [
        (FloatSide::Left, 170., 10.),
        (FloatSide::Left, 40., 10.),
        (FloatSide::Right, 90., 50.),
        (FloatSide::Left, 90., 30.),
        (FloatSide::Right, 120., 30.),
        (FloatSide::Left, 10., 40.),
    ];
    for &(side, width, height) in &floats[range] {
        let mut style = float(width, height, side);
        style.clear = ClearSide::Both;
        tree.insert(Some(root), style);
    }
}

#[test]
fn a_float_testing_space_below_a_block_cannot_restore_an_earlier_gap() {
    for (before, side, wrapped, plain, centered) in [
        (3, FloatSide::Left, false, 90, 95),
        (4, FloatSide::Left, false, 0, 50),
        (6, FloatSide::Left, false, 0, 50),
        (6, FloatSide::Left, true, 0, 50),
        (6, FloatSide::Right, false, 0, 50),
    ] {
        for (center, x) in [(false, plain), (true, centered)] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = if center {
                    centered_root(&mut tree)
                } else {
                    tree.insert(None, block())
                };
                cleared_bands(&mut tree, root, 0..before);
                let parent = if wrapped {
                    tree.insert(Some(root), block())
                } else {
                    root
                };
                tree.insert(Some(parent), float(10., 10., side));
                cleared_bands(&mut tree, root, before..6);
                let mut item = sized(10., 10.);
                item.display = Display::FlowRoot;
                item.margin[0] = LengthValue::Px(21.);
                tree.insert(Some(root), item);
                let mut job = aligned_job(tree);
                let id = run(&mut job, root, 200, budget).root;
                let (at, _) = child(&job, id, 7);
                assert_eq!([at.x, at.y], [px(x), px(21)], "{before} {side:?} {wrapped}");
            }
        }
    }
}

#[test]
fn a_float_dropped_for_width_keeps_its_first_probe_relative_to_the_previous_top() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = centered_root(&mut tree);
        cleared_bands(&mut tree, root, 0..4);
        let spacer = tree.insert(Some(root), sized(200., 70.));
        tree.insert(Some(root), float(150., 10., FloatSide::Left));
        cleared_bands(&mut tree, root, 4..6);
        let mut style = sized(10., 10.);
        style.display = Display::FlowRoot;
        let item = tree.insert(Some(root), style.clone());
        let mut job = aligned_job(tree);
        for (height, x) in [(70., 50), (71., 95), (70., 50)] {
            job.begin_txn();
            job.txn_set_style(spacer, sized(200., height));
            style.margin[0] = LengthValue::Px(20. - height);
            job.txn_set_style(item, style.clone());
            while !job.commit_txn(&mut Budget::new(budget)) {}
            let id = run(&mut job, root, 200, budget).root;
            let (at, _) = child(&job, id, 5);
            assert_eq!(at.y, px(100));
            let (at, _) = child(&job, id, 8);
            assert_eq!([at.x, at.y], [px(x), px(20)], "height {height}");
        }
    }
}

#[test]
fn the_first_float_to_narrow_a_band_decides_whether_it_closes() {
    for (middle, end, height, expected) in [
        (None, 170., 50., [0, 50]),
        (None, 170., 0., [0, 50]),
        (None, 180., 50., [180, 0]),
        (Some((FloatSide::Left, 180.)), 170., 50., [0, 50]),
        (Some((FloatSide::Left, 181.)), 170., 50., [180, 0]),
        (Some((FloatSide::Right, 10.)), 170., 50., [180, 0]),
    ] {
        for count in [1, 16] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(None, block());
                tree.insert(Some(root), float(180., 50., FloatSide::Left));
                let cleared = |width, height, side| {
                    let mut style = float(width, height, side);
                    style.clear = ClearSide::Both;
                    style
                };
                if let Some((side, width)) = middle {
                    tree.insert(Some(root), cleared(width, 0., side));
                }
                let mut wrapper = block();
                wrapper.size[0] = LengthValue::Px(end);
                let wrapper = tree.insert(Some(root), wrapper);
                tree.insert(Some(wrapper), cleared(20., height, FloatSide::Right));
                for _ in 0..count {
                    tree.insert(Some(root), cleared(10., 0., FloatSide::Right));
                }
                let mut item = sized(10., 20.);
                item.display = Display::FlowRoot;
                tree.insert(Some(root), item);
                let mut job = session(tree);
                let id = run(&mut job, root, 200, budget).root;
                let (at, _) = child(&job, id, count + 2 + usize::from(middle.is_some()));
                assert_eq!([at.x, at.y], expected.map(px), "{middle:?} {end} {height}");
            }
        }
    }
}

#[test]
fn a_shifted_float_cannot_reopen_an_earlier_band_in_rtl() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let mut style = block();
        style.writing.direction = Direction::Rtl;
        let root = tree.insert(None, style.clone());
        tree.insert(Some(root), float(210., 50., FloatSide::Right));
        let mut left = float(50., 50., FloatSide::Left);
        left.clear = ClearSide::Both;
        tree.insert(Some(root), left);
        style.size[0] = LengthValue::Px(40.);
        style.margin[1] = LengthValue::Px(210.);
        let shifted = tree.insert(Some(root), style.clone());
        let mut last = float(10., 10., FloatSide::Left);
        last.clear = ClearSide::Both;
        tree.insert(Some(shifted), last);
        style.margin[1] = LengthValue::Px(200.);
        let wrapper = tree.insert(Some(root), style);
        let mut item = sized(0., 20.);
        item.display = Display::FlowRoot;
        tree.insert(Some(wrapper), item);
        let mut job = session(tree);
        let id = run(&mut job, root, 200, budget).root;
        let (at, wrapper) = child(&job, id, 3);
        let offset = wrapper.children.get(0).unwrap().offset;
        assert_eq!([at.x + offset.x, at.y + offset.y], [px(0), px(50)]);
        assert_eq!(wrapper.size.height, px(70));
    }
}

#[test]
fn an_earlier_flow_root_or_line_keeps_the_gap_for_the_following_block() {
    for (display, nested, expected) in [
        (Display::Block, false, 50),
        (Display::FlowRoot, false, 95),
        (Display::FlowRoot, true, 95),
        (Display::InlineBlock, true, 95),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = centered_root(&mut tree);
            cleared_bands(&mut tree, root, 0..1);
            let parent = if nested {
                tree.insert(Some(root), sized(200., 0.))
            } else {
                root
            };
            tree.insert(
                Some(parent),
                BoxStyle {
                    display,
                    ..sized(0., 0.)
                },
            );
            cleared_bands(&mut tree, root, 1..6);
            let mut item = sized(10., 10.);
            item.display = Display::FlowRoot;
            item.margin[0] = LengthValue::Px(21.);
            tree.insert(Some(root), item);
            let mut solvers = registry();
            solvers.block = |_, kind| {
                Ok(Box::new(
                    exact_layout_block::BlockFrame::new(kind).with_block_alignment(),
                ))
            };
            let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
            let id = run(&mut job, root, 200, budget).root;
            let (at, _) = child(&job, id, 7);
            assert_eq!([at.x, at.y], [px(expected), px(21)], "{display:?} {nested}");
        }
    }
}

#[test]
fn a_measured_width_can_require_a_wider_gap_at_the_same_top() {
    for (size, x) in [(10, 30), (30, 20), (100, 25), (110, 20), (130, 45)] {
        for keyword in [
            SizeKeyword::MinContent,
            SizeKeyword::MaxContent,
            SizeKeyword::FitContent,
        ] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = centered_root(&mut tree);
                tree.insert(Some(root), float(20., 50., FloatSide::Left));
                tree.insert(Some(root), float(90., 10., FloatSide::Right));
                let mut short = float(60., 10., FloatSide::Right);
                short.clear = ClearSide::Right;
                tree.insert(Some(root), short);
                for (width, side) in [
                    (70., FloatSide::Right),
                    (150., FloatSide::Right),
                    (170., FloatSide::Left),
                ] {
                    let mut other = float(width, 50., side);
                    other.clear = ClearSide::Both;
                    tree.insert(Some(root), other);
                }
                let mut item = sized(0., 10.);
                item.display = Display::FlowRoot;
                item.size[0] = LengthValue::Keyword(keyword);
                item.margin[0] = LengthValue::Px(21.);
                let id = tree.insert(Some(root), item);
                tree.insert(Some(id), sized(size as f32, 10.));
                let mut job = aligned_job(tree);
                let id = run(&mut job, root, 200, budget).root;
                let (at, item) = child(&job, id, 6);
                assert_eq!(
                    [at.x, at.y, item.size.width],
                    [px(x), px(21), px(size)],
                    "{keyword:?} {size}"
                );
            }
        }
    }
}

#[test]
fn a_margin_can_rule_out_a_gap_that_fits_the_width_alone() {
    for (direction, start, end, margin) in [
        (Direction::Ltr, FloatSide::Left, FloatSide::Right, 3),
        (Direction::Rtl, FloatSide::Right, FloatSide::Left, 1),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut style = block();
            style.writing.direction = direction;
            let root = tree.insert(None, style);
            tree.insert(Some(root), float(20., 50., start));
            tree.insert(Some(root), float(10., 10., end));
            for (width, side) in [(130., end), (170., start)] {
                let mut other = float(width, 50., side);
                other.clear = ClearSide::Both;
                tree.insert(Some(root), other);
            }
            let mut item = sized(40., 10.);
            item.display = Display::FlowRoot;
            item.margin[0] = LengthValue::Px(11.);
            item.margin[margin] = LengthValue::Px(80.);
            tree.insert(Some(root), item);
            let mut job = session(tree);
            let id = run(&mut job, root, 200, budget).root;
            let (at, _) = child(&job, id, 4);
            assert_eq!([at.x, at.y], [px(80), px(11)], "{direction:?}");
        }
    }
}

#[test]
fn a_box_whose_height_follows_its_width_is_measured_afresh_in_each_gap() {
    // Under the margin a 70 px gap is 89 px tall and a 180 px gap 39 px tall. The gap that
    // no float ends is the last to try, 60 or 30 px wide.
    let cases = [
        (30., 2, [20, 11, 70, 60]),
        (30., 3, [20, 11, 180, 30]),
        (30., 4, [30, 11, 60, 120]),
        (170., 2, [20, 11, 70, 60]),
        (170., 3, [20, 11, 180, 30]),
        (170., 4, [170, 100, 30, 120]),
    ];
    for (last, floats, expected) in cases {
        for (width, max) in [
            (LengthValue::Auto, LengthValue::Auto),
            (
                LengthValue::Keyword(SizeKeyword::Stretch),
                LengthValue::Auto,
            ),
            (
                LengthValue::Percent(100.),
                LengthValue::Keyword(SizeKeyword::FitContent),
            ),
        ] {
            // A limit of `fit-content` keeps the box as wide as a float, 60 px.
            let expected = if max != LengthValue::Auto && (last, floats) == (170., 4) {
                [0, 150, 200, 60]
            } else {
                expected
            };
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(None, block());
                tree.insert(Some(root), float(20., 50., FloatSide::Left));
                tree.insert(Some(root), float(10., 10., FloatSide::Right));
                for (width, side) in [(110., FloatSide::Right), (last, FloatSide::Left)] {
                    let mut other = float(width, 50., side);
                    other.clear = ClearSide::Both;
                    tree.insert(Some(root), other);
                }
                let mut item = block();
                item.display = Display::FlowRoot;
                item.size[0] = width;
                item.max_size[0] = max;
                item.margin[0] = LengthValue::Px(11.);
                let item = tree.insert(Some(root), item);
                for _ in 0..floats {
                    tree.insert(Some(item), float(60., 30., FloatSide::Left));
                }
                let mut job = session(tree);
                let id = run(&mut job, root, 200, budget).root;
                let (at, item) = child(&job, id, 4);
                assert_eq!(
                    [at.x, at.y, item.size.width, item.size.height],
                    expected.map(px),
                    "{floats} floats, {width:?} up to {max:?}, before a {last} px float"
                );
            }
        }
    }
}
