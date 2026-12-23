//! A box the cold path declines is answered by the general solver on its own, so the boxes
//! above it stay on the cold path (LLP 1186.007 E7).
use super::*;

fn plain(direction: FlexDirection) -> BoxStyle {
    BoxStyle {
        flex_direction: direction,
        size: [LengthValue::Auto; 2],
        min_size: [LengthValue::Px(0.); 2],
        ..container()
    }
}

/// Boxes inside each other, each beside an empty one. The cold path declines a level whose
/// flag is set: the level also holds lines packed in reverse.
fn nest(levels: impl Iterator<Item = (BoxStyle, bool)>) -> (SimpleTree, NodeKey) {
    let root_style = BoxStyle {
        size: [LengthValue::Px(300.), LengthValue::Px(400.)],
        ..container()
    };
    let (mut tree, root) = flat(root_style, &[]);
    let mut at = root;
    for (style, declines) in levels {
        at = tree.insert(Some(at), style);
        tree.insert(Some(at), item(20.));
        if declines {
            let reverse = BoxStyle {
                flex_wrap: FlexWrap::WrapReverse,
                ..plain(FlexDirection::Row)
            };
            let reverse = tree.insert(Some(at), reverse);
            tree.insert(Some(reverse), item(30.));
            tree.insert(Some(reverse), item(40.));
        }
    }
    (tree, root)
}

/// The charges and the general solver's steps in a whole first layout.
fn work((tree, root): (SimpleTree, NodeKey)) -> (u32, usize) {
    works(tree, root, &[])[0]
}

/// As [`work`], followed by the same for each width then given to the root.
fn works(tree: SimpleTree, root: NodeKey, widths: &[f32]) -> Vec<(u32, usize)> {
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.flex = counted;
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    let mut lay_out = |width: Option<&f32>| {
        job.begin_txn();
        if let Some(&width) = width {
            let mut style = job.tree().style(root).clone();
            style.size[0] = LengthValue::Px(width);
            job.txn_set_style(root, style);
        }
        let slices = LayoutCheckpoints::default();
        let roots = [(root, ConstraintSpace::default(), Solver::Flex)];
        let mut budget = Budget::new(u32::MAX);
        STEPS.with(|s| s.set(0));
        let mut task = job.txn_revalidate_roots(&roots, &slices);
        slices
            .run_to_completion(task.as_mut(), &mut budget)
            .unwrap();
        drop(task);
        let work = (u32::MAX - budget.remaining, STEPS.with(|s| s.get()));
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        work
    };
    let widths = widths.iter().map(Some);
    core::iter::once(None)
        .chain(widths)
        .map(&mut lay_out)
        .collect()
}

fn check(build: impl Fn() -> (SimpleTree, NodeKey)) -> (u32, usize) {
    let (fast, reference, _) = solve(&build);
    assert_eq!(shapes(&fast), shapes(&reference));
    work(build())
}

#[test]
fn a_declined_box_leaves_the_boxes_above_it_on_the_fast_path() {
    let columns = |depth| {
        let (_, steps) =
            check(|| nest((1..=depth).map(|i| (plain(FlexDirection::Column), i == depth))));
        steps
    };
    assert_eq!(columns(4), columns(16));
}

/// A 300 px column around `outer`, each inside the one before it, and `boxes` in the last.
fn boxes_in(
    align_items: AlignItems,
    outer: &[BoxStyle],
    boxes: &[BoxStyle],
) -> (SimpleTree, NodeKey) {
    let root_style = BoxStyle {
        size: [LengthValue::Px(300.), LengthValue::Auto],
        align_items,
        ..plain(FlexDirection::Column)
    };
    let (mut tree, root) = flat(root_style, &[]);
    let mut at = root;
    for style in outer {
        at = tree.insert(Some(at), style.clone());
    }
    for style in boxes {
        tree.insert(Some(at), style.clone());
    }
    (tree, root)
}

