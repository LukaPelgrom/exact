#![forbid(unsafe_code)]
//! Trees the cold fast path solves inside the root's frame lay out as the general path
//! lays them out, scroll geometry included (LLP 1186, "Cold layout").

#[path = "cold_coverage/browser.rs"]
mod browser;
#[path = "cold_coverage/declined.rs"]
mod declined;
#[path = "cold_coverage/edits.rs"]
mod edits;
#[path = "cold_coverage/heights.rs"]
mod heights;
#[path = "cold_coverage/placement.rs"]
mod placement;
mod support;
#[path = "cold_coverage/widths.rs"]
mod widths;
#[path = "cold_coverage/wrapping.rs"]
mod wrapping;
use exact_layout::*;
use exact_layout_flex::{balanced_flex_factory as flex_factory, general_flex_factory};
use support::{container, flat, item, px};

std::thread_local! {
    static STEPS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// A fast-path frame that counts its steps. The cold path answers without stepping
/// a frame; the general path steps each one it makes.
struct Counted(Box<dyn SolverFrame>);
impl SolverFrame for Counted {
    fn prepare_for_pool(&mut self) -> bool {
        self.0.prepare_for_pool()
    }
    fn recycle(&mut self, node: NodeKey, kind: &QuestionKind) -> bool {
        self.0.recycle(node, kind)
    }
    fn try_answer_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        self.0.try_answer_inline(kind, ctx, budget)
    }
    fn allows_cold_inline_dispatch(&self) -> bool {
        self.0.allows_cold_inline_dispatch()
    }
    fn try_answer_cold_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        self.0.try_answer_cold_inline(kind, ctx, cold, budget)
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        STEPS.with(|s| s.set(s.get() + 1));
        self.0.step(ctx, budget)
    }
}
fn counted(node: NodeKey, q: &QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(Counted(flex_factory(node, q)?)))
}

/// Finishes the turn `job` has begun, either all at once, as a product's synchronous turn
/// does, or one charge at a time.
fn flush(job: &mut LayoutSession, root: NodeKey, whole: bool) {
    let slices = LayoutCheckpoints::default();
    let roots = [(root, ConstraintSpace::default(), Solver::Flex)];
    let mut task = job.txn_revalidate_roots(&roots, &slices);
    if whole {
        slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
    } else {
        loop {
            if let core::task::Poll::Ready(r) = slices.poll(task.as_mut(), &mut Budget::new(1)) {
                break r;
            }
        }
    }
    .unwrap();
    drop(task);
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
}

/// Lays out `tree` from `root` in a transaction, as [`flush`] does.
fn turn(tree: SimpleTree, root: NodeKey, flex: SolverFactory, whole: bool) -> CanonicalTree {
    let block = exact_layout_block::block_factory_with_measured_leaves;
    let mut registry = SolverRegistry::new(block);
    registry.flex = flex;
    registry.register_measured_leaves();
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    job.begin_txn();
    flush(&mut job, root, whole);
    canonicalize_fragment_tree(job.arena(), job.accepted_fragment(root).unwrap())
}

/// A fragment's box, size and children's offsets: a layout without its epochs.
type Shape = (NodeKey, LayoutSize, Vec<LayoutPoint>);

fn shape(f: &Fragment) -> Shape {
    let offsets = f.children.iter().map(|c| c.offset).collect();
    (f.node, f.size, offsets)
}

fn shapes(tree: &CanonicalTree) -> Vec<Shape> {
    tree.fragments.iter().map(shape).collect()
}

/// The fast path's layout in a synchronous turn, the general path's, and whether the
/// cold path answered the whole turn.
fn solve(build: impl Fn() -> (SimpleTree, NodeKey)) -> (CanonicalTree, CanonicalTree, bool) {
    STEPS.with(|s| s.set(0));
    let (tree, root) = build();
    let fast = turn(tree, root, counted, true);
    let inline = STEPS.with(|s| s.get()) == 0;
    let (tree, root) = build();
    (fast, turn(tree, root, general_flex_factory, false), inline)
}

#[test]
fn an_empty_scroll_container_takes_the_fast_path_and_keeps_its_scrollport() {
    let mut cases = 0;
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for overflow in [Overflow::Hidden, Overflow::Auto, Overflow::Visible] {
            for display in [Display::Flex, Display::Block] {
                for sized in [false, true] {
                    let parent = BoxStyle {
                        flex_direction: direction,
                        size: [LengthValue::Px(200.), LengthValue::Px(120.)],
                        ..container()
                    };
                    let empty = BoxStyle {
                        display,
                        overflow: [overflow; 2],
                        padding: [LengthValue::Px(3.); 4],
                        border: LayoutSides {
                            top: px(1.),
                            right: px(2.),
                            bottom: px(1.),
                            left: px(2.),
                        },
                        size: if sized {
                            [LengthValue::Px(40.), LengthValue::Px(30.)]
                        } else {
                            [LengthValue::Auto; 2]
                        },
                        ..Default::default()
                    };
                    let (fast, reference, took_fast) =
                        solve(|| flat(parent.clone(), &[item(50.), empty.clone(), item(20.)]));
                    let case = format!("{direction:?} {overflow:?} {display:?} sized={sized}");
                    assert_eq!(fast, reference, "{case}");
                    assert!(took_fast, "{case}");
                    let scrolls = fast.fragments.iter().filter(|f| f.scroll.is_some()).count();
                    assert_eq!(
                        scrolls,
                        usize::from(overflow != Overflow::Visible),
                        "{case}"
                    );
                    cases += 1;
                }
            }
        }
    }
    assert_eq!(cases, 24);
}

