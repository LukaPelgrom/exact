use super::*;

mod float_gaps;

fn aligned_job(tree: SimpleTree) -> LayoutSession {
    let mut solvers = registry();
    solvers.block = exact_layout_block::block_factory_with_measured_leaves_and_alignment;
    LayoutReleases::default().into_job(1, 1, tree, solvers)
}

fn centered_root(tree: &mut SimpleTree) -> NodeKey {
    let mut style = block();
    style.grid_container.legacy_text_align = true;
    let root = tree.insert(None, style);
    tree.set_text_style(
        root,
        TextStyle {
            text_align: TextAlign::Center,
            ..Default::default()
        },
    );
    root
}

#[test]
fn an_inherited_float_must_narrow_the_aligned_box_to_limit_its_child() {
    for (direction, side, start) in [
        (Direction::Ltr, FloatSide::Left, 3),
        (Direction::Rtl, FloatSide::Right, 1),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut style = block();
            style.writing.direction = direction;
            let root = tree.insert(None, style.clone());
            tree.insert(Some(root), float(50., 50., side));
            style.size[0] = LengthValue::Px(40.);
            style.margin[start] = LengthValue::Auto;
            let wrapper = tree.insert(Some(root), style);
            let mut item = sized(42., 20.);
            item.display = Display::FlowRoot;
            tree.insert(Some(wrapper), item);
            let mut job = session(tree);
            for (width, y) in [(90, 0), (89, 50), (91, 0)] {
                let id = run(&mut job, root, width, budget).root;
                let (at, wrapper) = child(&job, id, 1);
                let offset = wrapper.children.get(0).unwrap().offset;
                assert_eq!(at.y + offset.y, px(y), "{direction:?} {width}");
            }
        }
    }
}

#[test]
fn an_inline_end_float_leaves_the_start_edge_of_a_zero_width_block_available() {
    for (direction, side, text_align, x) in [
        (Direction::Ltr, FloatSide::Right, TextAlign::Right, 200),
        (Direction::Rtl, FloatSide::Left, TextAlign::Left, -30),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut parent = block();
            parent.writing.direction = direction;
            parent.grid_container.legacy_text_align = true;
            let root = tree.insert(None, parent.clone());
            tree.set_text_style(
                root,
                TextStyle {
                    text_align,
                    ..Default::default()
                },
            );
            tree.insert(Some(root), float(50., 50., side));
            parent.size[0] = LengthValue::Px(0.);
            parent.margin[0] = LengthValue::Px(5.);
            let wrapper = tree.insert(Some(root), parent);
            let mut inner = sized(30., 20.);
            inner.display = Display::FlowRoot;
            inner.margin[0] = LengthValue::Px(17.);
            tree.insert(Some(wrapper), inner);
            let mut job = aligned_job(tree);
            let id = run(&mut job, root, 200, budget).root;
            let (at, wrapper) = child(&job, id, 1);
            let offset = wrapper.children.get(0).unwrap().offset;
            assert_eq!([at.y, wrapper.size.height], [px(17), px(20)]);
            assert_eq!([at.x + offset.x, offset.y], [px(x), px(0)]);
        }
    }
}

#[test]
fn a_zero_width_float_stays_inside_the_shifted_block() {
    for (direction, end, start, x) in [
        (Direction::Ltr, FloatSide::Right, 3, 200),
        (Direction::Rtl, FloatSide::Left, 1, 0),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut style = block();
            style.writing.direction = direction;
            let root = tree.insert(None, style.clone());
            tree.insert(Some(root), float(50., 50., end));
            style.size[0] = LengthValue::Px(40.);
            style.margin[start] = LengthValue::Px(200.);
            let wrapper = tree.insert(Some(root), style);
            tree.insert(Some(wrapper), float(0., 20., end));
            let mut job = session(tree);
            let root = run(&mut job, root, 200, budget).root;
            let (at, wrapper) = child(&job, root, 1);
            let offset = wrapper.children.get(0).unwrap().offset;
            assert_eq!([at.x + offset.x, offset.y], [px(x), px(0)]);
        }
    }
}

#[test]
fn an_overflowing_start_float_leaves_a_point_for_an_end_float() {
    for (width, margin, x, y) in [(0., 0., 50, 0), (10., -10., 40, 0), (0., 5., 40, 50)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(50., 50., FloatSide::Left));
            let mut wrapper = block();
            wrapper.size[0] = LengthValue::Px(40.);
            let wrapper = tree.insert(Some(root), wrapper);
            let mut end = float(width, 20., FloatSide::Right);
            end.margin[3] = LengthValue::Px(margin);
            tree.insert(Some(wrapper), end);
            let mut job = session(tree);
            let root = run(&mut job, root, 200, budget).root;
            let (_, wrapper) = child(&job, root, 1);
            let offset = wrapper.children.get(0).unwrap().offset;
            assert_eq!([offset.x, offset.y], [px(x), px(y)], "margin {margin}");
        }
    }
}

#[test]
fn crossing_floats_close_even_the_point_inside_a_centered_empty_wrapper() {
    for (width, x, y) in [(110., 40, 0), (111., 39, 10)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = centered_root(&mut tree);
            tree.insert(Some(root), float(40., 50., FloatSide::Left));
            let mut outer = block();
            outer.size[0] = LengthValue::Px(90.);
            outer.margin[3] = LengthValue::Px(10.);
            let outer = tree.insert(Some(root), outer);
            tree.insert(Some(outer), float(width, 10., FloatSide::Right));
            let mut empty = block();
            empty.size[0] = LengthValue::Px(0.);
            let empty = tree.insert(Some(root), empty);
            tree.insert(Some(empty), float(10., 20., FloatSide::Right));
            let mut job = aligned_job(tree);
            let id = run(&mut job, root, 200, budget).root;
            let (at, outer) = child(&job, id, 1);
            assert_eq!(at.x + outer.children.get(0).unwrap().offset.x, px(x));
            let (at, empty) = child(&job, id, 2);
            let offset = empty.children.get(0).unwrap().offset;
            assert_eq!([at.x + offset.x, at.y + offset.y], [px(90), px(y)]);
        }
    }
}