fn rigid(direction: FlexDirection) -> BoxStyle {
    BoxStyle {
        flex_shrink: 0.,
        ..plain(direction)
    }
}

fn sized(size: [LengthValue; 2]) -> BoxStyle {
    BoxStyle {
        size,
        ..rigid(FlexDirection::Row)
    }
}

/// A column wrapped at its content height wraps again once a height is given.
#[test]
fn a_general_answer_at_a_content_height_is_not_reused_at_a_given_one() {
    let outer = [
        rigid(FlexDirection::Row),
        rigid(FlexDirection::Column),
        BoxStyle {
            flex_wrap: FlexWrap::Wrap,
            ..rigid(FlexDirection::Column)
        },
    ];
    let overlapping = BoxStyle {
        margin: [-3., 0., 0., 0.].map(LengthValue::Px),
        ..rigid(FlexDirection::Row)
    };
    let boxes = [
        sized([40., 16.].map(LengthValue::Px)),
        sized([120., 16.].map(LengthValue::Px)),
        overlapping,
    ];
    check(|| boxes_in(AlignItems::FlexEnd, &outer, &boxes));
}

/// A row's item sized by its content has no given width, so a column wrapping in it is not
/// answered on its own: the row takes the general solver's answer.
#[test]
fn a_declined_box_without_a_given_width_declines_the_boxes_up_to_one_with_it() {
    let outer = [
        rigid(FlexDirection::Row),
        BoxStyle {
            min_size: [LengthValue::Auto, LengthValue::Px(0.)],
            ..rigid(FlexDirection::Column)
        },
        BoxStyle {
            flex_wrap: FlexWrap::Wrap,
            flex_basis: LengthValue::Px(0.),
            ..rigid(FlexDirection::Column)
        },
    ];
    let boxes = [
        sized([40., 16.].map(LengthValue::Px)),
        sized([LengthValue::Px(200.), LengthValue::Auto]),
    ];
    check(|| boxes_in(AlignItems::Stretch, &outer, &boxes));
}

/// Around a box whose content height is not proved to stand, a row lays out its item at
/// that height and again with the height given. An answer that was not kept would double
/// the work at every row.
#[test]
fn boxes_inside_each_other_around_a_declined_one_do_not_multiply_the_work() {
    let filling = BoxStyle {
        flex_grow: 1.,
        flex_basis: LengthValue::Px(0.),
        ..plain(FlexDirection::Column)
    };
    let levels = [
        plain(FlexDirection::Row),
        filling,
        plain(FlexDirection::Column),
    ];
    let bottom = [
        BoxStyle {
            flex_wrap: FlexWrap::Wrap,
            ..rigid(FlexDirection::Column)
        },
        BoxStyle {
            flex_wrap: FlexWrap::WrapReverse,
            ..plain(FlexDirection::Row)
        },
    ];
    let cost = |depth| {
        let outer = levels.iter().cycle().take(depth).chain(&bottom);
        let outer: Vec<_> = outer.cloned().collect();
        let boxes = [40., 120.].map(|width| sized([width, 16.].map(LengthValue::Px)));
        check(|| boxes_in(AlignItems::Stretch, &outer, &boxes)).0
    };
    let (shallow, deep) = (cost(12), cost(24));
    assert!(
        deep <= 3 * shallow,
        "{shallow} charges at 12 levels, {deep} at 24"
    );
}

/// With no box declined, a box laid out again at a given height asks its item once more for
/// the content height it had.
#[test]
fn boxes_inside_each_other_laid_out_again_do_not_multiply_the_work() {
    let levels = [
        BoxStyle {
            flex_grow: 1.,
            flex_basis: LengthValue::Px(0.),
            ..plain(FlexDirection::Column)
        },
        plain(FlexDirection::Column),
        BoxStyle {
            flex_wrap: FlexWrap::Wrap,
            ..plain(FlexDirection::Row)
        },
    ];
    let boxes = [
        sized([LengthValue::Px(40.), LengthValue::Percent(1.)]),
        sized([40., 16.].map(LengthValue::Px)),
    ];
    let cost = |depth| {
        let outer: Vec<_> = levels.iter().cycle().take(depth).cloned().collect();
        let (charges, steps) = check(|| boxes_in(AlignItems::Stretch, &outer, &boxes));
        assert_eq!(steps, 0);
        charges
    };
    let (shallow, deep) = (cost(12), cost(24));
    assert!(
        deep <= 3 * shallow,
        "{shallow} charges at 12 levels, {deep} at 24"
    );
}