#[test]
fn a_text_that_clips_its_overflow_takes_the_fast_path() {
    // A 200 px text, a scroll container whose automatic minimum is zero, beside a 50 px
    // item in a row or column that grows it, fits it, or shrinks it.
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for overflow in [Overflow::Hidden, Overflow::Auto, Overflow::Clip] {
            for width in [400., 250., 120.] {
                for grow in [0., 1.] {
                    let build = || {
                        let parent = BoxStyle {
                            flex_direction: direction,
                            size: [LengthValue::Px(width), LengthValue::Px(90.)],
                            ..container()
                        };
                        let (mut tree, root) = flat(parent, &[item(50.)]);
                        let text = BoxStyle {
                            display: Display::Block,
                            leaf_sizing: LeafSizing::BlockText,
                            overflow: [overflow; 2],
                            padding: [LengthValue::Px(2.); 4],
                            flex_grow: grow,
                            ..Default::default()
                        };
                        let leaf = tree.insert(Some(root), text);
                        tree.set_measured_leaf(
                            leaf,
                            tree.epoch(leaf),
                            Some(std::rc::Rc::new(Words)),
                        )
                        .unwrap();
                        (tree, root)
                    };
                    let (fast, reference, took_fast) = solve(build);
                    let case = format!("{direction:?} {overflow:?} width {width} grow {grow}");
                    // A column lays the text out before its line, in its probe's space.
                    let seen = |tree: &CanonicalTree| {
                        let rest = tree
                            .fragments
                            .iter()
                            .map(|f| (f.scroll.clone(), f.baselines));
                        (shapes(tree), rest.collect::<Vec<_>>())
                    };
                    assert_eq!(seen(&fast), seen(&reference), "{case}");
                    assert!(took_fast, "{case}");
                    let scrolls = fast.fragments.iter().filter(|f| f.scroll.is_some()).count();
                    assert_eq!(scrolls, usize::from(overflow != Overflow::Clip), "{case}");
                }
            }
        }
    }
}

#[test]
fn a_positioned_text_that_clips_its_overflow_takes_the_fast_path() {
    // A label pinned between two insets, or 90 px wide from one, over a 200 px text.
    for overflow in [Overflow::Hidden, Overflow::Auto, Overflow::Clip] {
        for pinned in [true, false] {
            let build = || {
                let parent = BoxStyle {
                    position: Position::Relative,
                    size: [LengthValue::Px(240.), LengthValue::Px(100.)],
                    ..container()
                };
                let (mut tree, root) = flat(parent, &[item(50.)]);
                let label = BoxStyle {
                    display: Display::Block,
                    leaf_sizing: LeafSizing::BlockText,
                    position: Position::Absolute,
                    overflow: [overflow; 2],
                    inset: [
                        LengthValue::Px(8.),
                        if pinned {
                            LengthValue::Px(12.)
                        } else {
                            LengthValue::Auto
                        },
                        LengthValue::Auto,
                        LengthValue::Px(10.),
                    ],
                    size: [
                        if pinned {
                            LengthValue::Auto
                        } else {
                            LengthValue::Px(90.)
                        },
                        LengthValue::Auto,
                    ],
                    ..Default::default()
                };
                let leaf = tree.insert(Some(root), label);
                tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(std::rc::Rc::new(Words)))
                    .unwrap();
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("{overflow:?} pinned={pinned}");
            assert_eq!(fast, reference, "{case}");
            assert!(took_fast, "{case}");
            let scrolls = fast.fragments.iter().filter(|f| f.scroll.is_some()).count();
            assert_eq!(scrolls, usize::from(overflow != Overflow::Clip), "{case}");
        }
    }
}

#[test]
fn a_childless_flex_container_takes_the_fast_path() {
    for overflow in [Overflow::Visible, Overflow::Hidden] {
        for size in [
            [LengthValue::Auto; 2],
            [LengthValue::Px(30.), LengthValue::Px(10.)],
        ] {
            let style = BoxStyle {
                overflow: [overflow; 2],
                padding: [LengthValue::Px(4.); 4],
                size,
                ..container()
            };
            let (fast, reference, took_fast) = solve(|| flat(style.clone(), &[]));
            assert_eq!(fast, reference, "{overflow:?} {size:?}");
            assert!(took_fast, "{overflow:?} {size:?}");
        }
    }
}

#[test]
fn an_absolute_child_of_a_scroll_container_takes_the_fast_path() {
    let abs = BoxStyle {
        display: Display::Flex,
        position: Position::Absolute,
        inset: [
            LengthValue::Px(5.),
            LengthValue::Px(7.),
            LengthValue::Auto,
            LengthValue::Auto,
        ],
        size: [LengthValue::Px(30.), LengthValue::Px(150.)],
        ..Default::default()
    };
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for overflow in [Overflow::Hidden, Overflow::Auto, Overflow::Visible] {
            for nested in [false, true] {
                let scroller = BoxStyle {
                    flex_direction: direction,
                    position: Position::Relative,
                    overflow: [overflow; 2],
                    size: [LengthValue::Px(120.), LengthValue::Px(100.)],
                    padding: [LengthValue::Px(4.); 4],
                    ..container()
                };
                let build = || {
                    // The outer row has room: a shrinking line is its own case.
                    let outer = BoxStyle {
                        size: [LengthValue::Px(300.), LengthValue::Auto],
                        ..container()
                    };
                    let (mut tree, root) = if nested {
                        flat(outer, &[item(10.)])
                    } else {
                        flat(scroller.clone(), &[item(40.), item(90.)])
                    };
                    let parent = if nested {
                        let inner = tree.insert(Some(root), scroller.clone());
                        tree.insert(Some(inner), item(40.));
                        inner
                    } else {
                        root
                    };
                    tree.insert(Some(parent), abs.clone());
                    (tree, root)
                };
                let (fast, reference, took_fast) = solve(build);
                let case = format!("{direction:?} {overflow:?} nested={nested}");
                assert_eq!(fast, reference, "{case}");
                assert!(took_fast, "{case}");
            }
        }
    }
}