#[test]
fn a_later_float_closes_the_band_only_if_the_opposite_edges_cross() {
    for (first, start, width, inner, expected) in [
        (50., 0., 0., [0., 51.], [50, 0]),
        (170., 160., 0., [0., 51.], [160, 50]),
        (170., 160., 0., [30., 51.], [160, 50]),
        (170., 200., 0., [0., 51.], [200, 50]),
        (200., 200., 40., [0., 20.], [200, 0]),
        (201., 200., 40., [0., 20.], [200, 50]),
    ] {
        // The zero-height floats share a position and exercise the tree index.
        for (count, height) in [(1, 80.), (16, 0.)] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(None, block());
                tree.insert(Some(root), float(first, 50., FloatSide::Left));
                for _ in 0..count {
                    let mut end = float(50., height, FloatSide::Right);
                    end.clear = ClearSide::Both;
                    tree.insert(Some(root), end);
                }
                let mut wrapper = block();
                wrapper.size[0] = LengthValue::Px(width);
                wrapper.margin[3] = LengthValue::Px(start);
                let wrapper = tree.insert(Some(root), wrapper);
                let mut item = sized(inner[0], inner[1]);
                item.display = Display::FlowRoot;
                tree.insert(Some(wrapper), item);
                let mut job = session(tree);
                let id = run(&mut job, root, 200, budget).root;
                let (at, wrapper) = child(&job, id, count + 1);
                let offset = wrapper.children.get(0).unwrap().offset;
                assert_eq!([at.x + offset.x, at.y + offset.y], expected.map(px));
            }
        }
    }
}

#[test]
fn a_zero_width_box_needs_one_inline_position_throughout_its_height() {
    for (height, x, y) in [(30., 1, 0), (31., 50, 30)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut parent = block();
            parent.writing.direction = Direction::Rtl;
            let root = tree.insert(None, parent.clone());
            tree.insert(Some(root), float(49., 30., FloatSide::Right));
            let mut later = float(10., 10., FloatSide::Left);
            later.clear = ClearSide::Right;
            tree.insert(Some(root), later);
            let wrapper = tree.insert(Some(root), parent);
            let mut item = sized(0., height);
            item.display = Display::FlowRoot;
            tree.insert(Some(wrapper), item);
            let mut job = session(tree);
            let id = run(&mut job, root, 50, budget).root;
            let (_, wrapper) = child(&job, id, 2);
            let offset = wrapper.children.get(0).unwrap().offset;
            assert_eq!([offset.x, offset.y], [px(x), px(y)], "height {height}");
        }
    }
}

#[test]
fn an_inline_margin_can_take_a_zero_width_box_past_an_overflowing_float() {
    for (direction, side, start) in [
        (Direction::Ltr, FloatSide::Left, 3),
        (Direction::Rtl, FloatSide::Right, 1),
    ] {
        for (margin, top) in [(51, 0), (52, 30)] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let mut parent = block();
                parent.writing.direction = direction;
                let root = tree.insert(None, parent);
                tree.insert(Some(root), float(51., 30., side));
                let mut item = sized(0., 10.);
                item.display = Display::FlowRoot;
                item.margin[start] = LengthValue::Px(margin as f32);
                tree.insert(Some(root), item);
                let mut job = session(tree);
                let root = run(&mut job, root, 50, budget).root;
                let (offset, _) = child(&job, root, 1);
                let x = if direction == Direction::Ltr {
                    margin
                } else {
                    50 - margin
                };
                assert_eq!([offset.x, offset.y], [px(x), px(top)], "{direction:?}");
            }
        }
    }
}

#[test]
fn a_flow_root_must_fit_across_a_zero_height_float_edge() {
    // The extra right floats share an edge and promote the exclusion index.
    for count in [1, 16] {
        for (height, width, y, x) in [(5., 70., -5, 0), (6., 40., -5, 30), (6., 41., 30, 0)] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(None, block());
                tree.insert(Some(root), float(30., 30., FloatSide::Left));
                let mut prior = sized(100., 10.);
                prior.margin[2] = LengthValue::Px(20.);
                tree.insert(Some(root), prior);
                let group = tree.insert(Some(root), block());
                for _ in 0..count {
                    tree.insert(Some(group), float(30., 0., FloatSide::Right));
                }
                let mut item = sized(width, height);
                item.display = Display::FlowRoot;
                item.margin[0] = LengthValue::Px(-35.);
                tree.insert(Some(group), item);
                let mut job = session(tree);
                let id = run(&mut job, root, 100, budget).root;
                let (offset, group) = child(&job, id, 2);
                let item = group.children.get(count).unwrap();
                assert_eq!(
                    [offset.y, item.offset.x, item.offset.y],
                    [px(y), px(x), px(0)]
                );
            }
        }
    }
}

#[test]
fn only_an_opposite_float_with_width_closes_an_inverted_band() {
    use Direction::{Ltr, Rtl};
    use FloatSide::{Left, Right};
    for (direction, first, second, size, width, x, y) in [
        (Ltr, Left, Left, [10., 10.], 0., 51, 0),
        (Ltr, Right, Right, [10., 10.], 0., 0, 0),
        (Rtl, Left, Left, [10., 10.], 0., 50, 0),
        (Rtl, Right, Right, [10., 10.], 0., -1, 0),
        (Ltr, Left, Right, [10., 0.], 0., 0, 30),
        (Ltr, Right, Left, [10., 10.], 0., 10, 30),
        (Ltr, Left, Right, [0., 10.], 0., 51, 0),
        (Ltr, Left, Left, [10., 10.], 1., 10, 30),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let mut parent = block();
            parent.writing.direction = direction;
            let root = tree.insert(None, parent.clone());
            tree.insert(Some(root), float(51., 30., first));
            let mut later = float(size[0], size[1], second);
            later.clear = ClearSide::Both;
            tree.insert(Some(root), later);
            let wrapper = tree.insert(Some(root), parent);
            let mut item = sized(width, 10.);
            item.display = Display::FlowRoot;
            tree.insert(Some(wrapper), item);
            let mut job = session(tree);
            let id = run(&mut job, root, 50, budget).root;
            let (_, wrapper) = child(&job, id, 2);
            let offset = wrapper.children.get(0).unwrap().offset;
            assert_eq!(
                [offset.x, offset.y],
                [px(x), px(y)],
                "{direction:?} {first:?} {second:?}"
            );
            assert_eq!(wrapper.size.height, px(y + 10));
        }
    }
}

