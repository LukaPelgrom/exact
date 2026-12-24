//! Edits and resizes of trees the cold path laid out give a fresh layout.

use super::*;

/// Lays out `tree` from `root` in a synchronous turn, sets one box's style in each turn
/// after it, and returns the last turn's layout.
fn relaid(tree: SimpleTree, root: NodeKey, edits: &[(NodeKey, BoxStyle)]) -> Vec<Shape> {
    relaid_by(flex_factory, true, tree, root, edits)
}

/// As [`relaid`], by the solver `flex` makes, each turn finished as [`flush`] does.
pub(super) fn relaid_by(
    flex: SolverFactory,
    whole: bool,
    tree: SimpleTree,
    root: NodeKey,
    edits: &[(NodeKey, BoxStyle)],
) -> Vec<Shape> {
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.flex = flex;
    registry.register_measured_leaves();
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    for edit in core::iter::once(None).chain(edits.iter().map(Some)) {
        job.begin_txn();
        if let Some((node, style)) = edit {
            job.txn_set_style(*node, style.clone());
        }
        flush(&mut job, root, whole);
    }
    let mut shapes = vec![];
    published(&job, job.accepted_fragment(root).unwrap(), &mut shapes);
    shapes
}

/// Appends the published layout under `fragment` in the order of [`shapes`]. An edit can
/// replace a child whose parent's fragment still names the old one.
fn published(job: &LayoutSession, fragment: FragmentId, out: &mut Vec<Shape>) {
    let fragment = job.published_child(fragment);
    let (own, children) = job.arena().with(fragment, |f| {
        let children: Vec<_> = f.children.iter().map(|c| c.fragment).collect();
        (shape(f), children)
    });
    for child in children {
        published(job, child, out);
    }
    out.push(own);
}

#[test]
fn a_shrunk_positioned_container_follows_its_content_after_an_edit() {
    let parent = BoxStyle {
        position: Position::Relative,
        size: [LengthValue::Px(200.), LengthValue::Px(80.)],
        ..container()
    };
    let positioned = BoxStyle {
        display: Display::Flex,
        position: Position::Absolute,
        inset: [
            LengthValue::Px(3.),
            LengthValue::Auto,
            LengthValue::Auto,
            LengthValue::Px(5.),
        ],
        ..Default::default()
    };
    let inner = |width: f32| BoxStyle {
        display: Display::Flex,
        size: [LengthValue::Px(width), LengthValue::Px(10.)],
        ..Default::default()
    };
    for (before, after) in [(30., 10.), (30., 60.)] {
        let build = |width| {
            let (mut tree, root) = flat(parent.clone(), &[item(20.)]);
            let abs = tree.insert(Some(root), positioned.clone());
            let edited = tree.insert(Some(abs), inner(width));
            tree.insert(Some(abs), inner(30.));
            (tree, root, edited)
        };
        let (tree, root, edited) = build(before);
        let edited_layout = relaid(tree, root, &[(edited, inner(after))]);
        let (tree, root, _) = build(after);
        let fresh = turn(tree, root, general_flex_factory, false);
        assert_eq!(edited_layout, shapes(&fresh), "{before} -> {after}");
    }
}

#[test]
fn a_resize_keeps_an_edit_its_parent_held() {
    // An edit moves the content of a 50 px box, whose parent keeps its placement. The
    // resize after it lays out the boxes above from their earlier fragments.
    let root_style = |width| BoxStyle {
        flex_direction: FlexDirection::Row,
        size: [LengthValue::Px(width), LengthValue::Px(100.)],
        align_items: AlignItems::Center,
        ..container()
    };
    let boxed = |justify| BoxStyle {
        size: [LengthValue::Px(50.), LengthValue::Px(20.)],
        justify_content: justify,
        ..container()
    };
    let build = |justify, width| {
        let (mut tree, root) = flat(root_style(width), &[]);
        let outer = tree.insert(Some(root), boxed(JustifyContent::FlexStart));
        let inner = tree.insert(Some(outer), boxed(JustifyContent::FlexStart));
        let edited = tree.insert(Some(inner), boxed(justify));
        tree.insert(Some(edited), item(10.));
        (tree, root, edited)
    };
    let (tree, root, edited) = build(JustifyContent::FlexStart, 300.);
    let edits = [
        (edited, boxed(JustifyContent::FlexEnd)),
        (root, root_style(200.)),
    ];
    let relaid = relaid(tree, root, &edits);
    let (tree, root, _) = build(JustifyContent::FlexEnd, 200.);
    let fresh = turn(tree, root, general_flex_factory, false);
    assert_eq!(relaid, shapes(&fresh));
}