#[test]
fn a_childless_positioned_scroll_container_takes_the_fast_path() {
    // An overlay pinned to its containing block's edges, or sized from two of them.
    for overflow in [Overflow::Hidden, Overflow::Auto, Overflow::Visible] {
        for pinned in [true, false] {
            for display in [Display::Flex, Display::Block] {
                let parent = BoxStyle {
                    position: Position::Relative,
                    size: [LengthValue::Px(200.), LengthValue::Px(120.)],
                    ..container()
                };
                let overlay = BoxStyle {
                    display,
                    position: Position::Absolute,
                    overflow: [overflow; 2],
                    inset: if pinned {
                        [LengthValue::Px(0.); 4]
                    } else {
                        [
                            LengthValue::Px(6.),
                            LengthValue::Auto,
                            LengthValue::Auto,
                            LengthValue::Px(4.),
                        ]
                    },
                    size: if pinned {
                        [LengthValue::Auto; 2]
                    } else {
                        [LengthValue::Px(40.), LengthValue::Px(30.)]
                    },
                    padding: [LengthValue::Px(3.); 4],
                    ..Default::default()
                };
                let (fast, reference, took_fast) =
                    solve(|| flat(parent.clone(), &[item(50.), overlay.clone()]));
                let case = format!("{overflow:?} pinned={pinned} {display:?}");
                assert_eq!(fast, reference, "{case}");
                assert!(took_fast, "{case}");
                let scrolls = fast.fragments.iter().filter(|f| f.scroll.is_some()).count();
                assert_eq!(
                    scrolls,
                    usize::from(overflow != Overflow::Visible),
                    "{case}"
                );
            }
        }
    }
}

#[test]
fn a_positioned_container_shrinks_to_fit_on_the_fast_path() {
    // Two 30 px items: a 60 px max-content width that fits a wide containing block
    // and overflows a narrow one, where the box takes its min-content width.
    let cases = [200., 50.]
        .into_iter()
        .flat_map(|w| [LengthValue::Auto, LengthValue::Px(0.)].map(|min| (w, min)));
    for (width, min) in cases {
        for insets in [[5., f32::NAN], [f32::NAN, 7.]] {
            let side = |v: f32| {
                if v.is_nan() {
                    LengthValue::Auto
                } else {
                    LengthValue::Px(v)
                }
            };
            let parent = BoxStyle {
                position: Position::Relative,
                size: [LengthValue::Px(width), LengthValue::Px(80.)],
                ..container()
            };
            let positioned = BoxStyle {
                display: Display::Flex,
                position: Position::Absolute,
                inset: [
                    LengthValue::Px(3.),
                    side(insets[1]),
                    LengthValue::Auto,
                    side(insets[0]),
                ],
                padding: [LengthValue::Px(2.); 4],
                min_size: [min, LengthValue::Auto],
                ..Default::default()
            };
            let build = || {
                let (mut tree, root) = flat(parent.clone(), &[item(20.)]);
                let abs = tree.insert(Some(root), positioned.clone());
                for _ in 0..2 {
                    tree.insert(
                        Some(abs),
                        BoxStyle {
                            display: Display::Flex,
                            size: [LengthValue::Px(30.), LengthValue::Px(10.)],
                            ..Default::default()
                        },
                    );
                }
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("width {width} min {min:?} insets {insets:?}");
            assert_eq!(fast, reference, "{case}");
            assert!(took_fast, "{case}");
        }
    }
}

#[test]
fn a_zero_basis_item_with_room_for_its_content_takes_the_fast_path() {
    let sized = |w: f32| BoxStyle {
        display: Display::Flex,
        size: [LengthValue::Px(w), LengthValue::Px(10.)],
        ..Default::default()
    };
    let gapped = |direction| BoxStyle {
        display: Display::Flex,
        flex_direction: direction,
        gap: [LengthValue::Px(4.); 2],
        ..Default::default()
    };
    // The item's minimum is 134 px as a column holding a row of 60 + 4 + 70 px, and
    // 218 px as a row of 120 + 4 + 94 px. The content-box row's width less 92 px is left
    // for it: none at 92 px, and at 224 and 308 px 2 px less than a minimum, which a
    // gap decides.
    let cases = [
        (400., [true; 2]),
        (180., [false; 2]),
        (92., [false; 2]),
        (224., [false; 2]),
        (308., [true, false]),
    ];
    for (width, fits) in cases {
        for (direction, fits) in [FlexDirection::Column, FlexDirection::Row]
            .into_iter()
            .zip(fits)
        {
            let row = BoxStyle {
                flex_direction: FlexDirection::Row,
                padding: [LengthValue::Px(6.); 4],
                gap: [LengthValue::Px(12.), LengthValue::Px(0.)],
                align_items: AlignItems::FlexStart,
                size: [LengthValue::Px(width), LengthValue::Auto],
                ..container()
            };
            let item = BoxStyle {
                flex_grow: 1.,
                flex_basis: LengthValue::Px(0.),
                ..gapped(direction)
            };
            let build = || {
                let (mut tree, root) = flat(row.clone(), &[]);
                tree.insert(
                    Some(root),
                    BoxStyle {
                        size: [LengthValue::Px(80.); 2],
                        ..sized(0.)
                    },
                );
                let it = tree.insert(Some(root), item.clone());
                let widths: &[f32] = if direction == FlexDirection::Row {
                    &[120., 94.]
                } else {
                    &[60., 70.]
                };
                let parent = if direction == FlexDirection::Row {
                    it
                } else {
                    tree.insert(Some(it), gapped(FlexDirection::Row))
                };
                for &w in widths {
                    tree.insert(Some(parent), sized(w));
                }
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("width {width} {direction:?}");
            assert_eq!(fast, reference, "{case}");
            assert_eq!(took_fast, fits, "{case}");
        }
    }
}

#[test]
fn a_zero_basis_item_sharing_its_room_keeps_its_minimum() {
    // The column's 120 px minimum against its share of 300 px: 150 px at 1:1, 100 px at
    // 1:2; and alone with a factor below 1, 0.5 of it, 150 px, and 0.3, 90 px.
    for (grow, other, fits) in [
        (1., Some(1.), true),
        (1., Some(2.), false),
        (0.5, None, true),
        (0.3, None, false),
    ] {
        let sized = |w: f32| BoxStyle {
            display: Display::Flex,
            size: [LengthValue::Px(w), LengthValue::Px(10.)],
            ..Default::default()
        };
        let grower = |g: f32| BoxStyle {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            flex_grow: g,
            flex_basis: LengthValue::Px(0.),
            ..Default::default()
        };
        let build = || {
            let row = BoxStyle {
                flex_direction: FlexDirection::Row,
                size: [LengthValue::Px(300.), LengthValue::Auto],
                align_items: AlignItems::FlexStart,
                ..container()
            };
            let (mut tree, root) = flat(row, &[]);
            let col = tree.insert(Some(root), grower(grow));
            tree.insert(Some(col), sized(120.));
            if let Some(other) = other {
                let other = tree.insert(Some(root), grower(other));
                tree.insert(Some(other), sized(10.));
            }
            (tree, root)
        };
        let (fast, reference, took_fast) = solve(build);
        let case = format!("grow {grow} other {other:?}");
        assert_eq!(fast, reference, "{case}");
        assert_eq!(took_fast, fits, "{case}");
    }
}

/// Words of 40 px, 200 px unwrapped, on lines 16 px tall.
struct Words;

impl MeasureLeaf for Words {
    fn natural_block_is_final(&self) -> bool {
        true
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let Some(w) = known[0] else {
            let mut m = LeafMetrics::fixed([px(200.), known[1].unwrap_or(px(16.))]);
            m.contributions[0].min_content = px(40.);
            return Ok(m);
        };
        let fit = (w.raw() / 64 / 40 * 40).max(40);
        let lines = (200 + fit - 1) / fit;
        // A known height is echoed, as the measure contract requires.
        Ok(LeafMetrics::fixed([
            w,
            known[1].unwrap_or(px(16. * lines as f32)),
        ]))
    }
}

#[test]
fn an_unshrinkable_item_contributes_its_min_content_width_to_a_row_minimum() {
    // Text 200 px unwrapped in a zero-basis row item with 120 px of room contributes its
    // 40 px word whether it shrinks or not.
    for shrink in [1., 0.] {
        let build = || {
            let row = BoxStyle {
                flex_direction: FlexDirection::Row,
                size: [LengthValue::Px(120.), LengthValue::Auto],
                align_items: AlignItems::FlexStart,
                ..container()
            };
            let (mut tree, root) = flat(row, &[]);
            let it = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    flex_grow: 1.,
                    flex_basis: LengthValue::Px(0.),
                    ..Default::default()
                },
            );
            let text = tree.insert(
                Some(it),
                BoxStyle {
                    display: Display::Block,
                    leaf_sizing: LeafSizing::BlockText,
                    flex_shrink: shrink,
                    ..Default::default()
                },
            );
            tree.set_measured_leaf(text, tree.epoch(text), Some(std::rc::Rc::new(Words)))
                .unwrap();
            (tree, root)
        };
        let (fast, reference, took_fast) = solve(build);
        assert_eq!(fast, reference, "shrink {shrink}");
        assert!(took_fast, "shrink {shrink}");
    }
}