#[test]
fn clearance_keeps_a_descendant_margin_only_after_the_parent_edge_is_separate() {
    for (preceding, y) in [(true, 83), (false, 30)] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let parent = tree.insert(Some(root), block());
        tree.insert(Some(parent), float(30., 30., FloatSide::Left));
        if preceding {
            tree.insert(Some(parent), sized(10., 5.));
        }
        let cleared = tree.insert(
            Some(parent),
            BoxStyle {
                clear: ClearSide::Both,
                ..block()
            },
        );
        let mut inner = sized(10., 12.);
        inner.margin[0] = LengthValue::Px(78.);
        tree.insert(Some(cleared), inner);
        let mut job = session(tree);
        let id = run(&mut job, root, 100, 1).root;
        let (offset, fragment) = child(&job, id, 0);
        assert_eq!(offset.y, px(0));
        assert_eq!(fragment.children.iter().last().unwrap().offset.y, px(y));
        assert_eq!(fragment.size.height, px(y + 12));
    }
}

#[test]
fn an_empty_block_tests_clearance_before_its_bottom_margin_collapses() {
    for (top, bottom, parent_y, empty_y, next_y) in [
        (-5, 50, 10, 20, 70),
        (5, 50, 10, 20, 65),
        (19, 50, 10, 20, 51),
        (20, 50, 60, 0, 0),
        (22, -9, 23, 0, 0),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            tree.insert(Some(root), sized(100., 10.));
            let parent = tree.insert(Some(root), block());
            let mut empty = block();
            empty.clear = ClearSide::Both;
            empty.margin[0] = LengthValue::Px(top as f32);
            empty.margin[2] = LengthValue::Px(bottom as f32);
            tree.insert(Some(parent), empty);
            tree.insert(Some(parent), sized(100., 10.));
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, id, 2);
            assert_eq!(offset.y, px(parent_y), "top {top}");
            assert_eq!(parent.size.height, px(next_y + 10));
            assert_eq!(parent.children.get(0).unwrap().offset.y, px(empty_y));
            assert_eq!(parent.children.get(1).unwrap().offset.y, px(next_y));
        }
    }
}

#[test]
fn a_later_flow_root_preserves_the_empty_block_clearance_test() {
    for (top, bottom, wide_top, y) in [
        (65., -55., 80., 15),
        (55., -5., -10., 55),
        (55., 30., -10., 60),
    ] {
        for extra in [false, true] {
            for budget in [1, u32::MAX] {
                let mut tree = SimpleTree::default();
                let root = tree.insert(None, block());
                tree.insert(Some(root), float(30., 60., FloatSide::Left));
                if extra {
                    tree.insert(Some(root), float(10., 1., FloatSide::Right));
                }
                tree.insert(Some(root), sized(100., 5.));
                let parent = tree.insert(Some(root), block());
                let mut empty = block();
                empty.clear = ClearSide::Left;
                empty.margin[0] = LengthValue::Px(top);
                empty.margin[2] = LengthValue::Px(bottom);
                tree.insert(Some(parent), empty);
                let mut wide = sized(80., 10.);
                wide.display = Display::FlowRoot;
                wide.margin[0] = LengthValue::Px(wide_top);
                tree.insert(Some(parent), wide);
                let mut job = session(tree);
                let root = run(&mut job, root, 100, budget).root;
                let (offset, parent) = child(&job, root, 2 + usize::from(extra));
                assert_eq!(offset.y, px(y));
                assert_eq!(parent.size.height, px(70 - y));
                assert_eq!(parent.children.get(0).unwrap().offset.y, px(0));
                assert_eq!(parent.children.get(1).unwrap().offset.y, px(60 - y));
            }
        }
    }
}

#[test]
fn a_cleared_empty_block_collapses_each_signed_margin_once() {
    for (height, start, end, top, bottom, next, y) in [
        (1., -40., 20., 40., 40., 0., 38),
        (0., -20., -15., 25., 20., 5., 43),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            let mut prior = sized(100., 38.);
            prior.margin[2] = LengthValue::Px(-10.);
            tree.insert(Some(root), prior);
            tree.insert(Some(root), float(20., height, FloatSide::Left));
            let mut clear = block();
            clear.clear = ClearSide::Left;
            clear.margin[0] = LengthValue::Px(start);
            clear.margin[2] = LengthValue::Px(end);
            let outer = tree.insert(Some(root), clear);
            let wrapper = tree.insert(Some(outer), block());
            let mut inner = sized(100., 0.);
            inner.margin[0] = LengthValue::Px(top);
            inner.margin[2] = LengthValue::Px(bottom);
            tree.insert(Some(wrapper), inner);
            let mut tail = sized(100., 10.);
            tail.margin[0] = LengthValue::Px(next);
            tree.insert(Some(root), tail);
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, outer) = child(&job, root, 2);
            assert_eq!(offset.y, px(y));
            assert_eq!(outer.size.height, px(0));
            assert_eq!(child(&job, root, 3).0.y, px(y));
            assert_eq!(job.arena().get(root).size.height, px(y + 10));
        }
    }
}