/// A positioned box reads its container's final height, so a percentage height of one does
/// not have the boxes around it laid out again. Deeper than the search for a reader goes,
/// each box around it is laid out again once.
#[test]
fn a_positioned_box_far_inside_does_not_lay_out_the_boxes_around_it_again() {
    let cost = |depth, height| {
        let mut outer = vec![rigid(FlexDirection::Column); depth];
        outer[0].size[1] = LengthValue::Px(300.);
        outer[depth - 1].position = Position::Relative;
        let positioned = BoxStyle {
            position: Position::Absolute,
            ..sized([LengthValue::Px(20.), height])
        };
        let boxes = [sized([40., 16.].map(LengthValue::Px)), positioned];
        check(|| boxes_in(AlignItems::Stretch, &outer, &boxes)).0
    };
    let percent = |depth| cost(depth, LengthValue::Percent(1.));
    assert_eq!(percent(14), cost(14, LengthValue::Px(16.)));
    let (shallow, deep) = (percent(24), percent(48));
    assert!(
        deep <= 3 * shallow,
        "{shallow} charges at 24 levels, {deep} at 48"
    );
}

/// A box is measured at its content height and then laid out at the height it is given. A
/// resize reuses the first layout in the second, as a first layout does.
#[test]
fn a_resize_of_boxes_inside_each_other_costs_what_their_first_layout_did() {
    let growing = |flex_direction| BoxStyle {
        flex_grow: 1.,
        ..plain(flex_direction)
    };
    let wrapping = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        ..plain(FlexDirection::Row)
    };
    let [row, column] = [FlexDirection::Row, FlexDirection::Column].map(growing);
    let root_style = BoxStyle {
        size: [300., 400.].map(LengthValue::Px),
        ..plain(FlexDirection::Column)
    };
    for levels in [
        &[column.clone()][..],
        &[column.clone(), row.clone()],
        &[column.clone(), wrapping.clone()],
        &[column.clone(), column, row, wrapping],
    ] {
        let (mut tree, root) = flat(root_style.clone(), &[]);
        let mut at = root;
        for style in levels.iter().cycle().take(24) {
            at = tree.insert(Some(at), style.clone());
            tree.insert(Some(at), item(20.));
        }
        let works = works(tree, root, &[310., 290.]);
        assert!(works
            .iter()
            .all(|&(charges, steps)| charges <= works[0].0 && steps == 0));
    }
}

/// A growing row takes the height of a taller box beside it. It holds a wrapping column as
/// wide as its content, whose line that height does not break.
#[test]
fn a_resize_around_a_wrapping_column_stays_on_the_fast_path() {
    let root_style = BoxStyle {
        size: [LengthValue::Px(300.), LengthValue::Auto],
        ..plain(FlexDirection::Row)
    };
    let row = BoxStyle {
        flex_grow: 1.,
        flex_basis: LengthValue::Px(0.),
        ..plain(FlexDirection::Row)
    };
    let wrapping = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        ..rigid(FlexDirection::Column)
    };
    let (mut tree, root) = flat(root_style, &[]);
    tree.insert(Some(root), sized([20., 60.].map(LengthValue::Px)));
    let row = tree.insert(Some(root), row);
    let column = tree.insert(Some(row), wrapping);
    for _ in 0..3 {
        tree.insert(Some(column), sized([12., 4.].map(LengthValue::Px)));
    }
    let works = works(tree, root, &[310., 290.]);
    assert!(works.iter().all(|&(_, steps)| steps == 0));
}