#[test]
fn a_row_item_with_a_maximum_width_takes_the_fast_path_unless_its_line_shrinks() {
    // An avatar and a bubble of 200 px text, capped at `max` px, in a row of `width` px:
    // a capped bubble's flex base size, which a shrinking line weighs, is unknown.
    let cases = [
        (400., 150., true),
        (400., 300., true),
        (170., 150., false),
        (140., 300., true),
    ];
    for (width, max, fits) in cases {
        for wrapped in [true, false] {
            let build = || {
                let row = BoxStyle {
                    flex_direction: FlexDirection::Row,
                    size: [LengthValue::Px(width), LengthValue::Auto],
                    align_items: AlignItems::FlexStart,
                    ..container()
                };
                let avatar = BoxStyle {
                    display: Display::Flex,
                    size: [LengthValue::Px(40.); 2],
                    flex_shrink: 0.,
                    ..Default::default()
                };
                let (mut tree, root) = flat(row, &[avatar]);
                let text = BoxStyle {
                    display: Display::Block,
                    leaf_sizing: LeafSizing::BlockText,
                    ..Default::default()
                };
                let capped = |style: BoxStyle| BoxStyle {
                    max_size: [LengthValue::Px(max), LengthValue::Auto],
                    ..style
                };
                let leaf = if wrapped {
                    let bubble = BoxStyle {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Column,
                        ..Default::default()
                    };
                    let bubble = tree.insert(Some(root), capped(bubble));
                    tree.insert(Some(bubble), text)
                } else {
                    tree.insert(Some(root), capped(text))
                };
                tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(std::rc::Rc::new(Words)))
                    .unwrap();
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("width {width} max {max} wrapped {wrapped}");
            assert_eq!(fast, reference, "{case}");
            if wrapped {
                assert_eq!(took_fast, fits, "{case}");
            }
        }
    }
}

#[test]
fn a_row_item_with_a_minimum_width_takes_the_fast_path() {
    // An avatar, or a second 200 px text, and a bubble of 200 px text at least `min` px
    // wide, in a row of `width` px. A shrinking line freezes a bubble held at its minimum.
    let cases = [
        (400., 250., true),
        (400., 100., true),
        (220., 250., true),
        (300., 250., false),
        (220., 100., true),
        (150., 100., true),
    ];
    for (width, min, avatar) in cases {
        let build = || {
            let row = BoxStyle {
                flex_direction: FlexDirection::Row,
                size: [LengthValue::Px(width), LengthValue::Auto],
                align_items: AlignItems::FlexStart,
                ..container()
            };
            let (mut tree, root) = flat(row, &[]);
            let text = BoxStyle {
                display: Display::Block,
                leaf_sizing: LeafSizing::BlockText,
                ..Default::default()
            };
            let words = |tree: &mut SimpleTree, leaf: NodeKey| {
                tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(std::rc::Rc::new(Words)))
                    .unwrap();
            };
            if avatar {
                let avatar = BoxStyle {
                    display: Display::Flex,
                    size: [LengthValue::Px(40.); 2],
                    flex_shrink: 0.,
                    ..Default::default()
                };
                tree.insert(Some(root), avatar);
            } else {
                let leaf = tree.insert(Some(root), text.clone());
                words(&mut tree, leaf);
            }
            let bubble = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    min_size: [LengthValue::Px(min), LengthValue::Auto],
                    ..Default::default()
                },
            );
            let leaf = tree.insert(Some(bubble), text);
            words(&mut tree, leaf);
            (tree, root)
        };
        let (fast, reference, took_fast) = solve(build);
        let case = format!("width {width} min {min} avatar {avatar}");
        assert_eq!(fast, reference, "{case}");
        assert!(took_fast, "{case}");
    }
}