#[test]
fn a_clearing_block_includes_both_margin_extremes_before_content() {
    for (before, wrapper, inner, float_height, y) in [
        (-20., None, 40., 10., 30),
        (20., None, 40., 30., 30),
        (60., None, 80., 60., 70),
        (-20., None, 40., 45., 45),
        (-20., Some(-50.), 80., 10., 50),
        (60., Some(-50.), 80., 60., 60),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(20., float_height, FloatSide::Left));
            let mut prior = sized(100., 20.);
            prior.margin[2] = LengthValue::Px(before);
            tree.insert(Some(root), prior);
            let mut clear = block();
            clear.clear = ClearSide::Left;
            clear.margin[0] = LengthValue::Px(-30.);
            clear.margin[2] = LengthValue::Px(5.);
            let clear = tree.insert(Some(root), clear);
            let parent = wrapper.map_or(clear, |top| {
                let mut wrapper = block();
                wrapper.margin[0] = LengthValue::Px(top);
                tree.insert(Some(clear), wrapper)
            });
            let mut leaf = sized(100., 10.);
            leaf.margin[0] = LengthValue::Px(inner);
            tree.insert(Some(parent), leaf);
            tree.insert(Some(root), sized(100., 10.));
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, clear) = child(&job, root, 2);
            assert_eq!(offset.y, px(y));
            assert_eq!(clear.children.get(0).unwrap().offset.y, px(0));
            assert_eq!(clear.size.height, px(10));
            assert_eq!(child(&job, root, 3).0.y, px(y + 15));
            assert_eq!(job.arena().get(root).size.height, px(y + 25));
        }
    }
}

#[test]
fn nested_clearance_keeps_the_floor_when_the_side_changes() {
    for (left, clear, y, height, next) in [
        (Some(10.), ClearSide::Left, 0, 20, 90),
        (None, ClearSide::Left, 0, 20, 90),
        (Some(80.), ClearSide::Left, 20, 40, 110),
        (Some(10.), ClearSide::None, 0, 0, 60),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            if let Some(h) = left {
                tree.insert(Some(root), float(20., h, FloatSide::Left));
            }
            tree.insert(Some(root), float(20., 60., FloatSide::Right));
            tree.insert(Some(root), sized(100., 10.));
            let mut outer = block();
            outer.clear = ClearSide::Right;
            outer.margin[2] = LengthValue::Px(10.);
            let outer = tree.insert(Some(root), outer);
            let mut inner = sized(100., 0.);
            inner.clear = clear;
            inner.margin[0] = LengthValue::Px(20.);
            inner.margin[2] = LengthValue::Px(40.);
            tree.insert(Some(outer), inner);
            tree.insert(Some(root), sized(100., 10.));
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let index = 2 + usize::from(left.is_some());
            let (offset, outer) = child(&job, id, index);
            assert_eq!(offset.y, px(60));
            assert_eq!(outer.size.height, px(height));
            assert_eq!(outer.children.get(0).unwrap().offset.y, px(y));
            assert_eq!(child(&job, id, index + 1).0.y, px(next));
            assert_eq!(job.arena().get(id).size.height, px(next + 10));
        }
    }
}

#[test]
fn a_negative_preceding_margin_moves_the_origin_of_nested_clearance() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let mut prior = sized(100., 38.);
        prior.margin[2] = LengthValue::Px(-10.);
        tree.insert(Some(root), prior);
        tree.insert(Some(root), float(20., 40., FloatSide::Left));
        let mut outer = block();
        outer.clear = ClearSide::Both;
        outer.margin[0] = LengthValue::Px(35.);
        outer.margin[2] = LengthValue::Px(5.);
        let outer = tree.insert(Some(root), outer);
        let wrapper = tree.insert(Some(outer), block());
        let mut inner = sized(100., 0.);
        inner.clear = ClearSide::Both;
        inner.margin[0] = LengthValue::Px(10.);
        inner.margin[2] = LengthValue::Px(20.);
        tree.insert(Some(wrapper), inner);
        tree.insert(Some(root), sized(100., 10.));
        let mut job = session(tree);
        let root = run(&mut job, root, 100, budget).root;
        let (offset, outer) = child(&job, root, 2);
        assert_eq!(offset.y, px(68));
        assert_eq!(outer.size.height, px(10));
        assert_eq!(child(&job, root, 3).0.y, px(83));
        assert_eq!(job.arena().get(root).size.height, px(93));
    }
}

#[test]
fn successive_clearances_measure_both_margin_extremes_before_separating() {
    for (before, [outer, middle, top], expected) in [
        (0., [-20., 0., 34.], [60, 0, 100]),
        (0., [-20., 0., 35.], [65, 0, 65]),
        (-10., [0., -20., 34.], [60, 0, 100]),
        (-10., [0., -20., 35.], [65, 0, 65]),
        (0., [20., 0., 14.], [65, 21, 86]),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 60., FloatSide::Left));
            let mut prior = sized(100., 45.);
            prior.margin[2] = LengthValue::Px(before);
            tree.insert(Some(root), prior);
            let mut parent = root;
            for (start, end) in [(outer, 0.), (middle, 40.), (top, -20.)] {
                let mut empty = block();
                empty.clear = ClearSide::Left;
                empty.margin[0] = LengthValue::Px(start);
                empty.margin[2] = LengthValue::Px(end);
                parent = tree.insert(Some(parent), empty);
            }
            tree.insert(Some(root), sized(100., 10.));
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let (offset, outer) = child(&job, id, 2);
            let next = child(&job, id, 3).0.y;
            assert_eq!([offset.y, outer.size.height, next], expected.map(px));
        }
    }
}