/// A box of a given width beside a taller one is asked its content height and then given its
/// height. Resizes leave its width as it is, and the later ones lay out nothing inside.
#[test]
fn a_resize_lays_out_nothing_in_a_box_whose_width_stays() {
    let growing = |flex_direction| BoxStyle {
        flex_grow: 1.,
        ..plain(flex_direction)
    };
    let wrapping = BoxStyle {
        flex_wrap: FlexWrap::Wrap,
        ..plain(FlexDirection::Column)
    };
    let last_resize = |inside: &[BoxStyle]| {
        let root_style = BoxStyle {
            size: [300., 400.].map(LengthValue::Px),
            ..plain(FlexDirection::Column)
        };
        let (mut tree, root) = flat(root_style, &[]);
        let outer = tree.insert(Some(root), growing(FlexDirection::Column));
        let row = tree.insert(Some(outer), rigid(FlexDirection::Row));
        let tall = BoxStyle {
            flex_grow: 1.,
            ..sized([0., 60.].map(LengthValue::Px))
        };
        tree.insert(Some(row), tall);
        let mut at = tree.insert(Some(row), sized([LengthValue::Px(40.), LengthValue::Auto]));
        for style in inside {
            at = tree.insert(Some(at), style.clone());
        }
        let widths = [310., 290., 280., 270.];
        works(tree, root, &widths)[widths.len()]
    };
    let inside = [
        growing(FlexDirection::Column),
        growing(FlexDirection::Column),
        growing(FlexDirection::Row),
        wrapping,
        sized([12., 4.].map(LengthValue::Px)),
    ];
    assert_eq!(last_resize(&inside), last_resize(&[]));
}

/// A growing box is laid out at its content height, where a box in it that starts from zero has
/// none, and then at its own. Items' percentages refer to the height of the box they are in,
/// so the second layout finds the content height that the first found further in.
#[test]
fn a_content_height_is_found_once_for_every_height_around_the_box() {
    let growing = |flex_basis| BoxStyle {
        flex_grow: 1.,
        flex_basis,
        min_size: [0.; 2].map(LengthValue::Px),
        ..plain(FlexDirection::Column)
    };
    let [by_content, from_zero] = [LengthValue::Auto, LengthValue::Px(0.)].map(growing);
    let filling = BoxStyle {
        size: [LengthValue::Auto, LengthValue::Percent(1.)],
        ..plain(FlexDirection::Column)
    };
    let inner = [rigid(FlexDirection::Column), filling];
    let layouts = |outer: &[BoxStyle], boxes: usize| {
        let root_style = BoxStyle {
            size: [300., 400.].map(LengthValue::Px),
            ..plain(FlexDirection::Column)
        };
        let (mut tree, root) = flat(root_style, &[]);
        tree.insert(Some(root), by_content.clone());
        let mut at = root;
        for style in outer.iter().chain(&inner) {
            at = tree.insert(Some(at), style.clone());
        }
        for _ in 0..boxes {
            let row = tree.insert(Some(at), rigid(FlexDirection::Row));
            tree.insert(Some(row), item(20.));
        }
        works(tree, root, &[310., 290.])
    };
    let for_ten_boxes = |outer: &[BoxStyle]| {
        let (few, many) = (layouts(outer, 10), layouts(outer, 20));
        let mut both = few.iter().zip(&many);
        assert!(both.all(|(few, many)| few.1 == 0 && many.1 == 0));
        let added = few.iter().zip(&many).map(|(few, many)| many.0 - few.0);
        added.collect::<Vec<_>>()
    };
    let outer = [by_content.clone(), from_zero];
    assert_eq!(for_ten_boxes(&outer), for_ten_boxes(&[]));
}