#[test]
fn a_zero_basis_item_follows_its_minimum_after_an_edit() {
    // A box in a zero-basis column grows from 70 to 400 px, past the column's 308 px.
    let sized = |w: f32| BoxStyle {
        display: Display::Flex,
        size: [LengthValue::Px(w), LengthValue::Px(10.)],
        ..Default::default()
    };
    let build = |width: f32| {
        let row = BoxStyle {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::FlexStart,
            size: [LengthValue::Px(400.), LengthValue::Auto],
            ..container()
        };
        let (mut tree, root) = flat(row, &[]);
        tree.insert(
            Some(root),
            BoxStyle {
                size: [LengthValue::Px(92.); 2],
                ..sized(0.)
            },
        );
        let col = tree.insert(
            Some(root),
            BoxStyle {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                flex_grow: 1.,
                flex_basis: LengthValue::Px(0.),
                ..Default::default()
            },
        );
        let edited = tree.insert(Some(col), sized(width));
        (tree, root, edited)
    };
    let (tree, root, edited) = build(70.);
    let relaid = relaid(tree, root, &[(edited, sized(400.))]);
    let (tree, root, _) = build(400.);
    assert_eq!(
        relaid,
        shapes(&turn(tree, root, general_flex_factory, false))
    );
}

#[test]
fn a_bounded_row_item_follows_its_content_after_an_edit() {
    // A bubble between 100 and 200 px wide holds a box whose width an edit changes from
    // `from` to `to` px: the bubble's width follows, held to its bounds.
    let cases = [(50., 150.), (150., 250.), (250., 50.), (150., 120.)];
    for (from, to) in cases {
        let sized = |width: f32| BoxStyle {
            display: Display::Flex,
            size: [LengthValue::Px(width), LengthValue::Px(20.)],
            flex_shrink: 0.,
            ..Default::default()
        };
        let build = |width: f32| {
            let row = BoxStyle {
                flex_direction: FlexDirection::Row,
                size: [LengthValue::Px(400.), LengthValue::Auto],
                align_items: AlignItems::FlexStart,
                ..container()
            };
            let (mut tree, root) = flat(row, &[]);
            let bubble = tree.insert(
                Some(root),
                BoxStyle {
                    display: Display::Flex,
                    min_size: [LengthValue::Px(100.), LengthValue::Auto],
                    max_size: [LengthValue::Px(200.), LengthValue::Auto],
                    ..Default::default()
                },
            );
            let edited = tree.insert(Some(bubble), sized(width));
            (tree, root, edited)
        };
        let (_, _, took_fast) = solve(|| {
            let (tree, root, _) = build(from);
            (tree, root)
        });
        assert!(took_fast, "from {from}");
        let (tree, root, edited) = build(from);
        let relaid = relaid(tree, root, &[(edited, sized(to))]);
        let (tree, root, _) = build(to);
        assert_eq!(
            relaid,
            shapes(&turn(tree, root, general_flex_factory, false)),
            "from {from} to {to}"
        );
    }
}

/// A text of `self.0` px in one line of 16 px.
struct Line(f32);
impl MeasureLeaf for Line {
    fn natural_block_is_final(&self) -> bool {
        true
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        Ok(LeafMetrics::fixed([
            known[0].unwrap_or(px(self.0)),
            known[1].unwrap_or(px(16.)),
        ]))
    }
}