#[test]
fn a_column_item_with_a_minimum_height_takes_the_fast_path() {
    // A card whose 30 px content is centred, at least `min` px tall, beside a 50 px item
    // in a column of `height` (or automatic height) that grows it or shrinks it. A growth
    // factor below 1 reads the flex base size, which a card held at its minimum hides.
    for height in [Some(200.), Some(60.), None] {
        for min in [50., 20.] {
            for grow in [0., 0.5, 1.] {
                let build = || {
                    let column = BoxStyle {
                        flex_direction: FlexDirection::Column,
                        size: [
                            LengthValue::Px(120.),
                            height.map_or(LengthValue::Auto, LengthValue::Px),
                        ],
                        ..container()
                    };
                    let (mut tree, root) = flat(column, &[item(50.)]);
                    let card = tree.insert(
                        Some(root),
                        BoxStyle {
                            display: Display::Flex,
                            flex_direction: FlexDirection::Column,
                            justify_content: JustifyContent::Center,
                            min_size: [LengthValue::Auto, LengthValue::Px(min)],
                            flex_grow: grow,
                            ..Default::default()
                        },
                    );
                    tree.insert(Some(card), item(30.));
                    (tree, root)
                };
                let (fast, reference, took_fast) = solve(build);
                let case = format!("height {height:?} min {min} grow {grow}");
                assert_eq!(shapes(&fast), shapes(&reference), "{case}");
                assert!(took_fast || (grow == 0.5 && min == 50.), "{case}");
            }
        }
    }
}

#[test]
fn a_wrapping_row_sized_by_its_content_breaks_where_an_item_takes_negative_room() {
    // A box of -3 px and one of 8 px need 5 px on one line, but the second alone needs 8.
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        for margins in [[-3., 8.], [8., -3.]] {
            let build = || {
                let root = BoxStyle {
                    flex_direction: direction,
                    size: [LengthValue::Px(300.), LengthValue::Px(100.)],
                    ..container()
                };
                let (mut tree, root) = flat(root, &[]);
                let row = BoxStyle {
                    display: Display::Flex,
                    flex_wrap: FlexWrap::Wrap,
                    flex_shrink: 0.,
                    ..Default::default()
                };
                let row = tree.insert(Some(root), row);
                for margin in margins {
                    let mut empty = BoxStyle {
                        display: Display::Flex,
                        ..Default::default()
                    };
                    empty.margin[3] = LengthValue::Px(margin);
                    tree.insert(Some(row), empty);
                }
                (tree, root)
            };
            let (fast, reference, _) = solve(build);
            let case = format!("{direction:?} {margins:?}");
            assert_eq!(shapes(&fast), shapes(&reference), "{case}");
        }
    }
}

#[test]
fn a_column_item_reading_percentages_of_its_height_takes_the_fast_path() {
    // A card sized by its content holds a 20 px box and one that is half as tall as the
    // card or at most as tall, once the card's height is known. In a 300 px column it is;
    // in a column of automatic height the percentages stay automatic.
    let percent = LengthValue::Percent;
    let cases = [LengthValue::Px(300.), LengthValue::Auto]
        .into_iter()
        .flat_map(|h| {
            [
                (h, percent(0.5), LengthValue::Auto),
                (h, LengthValue::Auto, percent(0.4)),
            ]
        });
    for (height, size, max) in cases {
        let build = || {
            let column = |height| BoxStyle {
                flex_direction: FlexDirection::Column,
                size: [LengthValue::Px(120.), height],
                ..container()
            };
            let (mut tree, root) = flat(column(height), &[item(50.)]);
            let card = tree.insert(Some(root), column(LengthValue::Auto));
            let fixed = |size, max| BoxStyle {
                flex_shrink: 0.,
                size: [LengthValue::Auto, size],
                max_size: [LengthValue::Auto, max],
                ..column(size)
            };
            tree.insert(Some(card), fixed(LengthValue::Px(20.), LengthValue::Auto));
            let reader = tree.insert(Some(card), fixed(size, max));
            tree.insert(Some(reader), fixed(LengthValue::Px(30.), LengthValue::Auto));
            (tree, root)
        };
        let (fast, reference, took_fast) = solve(build);
        let case = format!("column {height:?} item {size:?} at most {max:?}");
        assert_eq!(shapes(&fast), shapes(&reference), "{case}");
        assert!(took_fast || max != LengthValue::Auto, "{case}");
    }
}

#[test]
fn a_text_wraps_at_a_maximum_narrower_than_its_line() {
    // 200 px of text, or a column holding it, at most 90 px wide in a column that a row
    // sizes at max-content.
    for nested in [false, true] {
        let build = || {
            let column = |max| BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                max_size: [max, LengthValue::Auto],
                ..Default::default()
            };
            let (mut tree, root) = flat(container(), &[column(LengthValue::Auto)]);
            let mut parent = tree.children(root)[0];
            let capped = LengthValue::Px(90.);
            if nested {
                parent = tree.insert(Some(parent), column(capped));
            }
            let text = BoxStyle {
                display: Display::Block,
                leaf_sizing: LeafSizing::BlockText,
                max_size: [capped, LengthValue::Auto],
                ..Default::default()
            };
            let text = tree.insert(Some(parent), text);
            tree.set_measured_leaf(text, tree.epoch(text), Some(std::rc::Rc::new(Words)))
                .unwrap();
            (tree, root)
        };
        let (fast, reference, _) = solve(build);
        assert_eq!(shapes(&fast), shapes(&reference), "nested {nested}");
    }
}