#[test]
fn leading_content_can_take_a_cleared_parent_past_the_opposite_float() {
    for (prior, top, y) in [(10., 34., 10), (10., 35., 45), (5., 40., 45)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 10., FloatSide::Left));
            tree.insert(Some(root), float(30., 45., FloatSide::Right));
            tree.insert(Some(root), sized(100., prior));
            let mut outer = block();
            outer.clear = ClearSide::Left;
            let outer = tree.insert(Some(root), outer);
            let mut inner = block();
            inner.clear = ClearSide::Right;
            let inner = tree.insert(Some(outer), inner);
            let mut leaf = sized(100., 10.);
            leaf.margin[0] = LengthValue::Px(top);
            tree.insert(Some(inner), leaf);
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, outer) = child(&job, root, 3);
            assert_eq!(offset.y, px(y));
            assert_eq!(outer.children.get(0).unwrap().offset.y, px(45 - y));
            assert_eq!(outer.size.height, px(55 - y));
        }
    }
}

#[test]
fn a_second_cleared_empty_block_starts_its_own_margin_chain() {
    for (before, top, end, middle, right, y, next) in [
        (40., -20., 40., false, 60., 60, 100),
        (23., 0., 38., true, 60., 60, 98),
        (40., 0., 40., false, 60., 70, 110),
        (40., 0., 40., false, 30., 70, 70),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(20., 30., FloatSide::Left));
            tree.insert(Some(root), float(20., right, FloatSide::Right));
            let mut first = block();
            first.clear = ClearSide::Left;
            first.margin[2] = LengthValue::Px(before);
            tree.insert(Some(root), first);
            if middle {
                tree.insert(Some(root), block());
            }
            let mut second = block();
            second.clear = ClearSide::Right;
            second.margin[0] = LengthValue::Px(top);
            second.margin[2] = LengthValue::Px(end);
            tree.insert(Some(root), second);
            tree.insert(Some(root), sized(100., 10.));
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let second = 3 + usize::from(middle);
            assert_eq!(child(&job, id, 2).0.y, px(30));
            assert_eq!(child(&job, id, second).0.y, px(y));
            assert_eq!(child(&job, id, second + 1).0.y, px(next));
            assert_eq!(job.arena().get(id).size.height, px(next + 10));
        }
    }
}

#[test]
fn consecutive_clearances_keep_the_margin_through_the_empty_block() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        tree.insert(Some(root), float(30., 60., FloatSide::Left));
        tree.insert(Some(root), sized(100., 5.));
        let parent = tree.insert(Some(root), block());
        let mut empty = block();
        empty.clear = ClearSide::Left;
        empty.margin[0] = LengthValue::Px(25.);
        empty.margin[2] = LengthValue::Px(-70.);
        tree.insert(Some(parent), empty);
        let mut next = sized(80., 10.);
        next.clear = ClearSide::Left;
        next.margin[0] = LengthValue::Px(80.);
        tree.insert(Some(parent), next);
        let mut job = session(tree);
        let id = run(&mut job, root, 100, budget).root;
        let (origin, parent) = child(&job, id, 2);
        assert_eq!(origin.y, px(5));
        assert_eq!(parent.children.get(0).unwrap().offset.y, px(55));
        assert_eq!(parent.children.get(1).unwrap().offset.y, px(55));
        assert_eq!(parent.size.height, px(65));
    }
}

#[test]
fn an_adjoining_float_keeps_the_descendant_margin_in_the_clearance_test() {
    for (local, origin, y, inner_y, height) in [
        (None, 30, 0, -5, 5),
        (Some(0.), 10, 15, 0, 25),
        (Some(5.), 10, 15, 0, 25),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(20., 25., FloatSide::Left));
            tree.insert(Some(root), sized(100., 10.));
            let parent = tree.insert(Some(root), block());
            if let Some(size) = local {
                tree.insert(Some(parent), float(20., size, FloatSide::Right));
            }
            let mut clear = block();
            clear.clear = ClearSide::Left;
            clear.margin[0] = LengthValue::Px(20.);
            let clear = tree.insert(Some(parent), clear);
            let mut inner = sized(100., 10.);
            inner.margin[0] = LengthValue::Px(-15.);
            tree.insert(Some(clear), inner);
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, root, 2);
            assert_eq!(offset.y, px(origin), "local {local:?}");
            assert_eq!(parent.size.height, px(height));
            let cleared = parent.children.iter().last().unwrap();
            assert_eq!(cleared.offset.y, px(y));
            assert_eq!(child(&job, cleared.fragment, 0).0.y, px(inner_y));
        }
    }
}

#[test]
fn a_cleared_descendant_can_start_above_a_parent_that_already_fits() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        tree.insert(Some(root), sized(100., 38.));
        tree.insert(Some(root), float(20., 8., FloatSide::Left));
        let parent = tree.insert(Some(root), block());
        let mut outer = block();
        outer.clear = ClearSide::Both;
        outer.margin[0] = LengthValue::Px(35.);
        outer.margin[2] = LengthValue::Px(5.);
        let outer = tree.insert(Some(parent), outer);
        let mut inner = sized(100., 0.);
        inner.clear = ClearSide::Left;
        inner.margin[0] = LengthValue::Px(-40.);
        inner.margin[2] = LengthValue::Px(40.);
        tree.insert(Some(outer), inner);
        tree.insert(Some(parent), sized(100., 10.));
        let mut job = session(tree);
        let root = run(&mut job, root, 100, budget).root;
        let (offset, parent) = child(&job, root, 2);
        assert_eq!(offset.y, px(73));
        let outer = parent.children.get(0).unwrap();
        assert_eq!(outer.offset.y, px(0));
        assert_eq!(job.arena().get(outer.fragment).size.height, px(13));
        assert_eq!(child(&job, outer.fragment, 0).0.y, px(-27));
        assert_eq!(parent.children.get(1).unwrap().offset.y, px(18));
        assert_eq!(job.arena().get(root).size.height, px(101));
    }
}