#[test]
fn a_fitted_column_item_follows_its_text_after_an_edit() {
    // A column item that is not stretched is as wide as the text in it. The first edit's
    // layout records what the column asked, and the second edit changes the answer.
    let line = |width| Some(std::rc::Rc::new(Line(width)) as std::rc::Rc<dyn MeasureLeaf>);
    let lay_out = |widths: &[f32]| {
        let column = BoxStyle {
            flex_direction: FlexDirection::Column,
            size: [LengthValue::Px(300.), LengthValue::Px(200.)],
            align_items: AlignItems::FlexStart,
            ..container()
        };
        let (mut tree, root) = flat(column, &[]);
        let flex = BoxStyle {
            display: Display::Flex,
            ..Default::default()
        };
        let fitted = tree.insert(Some(root), flex);
        let style = BoxStyle {
            display: Display::Block,
            leaf_sizing: LeafSizing::BlockText,
            ..Default::default()
        };
        let text = tree.insert(Some(fitted), style);
        let mut registry =
            SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
        registry.flex = flex_factory;
        registry.register_measured_leaves();
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
        let roots = [(root, ConstraintSpace::default(), Solver::Flex)];
        for &width in widths {
            job.begin_txn();
            job.txn_set_leaf(text, line(width));
            let slices = LayoutCheckpoints::default();
            let mut task = job.txn_revalidate_roots(&roots, &slices);
            slices
                .run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
                .unwrap();
            drop(task);
            while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        }
        let fitted = job.accepted_fragment(fitted).unwrap();
        job.arena().with(fitted, |f| f.size.width)
    };
    for (from, to) in [(120., 50.), (50., 120.)] {
        assert_eq!(lay_out(&[80., from, to]), px(to), "from {from} to {to}");
    }
}

/// A measure answered by an earlier layout at the same size records nothing inside, so an
/// edit inside asks the boxes above again.
#[test]
fn an_edit_below_a_box_measured_by_its_earlier_layout_reaches_the_boxes_above() {
    let px = LengthValue::Px;
    let row = BoxStyle {
        display: Display::Flex,
        ..Default::default()
    };
    let wrapping = BoxStyle {
        flex_direction: FlexDirection::Column,
        flex_wrap: FlexWrap::Wrap,
        ..row.clone()
    };
    let build = |[outer, inner]: [&BoxStyle; 2]| {
        let root = BoxStyle {
            size: [px(300.), LengthValue::Auto],
            ..row.clone()
        };
        let (mut tree, root) = flat(root, &[]);
        let row = tree.insert(Some(root), row.clone());
        let outer = tree.insert(Some(row), outer.clone());
        let inner = tree.insert(Some(outer), inner.clone());
        let style = BoxStyle {
            display: Display::Block,
            leaf_sizing: LeafSizing::BlockText,
            ..Default::default()
        };
        let text = tree.insert(Some(inner), style);
        let epoch = tree.epoch(text);
        tree.set_measured_leaf(text, epoch, Some(std::rc::Rc::new(Line(40.))))
            .unwrap();
        (tree, root, [outer, inner])
    };
    let column = BoxStyle {
        flex_direction: FlexDirection::Column,
        size: [LengthValue::Auto, px(150.)],
        ..row.clone()
    };
    let based = BoxStyle {
        flex_basis: px(0.),
        min_size: [LengthValue::Auto, px(0.)],
        ..wrapping.clone()
    };
    let (tree, root, [outer, inner]) = build([&column, &based]);
    let edited = relaid(
        tree,
        root,
        &[(outer, wrapping.clone()), (inner, row.clone())],
    );
    let (tree, root, _) = build([&wrapping, &row]);
    assert_eq!(edited, relaid(tree, root, &[]));
}

/// A flex item laid out once at its content height is laid out at that height when a
/// percentage inside begins to read it, though a hidden percentage was there before.
#[test]
fn a_height_that_becomes_a_percentage_of_a_content_height_resolves() {
    let block = BoxStyle {
        display: Display::Block,
        ..Default::default()
    };
    let tall = |height| BoxStyle {
        size: [20., height].map(LengthValue::Px),
        ..block.clone()
    };
    let half = |display| BoxStyle {
        display,
        size: [LengthValue::Auto, LengthValue::Percent(0.5)],
        ..Default::default()
    };
    let hidden = BoxStyle {
        display: Display::None,
        ..Default::default()
    };
    let build = |edited: &BoxStyle| {
        let (mut tree, root) = flat(container(), &[]);
        let item = tree.insert(Some(root), block.clone());
        tree.insert(Some(item), tall(40.));
        let edited = tree.insert(Some(item), edited.clone());
        tree.insert(Some(edited), half(Display::None));
        tree.insert(Some(edited), tall(10.));
        (tree, root, edited)
    };
    let percent = half(Display::Block);
    for before in [block.clone(), hidden, half(Display::None)] {
        for solver in [flex_factory as SolverFactory, general_flex_factory] {
            let (tree, root, edited) = build(&before);
            let edited = relaid_by(solver, true, tree, root, &[(edited, percent.clone())]);
            let (tree, root, _) = build(&percent);
            assert_eq!(edited, relaid_by(solver, true, tree, root, &[]));
        }
    }
}