#[test]
fn a_capped_item_flexes_from_its_flex_base_size() {
    // Two 200 px texts with no minimum, the first in a bubble capped at 150 px. Sharing
    // 260 px, weighed by their 200 px flex base sizes, each is 130 px. A line with room
    // freezes the bubble at its maximum before it shares the room out.
    let build = |width: f32, grow: f32| {
        let row = BoxStyle {
            flex_direction: FlexDirection::Row,
            size: [LengthValue::Px(width), LengthValue::Auto],
            align_items: AlignItems::FlexStart,
            ..container()
        };
        let (mut tree, root) = flat(row, &[]);
        let unbounded = |style: BoxStyle| BoxStyle {
            min_size: [LengthValue::Px(0.), LengthValue::Auto],
            ..style
        };
        let text = unbounded(BoxStyle {
            display: Display::Block,
            leaf_sizing: LeafSizing::BlockText,
            ..Default::default()
        });
        let bubble = tree.insert(
            Some(root),
            unbounded(BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                flex_grow: grow,
                max_size: [LengthValue::Px(150.), LengthValue::Auto],
                ..Default::default()
            }),
        );
        for (parent, grow) in [(bubble, 0.), (root, grow)] {
            let leaf = tree.insert(
                Some(parent),
                BoxStyle {
                    flex_grow: grow,
                    ..text.clone()
                },
            );
            tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(std::rc::Rc::new(Words)))
                .unwrap();
        }
        (tree, root)
    };
    for (width, grow) in [
        (260., 0.),
        (260., 0.5),
        (500., 0.),
        (500., 0.25),
        (500., 1.),
    ] {
        let (fast, reference, _) = solve(|| build(width, grow));
        assert_eq!(shapes(&fast), shapes(&reference), "{width} px, grow {grow}");
    }
}

#[test]
fn a_row_item_reading_percentages_of_its_width_takes_the_fast_path() {
    // A bubble holds text and a wrapping row of three 40 px chips. Capped at 60% of a
    // 400 px row, it holds them on one line of 128 px; of a 150 px row, its 90 px wraps
    // the text and the chips. The chips are capped at 100% of the bubble, or the bubble
    // is not capped and only they read a percentage.
    let percent = LengthValue::Percent;
    let cases = [400., 150.].into_iter().flat_map(|w| {
        [
            (percent(0.6), LengthValue::Auto),
            (percent(0.6), percent(1.)),
            (LengthValue::Auto, percent(1.)),
        ]
        .map(|(bubble, chips)| (w, bubble, chips))
    });
    for (width, bubble_max, chips_max) in cases {
        let build = || {
            let row = BoxStyle {
                flex_direction: FlexDirection::Row,
                size: [LengthValue::Px(width), LengthValue::Auto],
                align_items: AlignItems::FlexStart,
                ..container()
            };
            let (mut tree, root) = flat(row, &[]);
            let bubble = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    max_size: [bubble_max, LengthValue::Auto],
                    ..Default::default()
                },
            );
            let text = tree.insert(
                Some(bubble),
                BoxStyle {
                    display: Display::Block,
                    leaf_sizing: LeafSizing::BlockText,
                    ..Default::default()
                },
            );
            tree.set_measured_leaf(text, tree.epoch(text), Some(std::rc::Rc::new(Words)))
                .unwrap();
            let chips = tree.insert(
                Some(bubble),
                BoxStyle {
                    display: Display::Flex,
                    flex_wrap: FlexWrap::Wrap,
                    gap: [LengthValue::Px(4.); 2],
                    max_size: [chips_max, LengthValue::Auto],
                    ..Default::default()
                },
            );
            for _ in 0..3 {
                tree.insert(
                    Some(chips),
                    BoxStyle {
                        display: Display::Flex,
                        size: [LengthValue::Px(40.), LengthValue::Px(20.)],
                        ..Default::default()
                    },
                );
            }
            (tree, root)
        };
        let (fast, reference, took_fast) = solve(build);
        let case = format!("width {width} bubble {bubble_max:?} chips {chips_max:?}");
        assert_eq!(fast, reference, "{case}");
        assert!(took_fast, "{case}");
    }
}

#[test]
fn a_column_item_of_fixed_width_takes_its_content_height_on_the_fast_path() {
    // A 100 px box in a column wraps its 200 px of text on two lines.
    for align in [
        AlignItems::Stretch,
        AlignItems::FlexStart,
        AlignItems::Center,
    ] {
        let build = || {
            let column = BoxStyle {
                flex_direction: FlexDirection::Column,
                size: [LengthValue::Px(300.), LengthValue::Auto],
                align_items: align,
                ..container()
            };
            let (mut tree, root) = flat(column, &[]);
            let boxed = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    size: [LengthValue::Px(100.), LengthValue::Auto],
                    ..Default::default()
                },
            );
            let text = tree.insert(
                Some(boxed),
                BoxStyle {
                    display: Display::Block,
                    leaf_sizing: LeafSizing::BlockText,
                    ..Default::default()
                },
            );
            tree.set_measured_leaf(text, tree.epoch(text), Some(std::rc::Rc::new(Words)))
                .unwrap();
            (tree, root)
        };
        let (fast, reference, took_fast) = solve(build);
        // An item laid out before its line keeps the space it was laid out in.
        assert_eq!(shapes(&fast), shapes(&reference), "{align:?}");
        assert!(took_fast, "{align:?}");
    }
}