#[test]
fn a_clearing_block_past_the_float_still_limits_its_descendant() {
    for (border, height, end) in [(0, 5., 0), (1, 0., -14)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            let mut first = sized(100., 21.);
            first.margin[2] = LengthValue::Px(8.);
            tree.insert(Some(root), first);
            let parent = tree.insert(Some(root), block());
            let mut clear = block();
            clear.clear = ClearSide::Left;
            clear.margin[0] = LengthValue::Px(22.);
            clear.border.top = px(border);
            let clear = tree.insert(Some(parent), clear);
            let mut inner = sized(100., height);
            inner.margin[0] = LengthValue::Px(-15.);
            tree.insert(Some(clear), inner);
            tree.insert(Some(parent), sized(100., 10.));
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (origin, parent) = child(&job, root, 2);
            let (offset, clear) = child(&job, parent.children.get(0).unwrap().fragment, 0);
            assert_eq!(origin.y, px(43));
            assert_eq!(parent.children.get(0).unwrap().offset.y, px(0));
            assert_eq!(offset.y, px(-13));
            assert_eq!(clear.size.height, px(height as i32));
            assert_eq!(parent.children.get(1).unwrap().offset.y, px(end));
        }
    }
}

#[test]
fn nested_clearance_includes_descendant_start_margins_but_excludes_wrapper_end_margins() {
    for (inside, prior, y, offset) in [(true, 35., 35, -5), (false, 10., 17, 0)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            tree.insert(Some(root), sized(100., prior));
            let parent = tree.insert(Some(root), block());
            let mut wrapper = block();
            let mut clear = block();
            clear.clear = ClearSide::Left;
            if inside {
                wrapper.margin[0] = LengthValue::Px(-15.);
                let inner = tree.insert(Some(parent), clear);
                tree.insert(Some(inner), wrapper);
            } else {
                wrapper.margin[2] = LengthValue::Px(-15.);
                clear.margin[0] = LengthValue::Px(22.);
                let inner = tree.insert(Some(parent), wrapper);
                tree.insert(Some(inner), clear);
            }
            tree.insert(Some(parent), sized(100., 10.));
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (origin, parent) = child(&job, root, 2);
            assert_eq!(origin.y, px(y));
            assert_eq!(parent.size.height, px(offset + 10));
            assert_eq!(parent.children.get(0).unwrap().offset.y, px(offset));
            assert_eq!(parent.children.get(1).unwrap().offset.y, px(offset));
        }
    }
}

#[test]
fn clearance_distinguishes_a_negative_margin_on_the_block_from_one_inside_it() {
    for (outer, inner, top) in [(-10., 15., -3), (5., -9., 0)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            tree.insert(Some(root), float(30., 20., FloatSide::Right));
            let mut preceding = sized(100., 18.);
            preceding.margin[2] = LengthValue::Px(5.);
            tree.insert(Some(root), preceding);
            let parent = tree.insert(Some(root), block());
            let mut cleared = block();
            cleared.clear = ClearSide::Right;
            cleared.margin[0] = LengthValue::Px(outer);
            let cleared = tree.insert(Some(parent), cleared);
            let mut wide = sized(80., 10.);
            wide.display = Display::FlowRoot;
            wide.margin[0] = LengthValue::Px(inner);
            tree.insert(Some(cleared), wide);
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, root, 3);
            assert_eq!(offset.y, px(23));
            assert_eq!(parent.size.height, px(17));
            let inner = parent.children.get(0).unwrap();
            assert_eq!(inner.offset.y, px(top));
            assert_eq!(child(&job, inner.fragment, 0).0.y, px(7 - top));
        }
    }
}

#[test]
fn a_local_float_anchors_the_collapsed_margin_before_the_clearing_child() {
    for (before, parent_top, first, second, origin, y, next) in [
        (7., -7., 0., 0., 12, 20, 24),
        (7., 0., -7., 0., 12, 20, 24),
        (0., 0., 7., -7., 12, 20, 24),
        (0., 0., 7., 0., 19, 0, 0),
        (0., 0., 0., 7., 19, 0, 0),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(31., 32., FloatSide::Left));
            let mut prior = sized(100., 12.);
            prior.margin[2] = LengthValue::Px(before);
            tree.insert(Some(root), prior);
            let mut wrapper = block();
            wrapper.margin[0] = LengthValue::Px(parent_top);
            let parent = tree.insert(Some(root), wrapper);
            let spacer = |top| {
                let mut empty = block();
                empty.margin[0] = LengthValue::Px(top);
                empty
            };
            tree.insert(Some(parent), spacer(first));
            tree.insert(Some(parent), float(24., 11., FloatSide::Right));
            tree.insert(Some(parent), spacer(second));
            let mut item = spacer(1.);
            item.clear = ClearSide::Left;
            item.margin[2] = LengthValue::Px(5.);
            tree.insert(Some(parent), item);
            tree.insert(Some(parent), sized(100., 4.));
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, root, 2);
            assert_eq!(offset.y, px(origin));
            assert_eq!(parent.children.get(3).unwrap().offset.y, px(y));
            assert_eq!(parent.children.get(4).unwrap().offset.y, px(next));
            assert_eq!(parent.size.height, px(next + 4));
        }
    }
}

#[test]
fn a_local_float_preserves_the_origin_of_an_incoming_margin() {
    for (local, margin, start, end, origin, top, height) in [
        (None, 8., -20., 0., 40, -10, 0),
        (Some(17.), 8., -20., 0., 40, 0, 3),
        (Some(0.), 8., -20., 0., 40, 0, 3),
        (Some(17.), 0., -20., 0., 32, -2, 1),
        (Some(17.), 8., -10., -15., 25, 0, 3),
        (Some(17.), -8., 10., -15., 27, 0, 3),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        tree.insert(Some(root), float(30., 30., FloatSide::Left));
        let mut preceding = sized(100., 32.);
        preceding.margin[2] = LengthValue::Px(margin);
        tree.insert(Some(root), preceding);
        let parent = tree.insert(Some(root), block());
        if let Some(size) = local {
            tree.insert(Some(parent), float(30., size, FloatSide::Right));
        }
        let mut empty = block();
        empty.clear = ClearSide::Left;
        empty.margin[0] = LengthValue::Px(start);
        empty.margin[2] = LengthValue::Px(end);
        tree.insert(Some(parent), empty);
        tree.insert(Some(parent), sized(100., 3.));
        let mut job = session(tree);
        let root = run(&mut job, root, 100, 1).root;
        let (offset, parent) = child(&job, root, 2);
        assert_eq!(offset.y, px(origin));
        assert_eq!(parent.size.height, px(height));
        let cleared = parent.children.get(usize::from(local.is_some())).unwrap();
        assert_eq!(cleared.offset.y, px(top));
    }
}