/// What a row read of an item that keeps its layout reaches the row after an edit.
#[test]
fn a_width_a_row_read_and_its_item_does_not_show_reaches_it_after_an_edit() {
    let px = LengthValue::Px;
    let block = BoxStyle {
        display: Display::Block,
        ..Default::default()
    };
    let hidden = BoxStyle {
        display: Display::None,
        ..Default::default()
    };
    let wide = BoxStyle {
        size: [px(200.), LengthValue::Auto],
        ..block.clone()
    };
    let flex = |flex_direction, width| BoxStyle {
        display: Display::Flex,
        flex_direction,
        size: [width, LengthValue::Auto],
        ..Default::default()
    };
    let text = |tree: &mut SimpleTree, parent, style: &BoxStyle| {
        let text = tree.insert(Some(parent), style.clone());
        let epoch = tree.epoch(text);
        tree.set_measured_leaf(text, epoch, Some(std::rc::Rc::new(Words)))
            .unwrap();
        text
    };
    // Both items are 200 px wide. In the shrinking row, `wide` holds the second there: its
    // minimum, at its natural width.
    let shrinking = |first: &BoxStyle, wide: &BoxStyle| {
        let row = BoxStyle {
            size: [300., 400.].map(px),
            ..flex(FlexDirection::Row, LengthValue::Auto)
        };
        let (mut tree, root) = flat(row, &[]);
        let first = text(&mut tree, root, first);
        let column = tree.insert(Some(root), flex(FlexDirection::Column, LengthValue::Auto));
        text(&mut tree, column, &block);
        let wide = tree.insert(Some(column), wide.clone());
        (tree, root, [first, wide])
    };
    let (tree, root, [first, inner]) = shrinking(&hidden, &wide);
    let edits = [(first, block.clone()), (inner, block.clone())];
    let edited = relaid(tree, root, &edits);
    let (tree, root, _) = shrinking(&block, &block);
    assert_eq!(edited, relaid(tree, root, &[]));

    // Stretched by a column to 300 px and then shrunk to them by a row, the item keeps its
    // layout. Only the row reads its 400 px of content.
    let turned = |direction, wide: &BoxStyle| {
        let (mut tree, root) = flat(flex(direction, px(300.)), &[]);
        let item = tree.insert(Some(root), flex(FlexDirection::Row, LengthValue::Auto));
        let wide = tree.insert(Some(item), wide.clone());
        let rigid = BoxStyle {
            flex_shrink: 0.,
            ..block.clone()
        };
        text(&mut tree, item, &rigid);
        (tree, root, wide)
    };
    let (tree, root, inner) = turned(FlexDirection::Column, &wide);
    let row = flex(FlexDirection::Row, px(300.));
    let edits = [
        (root, flex(FlexDirection::Column, px(310.))),
        (root, flex(FlexDirection::Column, px(300.))),
        (root, row),
        (inner, block.clone()),
    ];
    let edited = relaid(tree, root, &edits);
    let (tree, root, _) = turned(FlexDirection::Row, &block);
    assert_eq!(edited, relaid(tree, root, &[]));
}

/// The padding of a border box counts in the base size of a growing item, though the item
/// keeps its size when the padding changes.
#[test]
fn a_padding_edit_that_changes_a_base_size_reaches_the_row() {
    let row = BoxStyle {
        display: Display::Flex,
        size: [300., 50.].map(LengthValue::Px),
        ..Default::default()
    };
    let item = |basis, padding| BoxStyle {
        display: Display::Flex,
        box_sizing: BoxSizing::BorderBox,
        flex_grow: 1.,
        flex_basis: basis,
        padding: [0., padding, 0., 0.].map(LengthValue::Px),
        ..Default::default()
    };
    for basis in [LengthValue::Auto, LengthValue::Px(10.)] {
        for solver in [flex_factory as SolverFactory, general_flex_factory] {
            let build = |padding| {
                let (mut tree, root) = flat(row.clone(), &[]);
                tree.insert(Some(root), item(LengthValue::Px(0.), 0.));
                let edited = tree.insert(Some(root), item(basis, padding));
                (tree, root, edited)
            };
            let (tree, root, edited) = build(4.);
            // The first edit's layout records what the row asked.
            let edits = [(edited, item(basis, 6.)), (edited, item(basis, 40.))];
            let edited = relaid_by(solver, true, tree, root, &edits);
            let (tree, root, _) = build(40.);
            assert_eq!(
                edited,
                relaid_by(solver, true, tree, root, &[]),
                "{basis:?}"
            );
        }
    }
}

