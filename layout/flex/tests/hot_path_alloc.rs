//! Allocation and wall-time benchmarks for simple flex containers.
use exact_layout::*;
use exact_layout_flex::{balanced_flex_factory, general_flex_factory};

#[path = "../../api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

fn px(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n * 64)
}

fn build_flex(count: usize, column: bool) -> (SimpleTree, NodeKey) {
    let mut tree = SimpleTree::default();
    let mut flex = BoxStyle::default();
    flex.display = Display::Flex;
    flex.flex_direction = if column {
        FlexDirection::Column
    } else {
        FlexDirection::Row
    };
    flex.gap = [LengthValue::Px(4.0), LengthValue::Px(4.0)];
    flex.padding = [LengthValue::Px(8.0); 4];
    let root = tree.insert(None, flex);
    for i in 0..count {
        let mut child = BoxStyle::default();
        child.display = Display::Block;
        child.size[0] = LengthValue::Px(if column {
            200.0
        } else {
            20.0 + (i % 3) as f32 * 4.0
        });
        child.size[1] = LengthValue::Px(22.0 + (i % 4) as f32 * 2.0);
        if i % 5 == 0 {
            child.flex_grow = 1.0;
        }
        tree.insert(Some(root), child);
    }
    (tree, root)
}

fn make_registry(general: bool) -> SolverRegistry {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory);
    if general {
        reg.flex = general_flex_factory;
    } else {
        reg.flex = balanced_flex_factory;
    }
    reg
}

fn solve_once(tree: SimpleTree, root: NodeKey, general: bool) -> CanonicalTree {
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(general));
    let sp = ConstraintSpace {
        available: [Available::Definite(px(900)), Available::MaxContent],
        ..Default::default()
    };
    job.start(root, sp, Solver::Flex).unwrap();
    let id = match job.step(&mut Budget::new(u32::MAX)) {
        Poll::Done(res) => res.root,
        other => panic!("unexpected poll {other:?}"),
    };
    canonicalize_fragment_tree(job.arena(), id)
}

#[test]
fn simple_flex_medium_counts_match_general() {
    for count in [17, 24, 32, 33, 48, 64, 65] {
        for column in [false, true] {
            let (t1, r1) = build_flex(count, column);
            let (t2, r2) = build_flex(count, column);
            assert_eq!(
                solve_once(t1, r1, false),
                solve_once(t2, r2, true),
                "parity mismatch count={count} column={column}"
            );
        }
    }
}

fn wrap_allocations(count: i32, wrap: FlexWrap, width: i32) -> (usize, usize) {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            flex_wrap: wrap,
            ..Default::default()
        },
    );
    for _ in 0..count {
        tree.insert(
            Some(root),
            BoxStyle {
                size: [LengthValue::Px(20.), LengthValue::Px(10.)],
                ..Default::default()
            },
        );
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(true));
    let mut layout = |width| {
        let space = ConstraintSpace {
            available: [Available::Definite(px(width)), Available::MaxContent],
            ..Default::default()
        };
        job.start(root, space, Solver::Flex).unwrap();
        let Poll::Done(result) = job.step(&mut Budget::new(u32::MAX)) else {
            panic!("incomplete layout");
        };
        let per_line = width / 20;
        let lines = (count + per_line - 1) / per_line;
        assert_eq!(job.arena().get(result.root).size.height, px(10 * lines));
    };
    // Fit every item on the final resize to exercise the deepest break search.
    let cold = measure(|| layout(width)).1;
    let warm = measure(|| (width + 1..width + 20).chain([20 * count]).for_each(layout)).1;
    (cold, warm)
}

#[test]
fn balanced_wrapping_skips_a_single_item_and_reuses_the_search() {
    for count in [1, 24, 48] {
        let (cold, warm) = wrap_allocations(count, FlexWrap::BalanceReverse, 120);
        let (ordinary, resized) = wrap_allocations(count, FlexWrap::WrapReverse, 120);
        if count == 1 {
            assert!(cold <= ordinary, "balanced {cold}, ordinary {ordinary}");
        }
        assert!(
            warm <= resized,
            "{count} items, balanced {warm}, ordinary {resized}"
        );
    }
}

#[test]
fn the_line_buffer_is_reused_up_to_seventeen_lines() {
    for wrap in [FlexWrap::WrapReverse, FlexWrap::BalanceReverse] {
        for (count, reused) in [(10, true), (17, true), (18, false)] {
            let (_, few) = wrap_allocations(count, wrap, 40);
            let (_, resized) = wrap_allocations(count, wrap, 20);
            assert_eq!(
                resized <= few,
                reused,
                "{wrap:?}, {count} lines {resized}, half as many {few}"
            );
        }
    }
}

/// A column at its start asks a row without a width of its own for its content's.
#[test]
fn a_frame_that_answered_a_width_question_keeps_its_lists() {
    let allocations = |width| {
        let mut tree = SimpleTree::default();
        let column = BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Start,
            ..Default::default()
        };
        let root = tree.insert(None, column);
        let row = BoxStyle {
            display: Display::Flex,
            size: [width, LengthValue::Auto],
            ..Default::default()
        };
        let row = tree.insert(Some(root), row);
        for _ in 0..3 {
            let item = BoxStyle {
                size: [LengthValue::Px(10.); 2],
                ..Default::default()
            };
            tree.insert(Some(row), item);
        }
        let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(true));
        // No answer holds in another environment.
        let mut layout = |env| {
            let space = ConstraintSpace {
                available: [Available::Definite(px(100)), Available::MaxContent],
                env: EnvRevision(env),
                ..Default::default()
            };
            job.start(root, space, Solver::Flex).unwrap();
            let poll = job.step(&mut Budget::new(u32::MAX));
            assert!(matches!(poll, Poll::Done(_)));
        };
        (1..3).for_each(&mut layout);
        measure(|| layout(3)).1
    };
    let asked = allocations(LengthValue::Auto);
    // One for the question itself.
    assert_eq!(asked, allocations(LengthValue::Px(50.)) + 1);
}