#[test]
fn nested_clearance_distinguishes_an_adjoining_float_from_an_inherited_one() {
    for (local, top, end, height, next) in [
        (true, 0., 20., 0, 0),
        (false, 0., 20., 20, 25),
        (false, 20., 0., 0, 5),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            let mut prior = sized(100., 30.);
            prior.margin[2] = LengthValue::Px(5.);
            tree.insert(Some(root), prior);
            let zero = float(20., 0., FloatSide::Left);
            let parent = if local {
                let parent = tree.insert(Some(root), block());
                tree.insert(Some(parent), zero);
                parent
            } else {
                tree.insert(Some(root), zero);
                tree.insert(Some(root), block())
            };
            let mut clear = block();
            clear.clear = ClearSide::Left;
            clear.margin[0] = LengthValue::Px(-20.);
            let outer = tree.insert(Some(parent), clear);
            let mut inner = block();
            inner.clear = ClearSide::Left;
            inner.margin[0] = LengthValue::Px(top);
            inner.margin[2] = LengthValue::Px(end);
            tree.insert(Some(outer), inner);
            let mut tail = sized(100., 5.);
            tail.margin[0] = LengthValue::Px(5.);
            tree.insert(Some(parent), tail);
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, root, 1 + usize::from(!local));
            assert_eq!(offset.y, px(35));
            let outer = parent.children.get(usize::from(local)).unwrap();
            assert_eq!(outer.offset.y, px(0));
            assert_eq!(job.arena().get(outer.fragment).size.height, px(height));
            assert_eq!(child(&job, outer.fragment, 0).0.y, px(0));
            assert_eq!(parent.children.iter().last().unwrap().offset.y, px(next));
            assert_eq!(job.arena().get(root).size.height, px(40 + next));
        }
    }
}

#[test]
fn a_negative_descendant_margin_cannot_clear_the_same_adjoining_float_twice() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let mut prior = sized(100., 38.);
        prior.margin[2] = LengthValue::Px(-10.);
        tree.insert(Some(root), prior);
        let parent = tree.insert(Some(root), block());
        tree.insert(Some(parent), float(20., 40., FloatSide::Left));
        let mut outer = block();
        outer.clear = ClearSide::Both;
        outer.margin[0] = LengthValue::Px(20.);
        outer.margin[2] = LengthValue::Px(5.);
        let outer = tree.insert(Some(parent), outer);
        let mut inner = sized(100., 0.);
        inner.clear = ClearSide::Left;
        inner.margin[0] = LengthValue::Px(-20.);
        inner.margin[2] = LengthValue::Px(10.);
        tree.insert(Some(outer), inner);
        let mut tail = sized(100., 10.);
        tail.margin[0] = LengthValue::Px(5.);
        tree.insert(Some(root), tail);
        let mut job = session(tree);
        let root = run(&mut job, root, 100, budget).root;
        let (offset, parent) = child(&job, root, 1);
        assert_eq!(offset.y, px(28));
        assert_eq!(parent.size.height, px(40));
        let outer = parent.children.get(1).unwrap();
        assert_eq!(outer.offset.y, px(40));
        assert_eq!(job.arena().get(outer.fragment).size.height, px(0));
        assert_eq!(child(&job, root, 2).0.y, px(73));
    }
}

#[test]
fn clearing_a_zero_height_float_still_separates_the_leading_margin() {
    use ClearSide::{Both, Left, Right};
    for (clear, display, nested, parent_y, y) in [
        (Both, Display::FlowRoot, false, 10, 20),
        (Both, Display::FlowRoot, true, 10, 20),
        (Left, Display::FlowRoot, true, 45, 0),
        (Right, Display::Block, false, 10, 0),
        (Right, Display::Block, true, 10, 0),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            tree.insert(Some(root), sized(100., 10.));
            let parent = tree.insert(Some(root), block());
            tree.insert(Some(parent), float(30., 0., FloatSide::Right));
            let inside = if nested {
                tree.insert(Some(parent), block())
            } else {
                parent
            };
            let mut item = sized(90., 10.);
            item.clear = clear;
            item.display = display;
            item.margin[0] = LengthValue::Px(35.);
            tree.insert(Some(inside), item);
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, id, 2);
            assert_eq!(offset.y, px(parent_y), "{clear:?} {display:?} {nested}");
            assert_eq!(parent.size.height, px(y + 10));
            let item = parent.children.get(1).unwrap();
            let top = if nested {
                item.offset.y + child(&job, item.fragment, 0).0.y
            } else {
                item.offset.y
            };
            assert_eq!(top, px(y));
        }
    }
}

#[test]
fn only_empty_blocks_can_collapse_through_a_float_on_the_other_side() {
    for (clear, height, y, next) in [
        (ClearSide::Left, 0., 0, 0),
        (ClearSide::Both, 0., 13, 34),
        (ClearSide::Left, 5., 13, 40),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(31., 32., FloatSide::Left));
            let mut first = sized(100., 12.);
            first.margin[2] = LengthValue::Px(7.);
            tree.insert(Some(root), first);
            let parent = tree.insert(Some(root), block());
            tree.insert(Some(parent), float(24., 11., FloatSide::Right));
            let mut item = sized(100., height);
            item.clear = clear;
            item.margin[0] = LengthValue::Px(1.);
            item.margin[2] = LengthValue::Px(22.);
            tree.insert(Some(parent), item);
            tree.insert(Some(parent), sized(100., 4.));
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, id, 2);
            assert_eq!(offset.y, px(19));
            assert_eq!(parent.children.get(1).unwrap().offset.y, px(y));
            assert_eq!(parent.children.get(2).unwrap().offset.y, px(next));
        }
    }
}