/// A text of one word of the size given.
struct Word([f32; 2]);

impl MeasureLeaf for Word {
    fn natural_block_is_final(&self) -> bool {
        true
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let word = self.0.map(px);
        let mut m = LeafMetrics::fixed([0, 1].map(|a| known[a].unwrap_or(word[a])));
        m.contributions = word.map(MinMaxSizes::fixed);
        Ok(m)
    }
}

/// An item that its automatic minimum held at its own size follows its content when that
/// gets smaller.
#[test]
fn an_item_held_at_its_size_by_its_minimum_follows_its_content_after_an_edit() {
    let px = LengthValue::Px;
    let auto = LengthValue::Auto;
    // The container's size, the item's basis and own size, and whether the item grows to 100px
    // on a line that has no room for the box of 60px after it.
    for ((container, basis, own, wraps), a) in [
        (50., px(30.), px(50.), false),
        (50., px(30.), LengthValue::Percent(1.), false),
        (30., auto, px(50.), false),
        (60., px(30.), px(50.), false),
        (100., px(30.), px(50.), true),
    ]
    .into_iter()
    .flat_map(|case| [(case, 0), (case, 1)])
    {
        let mut flex = BoxStyle {
            display: Display::Flex,
            flex_direction: [FlexDirection::Row, FlexDirection::Column][a],
            size: [px(100.); 2],
            ..Default::default()
        };
        flex.size[a] = px(container);
        let mut item = BoxStyle {
            display: Display::Block,
            leaf_sizing: LeafSizing::BlockText,
            flex_basis: basis,
            ..Default::default()
        };
        item.size[a] = own;
        let empty = BoxStyle {
            display: Display::Block,
            ..Default::default()
        };
        let mut items = vec![empty.clone(), item];
        if wraps {
            flex.flex_wrap = FlexWrap::Wrap;
            flex.align_items = AlignItems::FlexStart;
            items[1].flex_grow = 1.;
            let mut last = empty;
            last.size[a] = px(60.);
            items.push(last);
        }
        let held = if wraps { 100. } else { 50. };
        let (mut tree, root) = flat(flex, &items);
        let [empty, text] = [0, 1].map(|i| tree.children(root)[i]);
        let word = |size| {
            let mut word = [16.; 2];
            word[a] = size;
            Some(std::rc::Rc::new(Word(word)) as std::rc::Rc<dyn MeasureLeaf>)
        };
        let epoch = tree.epoch(text);
        tree.set_measured_leaf(text, epoch, word(50.)).unwrap();
        let mut registry =
            SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
        exact_layout_flex::register_flex(&mut registry);
        registry.register_measured_leaves();
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
        for (turn, expected) in [held, held, 40.].into_iter().enumerate() {
            job.begin_txn();
            if turn == 1 {
                let hidden = BoxStyle {
                    display: Display::None,
                    ..Default::default()
                };
                job.txn_set_style(empty, hidden);
            }
            if turn == 2 {
                job.txn_set_leaf(text, word(40.));
            }
            flush(&mut job, root, true);
            let size = job.arena().with(job.accepted_fragment(text).unwrap(), |f| {
                [f.size.width, f.size.height][a]
            });
            let case = (container, basis, own, wraps, a);
            assert_eq!(size.to_f64(), expected, "{case:?}, turn {turn}");
        }
    }
}

/// Lays out and settles `tree`, gives `leaf` its new style and lays out again: that turn's
/// result and its charges.
fn edited(
    tree: SimpleTree,
    root: NodeKey,
    (leaf, style): (NodeKey, BoxStyle),
) -> (RevalidationResult, u32) {
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.flex = flex_factory;
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    flush(&mut job, root, true);
    job.settle();
    job.begin_txn();
    job.txn_set_style(leaf, style);
    let slices = LayoutCheckpoints::default();
    let roots = [(root, ConstraintSpace::default(), Solver::Flex)];
    let mut budget = Budget::new(u32::MAX);
    let mut task = job.txn_revalidate_roots(&roots, &slices);
    let out = slices
        .run_to_completion(task.as_mut(), &mut budget)
        .unwrap();
    drop(task);
    (out, u32::MAX - budget.remaining)
}