/// A shrinking column needs the content heights of its items, which it has laid out, and a
/// row the content width of an item it holds to a maximum. An item can also be at least as
/// tall as the column. A resize reads all three on the fast path.
#[test]
fn a_resize_of_items_sized_by_their_content_stays_on_the_fast_path() {
    let block = BoxStyle {
        display: Display::Block,
        ..Default::default()
    };
    let bounded = BoxStyle {
        max_size: [LengthValue::Px(250.), LengthValue::Auto],
        ..rigid(FlexDirection::Row)
    };
    let filling = BoxStyle {
        min_size: [LengthValue::Auto, LengthValue::Percent(1.)],
        ..rigid(FlexDirection::Column)
    };
    for (direction, item) in [
        (FlexDirection::Column, block.clone()),
        (FlexDirection::Row, bounded),
        (FlexDirection::Column, filling),
    ] {
        let build = || {
            let root_style = BoxStyle {
                size: [300., 200.].map(LengthValue::Px),
                ..plain(direction)
            };
            let (mut tree, root) = flat(root_style, &[]);
            for _ in 0..2 {
                let item = tree.insert(Some(root), item.clone());
                let inside = tree.insert(Some(item), block.clone());
                tree.insert(Some(inside), sized([110., 110.].map(LengthValue::Px)));
            }
            (tree, root)
        };
        check(build);
        let (tree, root) = build();
        let works = works(tree, root, &[310., 290.]);
        assert!(works[1..].iter().all(|&(_, steps)| steps == 0), "{works:?}");
    }
}

/// Growing items inside each other, whose flex base sizes are their content heights, are laid
/// out once each while that content fits, and no more than twice where it does not.
#[test]
fn growing_boxes_inside_each_other_are_laid_out_at_the_height_left_to_them() {
    let growing = |basis| BoxStyle {
        flex_grow: 1.,
        flex_basis: basis,
        flex_shrink: 0.,
        ..plain(FlexDirection::Column)
    };
    let cost = |basis, height| {
        let build = || {
            let root_style = BoxStyle {
                size: [300., 400.].map(LengthValue::Px),
                ..plain(FlexDirection::Column)
            };
            let (mut tree, root) = flat(root_style, &[]);
            let mut at = root;
            for _ in 0..12 {
                at = tree.insert(Some(at), growing(basis));
                tree.insert(Some(at), sized([20., 10.].map(LengthValue::Px)));
            }
            tree.insert(Some(at), sized([20., height].map(LengthValue::Px)));
            (tree, root)
        };
        check(build);
        let (tree, root) = build();
        works(tree, root, &[310., 290.])
    };
    let zero = cost(LengthValue::Px(0.), 16.);
    assert_eq!(cost(LengthValue::Auto, 16.), zero);
    let tall = cost(LengthValue::Auto, 500.);
    assert!(
        tall.iter()
            .zip(&zero)
            .all(|(tall, zero)| tall.0 <= 2 * zero.0),
        "{tall:?} against {zero:?}"
    );
}

/// Whether a box reads its height takes a search of the boxes in it. A resize asks that of
/// the same boxes as the one before, and keeps what it found.
#[test]
fn a_resize_keeps_which_boxes_read_their_height() {
    let mut inner = sized([LengthValue::Px(20.), LengthValue::Percent(1.)]);
    inner.position = Position::Absolute;
    let root_style = BoxStyle {
        size: [300., 400.].map(LengthValue::Px),
        ..plain(FlexDirection::Column)
    };
    let (mut tree, root) = flat(root_style, &[]);
    let holder = BoxStyle {
        position: Position::Relative,
        ..rigid(FlexDirection::Column)
    };
    let outer = tree.insert(Some(root), rigid(FlexDirection::Column));
    let holder = tree.insert(Some(outer), holder);
    tree.insert(Some(holder), sized([40., 16.].map(LengthValue::Px)));
    tree.insert(Some(holder), inner);
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.flex = flex_factory;
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    let mut known = vec![];
    for width in [300., 310.] {
        job.begin_txn();
        let mut style = job.tree().style(root).clone();
        style.size[0] = LengthValue::Px(width);
        job.txn_set_style(root, style);
        let slices = LayoutCheckpoints::default();
        let roots = [(root, ConstraintSpace::default(), Solver::Flex)];
        let mut task = job.txn_revalidate_roots(&roots, &slices);
        slices
            .run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
            .unwrap();
        drop(task);
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
        let gen = job.tree().natural_gen().unwrap();
        known.push([4, 5].map(|slot| job.arena().natural_flag(outer, gen, slot)));
    }
    assert_eq!(known, [[None, None], [None, Some(false)]]);
}