#[test]
fn a_flow_root_can_clear_an_inherited_float_at_the_collapsed_origin() {
    for (margin, width, right_height, parent_y, child_y) in [
        (10., 90., None, 20, 10),
        (-12., 90., None, -2, 32),
        (10., 90., Some(10.), 20, 10),
        (10., 90., Some(20.), 10, 20),
        (10., 70., Some(20.), 20, 10),
    ] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            tree.insert(Some(root), sized(100., 10.));
            let parent = tree.insert(Some(root), block());
            if let Some(height) = right_height {
                tree.insert(Some(parent), float(30., height, FloatSide::Right));
            }
            let mut item = sized(width, 10.);
            item.display = Display::FlowRoot;
            item.clear = ClearSide::Left;
            item.margin[0] = LengthValue::Px(margin);
            tree.insert(Some(parent), item);
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, id, 2);
            assert_eq!(offset.y, px(parent_y), "margin {margin} width {width}");
            assert_eq!(parent.size.height, px(child_y + 10));
            let child = parent
                .children
                .get(usize::from(right_height.is_some()))
                .unwrap();
            assert_eq!(child.offset.y, px(child_y));
        }
    }
}

#[test]
fn a_margin_that_cancels_at_the_float_top_still_breaks_when_the_box_drops() {
    for (before, wrapper, top) in [(0., -10., -10), (-10., 5., -5)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            let mut first = sized(100., 0.);
            first.margin[2] = LengthValue::Px(before);
            tree.insert(Some(root), first);
            let parent = tree.insert(Some(root), block());
            let mut inner = block();
            inner.margin[0] = LengthValue::Px(wrapper);
            let inner = tree.insert(Some(parent), inner);
            let mut wide = sized(80., 1.);
            wide.display = Display::FlowRoot;
            wide.margin[0] = LengthValue::Px(10.);
            tree.insert(Some(inner), wide);
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, root, 2);
            assert_eq!(offset.y, px(top));
            assert_eq!(parent.size.height, px(1));
        }
    }
}

#[test]
fn a_lost_margin_cannot_pull_a_fitting_flow_root_back_into_the_float() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        tree.insert(Some(root), float(30., 30., FloatSide::Left));
        let mut preceding = sized(100., 0.);
        preceding.margin[2] = LengthValue::Px(-9.);
        tree.insert(Some(root), preceding);
        let parent = tree.insert(Some(root), block());
        let mut wide = block();
        wide.display = Display::FlowRoot;
        wide.size[0] = LengthValue::Px(72.);
        wide.margin[0] = LengthValue::Px(8.);
        let wide = tree.insert(Some(parent), wide);
        let mut leaf = sized(12., 9.);
        leaf.margin[0] = LengthValue::Px(-1.);
        tree.insert(Some(wide), leaf);
        let mut job = session(tree);
        let root = run(&mut job, root, 100, budget).root;
        let (offset, parent) = child(&job, root, 2);
        assert_eq!(offset.y, px(-9));
        assert_eq!(parent.size.height, px(8));
        assert_eq!(parent.children.get(0).unwrap().offset.y, px(0));
    }
}

#[test]
fn clearing_one_side_can_expose_a_taller_float_on_the_other() {
    for (outer, inner) in [(5., 15.), (-10., 20.)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(30., 30., FloatSide::Left));
            tree.insert(Some(root), float(30., 20., FloatSide::Right));
            tree.insert(Some(root), sized(100., 10.));
            let parent = tree.insert(Some(root), block());
            let mut cleared = block();
            cleared.clear = ClearSide::Right;
            cleared.margin[0] = LengthValue::Px(outer);
            let cleared = tree.insert(Some(parent), cleared);
            let mut wide = sized(80., 10.);
            wide.display = Display::FlowRoot;
            wide.margin[0] = LengthValue::Px(inner);
            tree.insert(Some(cleared), wide);
            let mut job = session(tree);
            let root = run(&mut job, root, 100, budget).root;
            let (offset, parent) = child(&job, root, 3);
            assert_eq!(offset.y, px(10));
            assert_eq!(parent.size.height, px(30));
            let inner = parent.children.get(0).unwrap();
            assert_eq!(inner.offset.y, px(10));
            let (offset, wide) = child(&job, inner.fragment, 0);
            assert_eq!(offset.y, px(10));
            assert_eq!(wide.size.height, px(10));
        }
    }
}

#[test]
fn a_float_clears_from_its_place_after_a_negative_margin() {
    for (height, nested) in [(20., false), (30., false), (30., true), (32., true)] {
        for budget in [1, u32::MAX] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            tree.insert(Some(root), float(70., 30., FloatSide::Left));
            let parent = if nested {
                tree.insert(Some(root), block())
            } else {
                root
            };
            let mut before = sized(10., height);
            before.margin[2] = LengthValue::Px(-4.);
            tree.insert(Some(parent), before);
            let mut item = float(20., 20., FloatSide::Left);
            item.clear = ClearSide::Left;
            tree.insert(Some(parent), item);
            let mut job = session(tree);
            let id = run(&mut job, root, 100, budget).root;
            let y = if nested {
                let (at, parent) = child(&job, id, 1);
                at.y + parent.children.get(1).unwrap().offset.y
            } else {
                child(&job, id, 2).0.y
            };
            assert_eq!(y, px(30), "height {height}, nested {nested}");
        }
    }
}