#[test]
fn a_growing_column_item_sized_by_its_content_takes_the_fast_path() {
    // A box of 200 px text over a 50 px box grows to fill a column 300 px tall, or the
    // column's content when its height is automatic; a column 60 px tall shrinks it.
    let heights = [
        LengthValue::Px(300.),
        LengthValue::Auto,
        LengthValue::Px(60.),
    ];
    for (height, min) in heights
        .into_iter()
        .flat_map(|h| [(h, LengthValue::Auto), (h, LengthValue::Px(0.))])
    {
        for width in [300., 120.] {
            let build = || {
                let column = BoxStyle {
                    flex_direction: FlexDirection::Column,
                    size: [LengthValue::Px(width), height],
                    ..container()
                };
                let fixed = BoxStyle {
                    display: Display::Flex,
                    size: [LengthValue::Auto, LengthValue::Px(50.)],
                    ..Default::default()
                };
                let (mut tree, root) = flat(column, &[]);
                let grower = tree.insert(
                    Some(root),
                    BoxStyle {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.,
                        min_size: [LengthValue::Auto, min],
                        ..Default::default()
                    },
                );
                tree.insert(Some(root), fixed);
                let text = tree.insert(
                    Some(grower),
                    BoxStyle {
                        display: Display::Block,
                        leaf_sizing: LeafSizing::BlockText,
                        ..Default::default()
                    },
                );
                tree.set_measured_leaf(text, tree.epoch(text), Some(std::rc::Rc::new(Words)))
                    .unwrap();
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("height {height:?} min {min:?} width {width}");
            assert_eq!(shapes(&fast), shapes(&reference), "{case}");
            assert!(took_fast || height == LengthValue::Px(60.), "{case}");
        }
    }
}

#[test]
fn a_column_item_that_is_not_stretched_fits_its_content_on_the_fast_path() {
    // A box holding a 60 px box and 200 px of text, at the start, centre or end of a
    // column 300 px wide, or of one 150 px wide, where the text wraps.
    for width in [300., 150.] {
        for align in [
            AlignItems::FlexStart,
            AlignItems::Center,
            AlignItems::FlexEnd,
        ] {
            let build = || {
                let column = BoxStyle {
                    flex_direction: FlexDirection::Column,
                    size: [LengthValue::Px(width), LengthValue::Auto],
                    align_items: align,
                    ..container()
                };
                let (mut tree, root) = flat(column, &[]);
                let boxed = tree.insert(
                    Some(root),
                    BoxStyle {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Column,
                        padding: [LengthValue::Px(4.); 4],
                        ..Default::default()
                    },
                );
                tree.insert(
                    Some(boxed),
                    BoxStyle {
                        display: Display::Flex,
                        size: [LengthValue::Px(60.), LengthValue::Px(10.)],
                        ..Default::default()
                    },
                );
                let text = tree.insert(
                    Some(boxed),
                    BoxStyle {
                        display: Display::Block,
                        leaf_sizing: LeafSizing::BlockText,
                        ..Default::default()
                    },
                );
                tree.set_measured_leaf(text, tree.epoch(text), Some(std::rc::Rc::new(Words)))
                    .unwrap();
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("width {width} {align:?}");
            assert_eq!(shapes(&fast), shapes(&reference), "{case}");
            assert!(took_fast, "{case}");
        }
    }
}

#[test]
fn a_column_sized_at_max_content_lays_out_its_growing_items_on_the_fast_path() {
    // A column 200 px tall in a row has the width of its widest item: a 90 px box, or
    // its text; the box holding the text grows from its content or from zero, and its
    // siblings stretch or not.
    for align in [AlignItems::Stretch, AlignItems::FlexStart] {
        for (text, basis) in [false, true]
            .into_iter()
            .flat_map(|t| [(t, LengthValue::Auto), (t, LengthValue::Px(0.))])
        {
            let build = || {
                let row = BoxStyle {
                    flex_direction: FlexDirection::Row,
                    size: [LengthValue::Px(400.), LengthValue::Px(200.)],
                    align_items: AlignItems::FlexStart,
                    ..container()
                };
                let (mut tree, root) = flat(row, &[]);
                let column = tree.insert(
                    Some(root),
                    BoxStyle {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Column,
                        size: [LengthValue::Auto, LengthValue::Px(200.)],
                        align_items: align,
                        min_size: [LengthValue::Px(0.); 2],
                        flex_shrink: 0.,
                        ..Default::default()
                    },
                );
                let grower = tree.insert(
                    Some(column),
                    BoxStyle {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.,
                        flex_basis: basis,
                        min_size: [LengthValue::Px(0.); 2],
                        ..Default::default()
                    },
                );
                tree.insert(
                    Some(column),
                    BoxStyle {
                        display: Display::Flex,
                        size: [LengthValue::Px(90.), LengthValue::Px(20.)],
                        ..Default::default()
                    },
                );
                let inner = BoxStyle {
                    display: Display::Flex,
                    size: [LengthValue::Px(30.), LengthValue::Px(20.)],
                    ..Default::default()
                };
                if text {
                    let leaf = tree.insert(
                        Some(grower),
                        BoxStyle {
                            display: Display::Block,
                            leaf_sizing: LeafSizing::BlockText,
                            ..Default::default()
                        },
                    );
                    tree.set_measured_leaf(leaf, tree.epoch(leaf), Some(std::rc::Rc::new(Words)))
                        .unwrap();
                } else {
                    tree.insert(Some(grower), inner);
                }
                (tree, root)
            };
            let (fast, reference, took_fast) = solve(build);
            let case = format!("{align:?} text {text} basis {basis:?}");
            assert_eq!(shapes(&fast), shapes(&reference), "{case}");
            assert!(took_fast, "{case}");
        }
    }
}

#[test]
fn a_stretched_item_whose_only_grower_has_a_zero_percent_basis_keeps_its_layout() {
    // Two columns wrap onto lines of their own. Each stretches to the height it already
    // has, which becomes definite: a `0%` basis then stops being its content height, and
    // a percentage height below the grower starts to resolve.
    for (min, max) in [(0., None), (100., None), (0., Some(50.))] {
        for (basis, second) in [(0., 0.), (0., 1.), (0.5, 0.)] {
            for (content, inner) in [
                (20., LengthValue::Auto),
                (80., LengthValue::Auto),
                (20., LengthValue::Percent(0.5)),
            ] {
                let build = || {
                    let row = BoxStyle {
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        ..container()
                    };
                    let (mut tree, root) = flat(row, &[]);
                    let boxed = |basis, grow, height| BoxStyle {
                        display: Display::Flex,
                        flex_direction: FlexDirection::Column,
                        flex_basis: basis,
                        flex_grow: grow,
                        size: [LengthValue::Auto, height],
                        min_size: [LengthValue::Px(0.); 2],
                        ..Default::default()
                    };
                    for _ in 0..2 {
                        let mut style = boxed(LengthValue::Percent(0.), 1., LengthValue::Auto);
                        style.min_size = [LengthValue::Px(80.), LengthValue::Px(min)];
                        style.max_size[1] = max.map_or(LengthValue::Auto, LengthValue::Px);
                        let column = tree.insert(Some(root), style);
                        let px = LengthValue::Px;
                        tree.insert(Some(column), boxed(px(30.), second, LengthValue::Auto));
                        let grower = boxed(LengthValue::Percent(basis), 1., LengthValue::Auto);
                        let grower = tree.insert(Some(column), grower);
                        let content =
                            tree.insert(Some(grower), boxed(LengthValue::Auto, 0., px(content)));
                        tree.insert(Some(content), boxed(LengthValue::Auto, 0., inner));
                        tree.insert(Some(grower), boxed(LengthValue::Auto, 0., inner));
                    }
                    (tree, root)
                };
                let (fast, reference, _) = solve(build);
                let case = format!("{min} {max:?} {basis} {second} {content} {inner:?}");
                assert_eq!(shapes(&fast), shapes(&reference), "{case}");
            }
        }
    }
}

#[test]
fn a_scrolling_block_item_takes_the_fast_path_with_its_block_content() {
    // A block that scrolls fills a column. It holds a box narrower or wider than itself,
    // placed by its margins, and a row whose block item shrinks to a flex box, under a
    // positioned block that does.
    let [auto, px] = [LengthValue::Auto, LengthValue::Px(10.)];
    for margins in [[auto, auto], [auto, px], [px, auto], [px, px]] {
        for width in [LengthValue::Px(120.), LengthValue::Px(400.), auto] {
            for overflow in [Overflow::Auto, Overflow::Visible] {
                let build = || {
                    let column = BoxStyle {
                        flex_direction: FlexDirection::Column,
                        size: [LengthValue::Px(300.), LengthValue::Px(100.)],
                        ..container()
                    };
                    let (mut tree, root) = flat(column, &[item(10.)]);
                    let block = |f: &dyn Fn(&mut BoxStyle)| {
                        let mut s = BoxStyle {
                            display: Display::Block,
                            ..Default::default()
                        };
                        f(&mut s);
                        s
                    };
                    let scroller = tree.insert(
                        Some(root),
                        block(&|s| {
                            s.flex_grow = 1.;
                            s.flex_basis = LengthValue::Percent(0.);
                            s.min_size[1] = LengthValue::Px(0.);
                            s.overflow = [overflow; 2];
                            s.padding = [LengthValue::Px(3.); 4];
                        }),
                    );
                    let sized =
                        |w, h| block(&|s| s.size = [LengthValue::Px(w), LengthValue::Px(h)]);
                    let placed = tree.insert(
                        Some(scroller),
                        block(&|s| {
                            s.size[0] = width;
                            s.margin = [auto, margins[1], auto, margins[0]];
                        }),
                    );
                    tree.insert(Some(placed), sized(50., 80.));
                    let mut row = sized(200., 60.);
                    row.display = Display::Flex;
                    row.position = Position::Relative;
                    let row = tree.insert(Some(scroller), row);
                    let shrunk = tree.insert(Some(row), block(&|_| ()));
                    tree.insert(Some(shrunk), sized(70., 20.));
                    let badge = tree.insert(
                        Some(row),
                        block(&|s| {
                            s.position = Position::Absolute;
                            s.inset[1] = LengthValue::Px(5.);
                            s.inset[2] = LengthValue::Px(5.);
                        }),
                    );
                    tree.insert(Some(badge), sized(24., 24.));
                    (tree, root)
                };
                let (fast, reference, took_fast) = solve(build);
                let case = format!("{margins:?} {width:?} {overflow:?}");
                assert_eq!(shapes(&fast), shapes(&reference), "{case}");
                let scrolls = |t: &CanonicalTree| {
                    let scrolls = t.fragments.iter().map(|f| (f.scroll.clone(), f.overflow));
                    scrolls.collect::<Vec<_>>()
                };
                assert_eq!(scrolls(&fast), scrolls(&reference), "{case}");
                assert!(took_fast, "{case}");
            }
        }
    }
}

#[test]
fn a_block_with_a_width_shrinks_to_its_content() {
    // A 90 px block that may shrink, in a 30 px row, is as narrow as the row or as its
    // `content` px child, whichever is wider (CSS Flexbox 1 §4.5).
    for content in [10., 50., 120.] {
        let build = || {
            let row = BoxStyle {
                size: [LengthValue::Px(30.), LengthValue::Auto],
                ..container()
            };
            let (mut tree, root) = flat(row, &[]);
            let sized = |width| BoxStyle {
                display: Display::Block,
                size: [LengthValue::Px(width), LengthValue::Auto],
                ..Default::default()
            };
            let block = tree.insert(Some(root), sized(90.));
            tree.insert(Some(block), sized(content));
            (tree, root)
        };
        let (fast, reference, took_fast) = solve(build);
        assert_eq!(shapes(&fast), shapes(&reference), "content {content}");
        assert!(took_fast, "content {content}");
    }
}