/// The only item of a column as tall as its content has that height at `100%` too, so the
/// column is not laid out again once its height is given.
#[test]
fn an_only_item_of_full_height_leaves_its_column_as_it_is() {
    use LengthValue::{Auto, Percent, Px};
    let cost = |height, change: fn(&mut [BoxStyle; 2])| {
        let mut styles = [
            rigid(FlexDirection::Column),
            BoxStyle {
                size: [Auto, height],
                box_sizing: BoxSizing::BorderBox,
                ..rigid(FlexDirection::Column)
            },
        ];
        change(&mut styles);
        let [column, full] = &styles;
        let root_style = BoxStyle {
            size: [300., 400.].map(Px),
            ..plain(FlexDirection::Column)
        };
        check(|| {
            let (mut tree, root) = flat(root_style.clone(), &[]);
            let column = tree.insert(Some(root), column.clone());
            let full = tree.insert(Some(column), full.clone());
            tree.insert(Some(full), sized([40., 16.].map(Px)));
            tree.insert(Some(full), rigid(FlexDirection::Column));
            (tree, root)
        })
        .0
    };
    let same: [fn(&mut [BoxStyle; 2]); 3] = [
        |_| {},
        |[_, full]| full.padding = [Px(3.); 4],
        |[column, _]| column.padding = [Px(3.); 4],
    ];
    for change in same {
        assert_eq!(cost(Percent(1.), change), cost(Auto, change));
    }
    let taller: [fn(&mut [BoxStyle; 2]); 4] = [
        |[column, _]| column.min_size[1] = Px(50.),
        |[_, full]| full.margin[0] = Px(5.),
        |[_, full]| {
            full.padding = [Px(3.); 4];
            full.box_sizing = BoxSizing::ContentBox;
        },
        |[_, full]| full.size[1] = Percent(0.5),
    ];
    for change in taller {
        assert!(cost(Percent(1.), change) > cost(Auto, |_| {}));
    }
}

/// A column that grows in its own column is taller than its content, and an item at `100%` is
/// as tall as the column.
#[test]
fn an_item_of_full_height_fills_a_column_that_grew() {
    use LengthValue::{Percent, Px};
    let min = |outer: &mut BoxStyle, _: &mut BoxStyle| outer.min_size[1] = Px(50.);
    let margin = |_: &mut BoxStyle, column: &mut BoxStyle| column.margin[0] = Px(-20.);
    let changes: [fn(&mut BoxStyle, &mut BoxStyle); 2] = [min, margin];
    for change in changes {
        let mut outer = rigid(FlexDirection::Column);
        let mut column = BoxStyle {
            flex_grow: 1.,
            ..rigid(FlexDirection::Column)
        };
        change(&mut outer, &mut column);
        check(|| {
            let root_style = BoxStyle {
                size: [300., 400.].map(Px),
                ..plain(FlexDirection::Column)
            };
            let (mut tree, root) = flat(root_style, &[]);
            let outer = tree.insert(Some(root), outer.clone());
            let column = tree.insert(Some(outer), column.clone());
            let full = BoxStyle {
                size: [LengthValue::Auto, Percent(1.)],
                ..rigid(FlexDirection::Column)
            };
            let full = tree.insert(Some(column), full);
            tree.insert(Some(full), sized([40., 16.].map(Px)));
            (tree, root)
        });
    }
}