/// An edit that lays out every box above it finds out for each whether it can be laid out
/// alone, and how deep it is, without a walk to the root.
#[test]
fn an_edit_climbs_a_deep_tree_in_steps_that_follow_its_depth() {
    let charges = |depth: u32| {
        let (mut tree, root) = flat(container(), &[item(0.)]);
        // A row with another item may keep its height, so an edit has to lay it out.
        let within = (1..depth).fold(root, |at, _| {
            let row = tree.insert(Some(at), container());
            tree.insert(Some(row), item(0.));
            row
        });
        let leaf = tree.insert(Some(within), sized(20.));
        let (out, charges) = edited(tree, root, (leaf, sized(30.)));
        assert_eq!((out.nodes_revalidated, out.full_roots), (depth, 1));
        charges
    };
    let [near, middle, far] = [256, 384, 512].map(charges);
    assert!(far - middle <= middle - near + 16, "{near} {middle} {far}");
}

/// A box of the height given.
fn sized(height: f32) -> BoxStyle {
    BoxStyle {
        size: [LengthValue::Auto, LengthValue::Px(height)],
        ..container()
    }
}

/// How many boxes below the root an edit lays out alone. The leaf is in `depth` boxes like
/// `between`, those in the box `keeps` with others `beside` them, and that one in a block.
fn laid_out_alone(keeps: BoxStyle, beside: &[BoxStyle], between: BoxStyle, depth: u32) -> u32 {
    let (mut tree, root) = flat(column(), &[]);
    let around = tree.insert(Some(root), block());
    let keeps = tree.insert(Some(around), keeps);
    let within = (0..depth).fold(keeps, |at, _| tree.insert(Some(at), between.clone()));
    for style in beside {
        tree.insert(Some(keeps), style.clone());
    }
    let leaf = tree.insert(Some(within), sized(20.));
    let (out, _) = edited(tree, root, (leaf, sized(30.)));
    out.nodes_revalidated - out.full_roots
}

fn column() -> BoxStyle {
    BoxStyle {
        flex_direction: FlexDirection::Column,
        ..container()
    }
}

fn block() -> BoxStyle {
    BoxStyle {
        display: Display::Block,
        ..container()
    }
}

/// An edit goes past the boxes that add up the heights of their children, and lays out alone
/// only the leaf's parent.
#[test]
fn an_edit_goes_past_the_boxes_that_grow_with_it() {
    for between in [column(), container(), block()] {
        for depth in [1, 12] {
            let alone = laid_out_alone(column(), &[], between.clone(), depth);
            assert_eq!(alone, 1, "{:?} {depth}", between.display);
        }
    }
}

/// An edit lays out alone each box that may keep its height, too.
#[test]
fn an_edit_does_not_go_past_a_box_that_may_keep_its_height() {
    let px = LengthValue::Px;
    let with = |set: &dyn Fn(&mut BoxStyle)| {
        let mut style = column();
        set(&mut style);
        style
    };
    let row = with(&|s| {
        s.flex_direction = FlexDirection::Row;
        s.align_items = AlignItems::FlexStart;
    });
    let ratio = AspectRatio::new(100., 60.);
    let positioned = with(&|s| s.position = Position::Absolute);
    let higher = [sized(60.)];
    for (what, keeps, beside, between) in [
        ("height", with(&|s| s.size[1] = px(60.)), &[][..], column()),
        ("minimum", with(&|s| s.min_size[1] = px(60.)), &[], column()),
        ("maximum", with(&|s| s.max_size[1] = px(15.)), &[], column()),
        (
            "ratio",
            with(&|s| s.aspect_ratio = Some(ratio)),
            &[],
            column(),
        ),
        ("row", row, &higher, column()),
        (
            "positioned",
            with(&|s| s.position = Position::Relative),
            &[],
            positioned,
        ),
    ] {
        let alone = laid_out_alone(keeps, beside, between, 1);
        assert!(alone > 1, "{what}");
    }
}