#[test]
#[ignore = "release measurement"]
fn bench_simple_flex_medium_allocs() {
    for (label, count, column, iters, limit) in [
        ("flex_row_24items", 24, false, 500, 10),
        ("flex_col_32items", 32, true, 500, 7),
        ("flex_row_48items", 48, false, 400, 16),
        ("flex_col_64items", 64, true, 400, 11),
    ] {
        let (tree, root) = build_flex(count, column);
        let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(false));
        let warm = ConstraintSpace {
            available: [Available::Definite(px(900)), Available::MaxContent],
            ..Default::default()
        };
        job.start(root, warm, Solver::Flex).unwrap();
        let _ = job.step(&mut Budget::new(u32::MAX));

        let (_, allocs, bytes, ns) = measure(|| {
            let mut acc = 0i32;
            for i in 0..iters {
                let w = 800 + ((i % 16) as i32) * 10;
                let sp = ConstraintSpace {
                    available: [Available::Definite(px(w)), Available::MaxContent],
                    ..Default::default()
                };
                job.start(root, sp, Solver::Flex).unwrap();
                let id = match job.step(&mut Budget::new(u32::MAX)) {
                    Poll::Done(res) => res.root,
                    other => panic!("unexpected poll {other:?}"),
                };
                acc = acc.wrapping_add(job.arena().get(id).size.height.raw());
            }
            acc
        });
        println!(
            "BENCH {label}: iters={iters} total_us={:.1} per_iter_us={:.2} allocs/iter={:.2} bytes/iter={:.1}",
            ns as f64 / 1000.0,
            ns as f64 / iters as f64 / 1000.0,
            allocs as f64 / iters as f64,
            bytes as f64 / iters as f64,
        );
        assert!(allocs <= iters * limit, "{label} used {allocs} allocations");
    }
}

#[test]
fn paint_order_preserves_flex_order_stacking_contexts_and_overflow_clip() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            size: [LengthValue::Px(300.0), LengthValue::Px(200.0)],
            overflow: [Overflow::Hidden, Overflow::Hidden],
            ..Default::default()
        },
    );
    let mut item = |order, position| {
        tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                size: [LengthValue::Px(120.0), LengthValue::Px(60.0)],
                flex_shrink: 0.,
                order,
                position,
                ..Default::default()
            },
        )
    };
    let late = item(5, Position::Static);
    let early = item(-2, Position::Static);
    let neg_z = item(0, Position::Relative);
    let pos_z = item(0, Position::Relative);
    // Absolute child ignores CSS `order` per Flexbox §4.1 and stays at order 0.
    let abs_item = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [LengthValue::Px(80.0), LengthValue::Px(40.0)],
            position: Position::Absolute,
            order: -10,
            ..Default::default()
        },
    );
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(false));
    let space = ConstraintSpace::root(
        [
            Available::Definite(LayoutUnit::from_raw(300 * 64)),
            Available::Definite(LayoutUnit::from_raw(200 * 64)),
        ],
        EnvRevision(0),
    );
    job.start(root, space, Solver::Flex).unwrap();
    assert!(matches!(
        job.step(&mut Budget::new(u32::MAX)),
        Poll::Done(_)
    ));

    let paint = |isolate| {
        job.paint_order(|node| PaintStyle {
            z_index: if node == neg_z {
                Some(-1)
            } else if node == pos_z {
                Some(4)
            } else {
                None
            },
            isolates: isolate && node == root,
        })
        .unwrap()
    };
    let ordered = paint(false);
    let nodes: Vec<_> = ordered.iter().map(|f| f.node).collect();
    assert_eq!(nodes, [neg_z, root, early, late, abs_item, pos_z]);
    let clipped = ordered.iter().find(|f| f.node == late).unwrap();
    assert_eq!(clipped.bounds.height, LayoutUnit::from_raw(60 * 64));
    assert_eq!(clipped.visible_bounds.height, LayoutUnit::from_raw(20 * 64));

    let isolated = paint(true);
    let iso_nodes: Vec<NodeKey> = isolated.iter().map(|f| f.node).collect();
    assert_eq!(iso_nodes, vec![root, neg_z, early, late, abs_item, pos_z]);
}

#[test]
fn paint_allocations_stay_below_one_per_box() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            ..Default::default()
        },
    );
    for _ in 0..128 {
        tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Block,
                size: [LengthValue::Px(10.), LengthValue::Px(10.)],
                ..Default::default()
            },
        );
    }
    let mut job = LayoutReleases::default().into_job(1, 1, tree, make_registry(false));
    let space = ConstraintSpace::root([Available::MaxContent; 2], EnvRevision(0));
    job.start(root, space, Solver::Flex).unwrap();
    assert!(matches!(
        job.step(&mut Budget::new(u32::MAX)),
        Poll::Done(_)
    ));
    let (boxes, calls, bytes, _) = measure(|| job.paint_order(|_| PaintStyle::default()).unwrap());
    assert_eq!(boxes.len(), 129);
    println!("paint {calls} allocations, {bytes} bytes");
    assert!(calls < 64, "{calls} allocations for {} boxes", boxes.len());
}
