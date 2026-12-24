//! Trees whose boxes once depended on the solver that laid them out. A whole budget lets
//! the cold paths answer; a budget of one step leaves every box to the general solvers.
use exact_layout::*;
use std::rc::Rc;

#[path = "cold_and_general/calculations.rs"]
mod calculations;
#[path = "cold_and_general/flex_bases.rs"]
mod flex_bases;
#[path = "cold_and_general/keyword_heights.rs"]
mod keyword_heights;
#[path = "cold_and_general/lanes.rs"]
mod lanes;
#[path = "cold_and_general/positioned.rs"]
mod positioned;
#[path = "cold_and_general/ratios.rs"]
mod ratios;
#[path = "cold_and_general/scroll.rs"]
mod scroll;
#[path = "cold_and_general/tracks.rs"]
mod tracks;

fn px(n: f32) -> LengthValue {
    LengthValue::Px(n)
}

fn units(n: i32) -> LayoutUnit {
    LayoutUnit::from_raw(n * 64)
}

fn style(display: Display) -> BoxStyle {
    BoxStyle {
        display,
        ..Default::default()
    }
}

fn columns(display: Display, tracks: &[f32]) -> BoxStyle {
    let mut s = style(display);
    s.grid.columns = tracks
        .iter()
        .map(|&w| GridTrackSize::Length(px(w)))
        .collect();
    s
}

fn justify(mut s: BoxStyle, value: AlignSelf) -> BoxStyle {
    s.grid_item.justify_self = GridAlignment::Standard(value);
    s
}

/// Five words of 40 by 16.
struct Words;
impl MeasureLeaf for Words {
    fn natural_block_is_final(&self) -> bool {
        true
    }
    fn text_can_overflow(&self) -> bool {
        true
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let width = known[0].unwrap_or(units(200));
        let fit = (width.raw() / 64 / 40).max(1);
        let natural = units(16 * ((5 + fit - 1) / fit));
        let mut metrics = LeafMetrics::fixed([width, known[1].unwrap_or(natural)]);
        metrics.contributions[1] = MinMaxSizes::fixed(natural);
        metrics.baseline = Some(units(16));
        metrics.widest_line = width.max(units(40));
        if known[0].is_none() {
            metrics.contributions[0].min_content = units(40);
        }
        Ok(metrics)
    }
}

struct Node(BoxStyle, bool, Vec<Node>);

/// An image of 40 by 20.
fn image(mut s: BoxStyle) -> Node {
    s.aspect_ratio = Some(AspectRatio::new(2., 1.));
    s.leaf_sizing = LeafSizing::Replaced {
        ratio_from_host: true,
    };
    Node(s, true, vec![])
}

fn text(mut s: BoxStyle) -> Node {
    s.display = Display::Block;
    s.leaf_sizing = LeafSizing::BlockText;
    Node(s, true, vec![])
}

fn node(s: BoxStyle, children: Vec<Node>) -> Node {
    Node(s, false, children)
}

fn insert(tree: &mut SimpleTree, parent: Option<NodeKey>, node: &Node) -> NodeKey {
    let key = tree.insert(parent, node.0.clone());
    if node.1 {
        let epoch = tree.epoch(key);
        let source: Rc<dyn MeasureLeaf> = if node.0.leaf_sizing.is_replaced() {
            let mut image = LeafMetrics::fixed([40, 20].map(units));
            image.has_natural_size = true;
            image.ratio = Some(2.);
            Rc::new(image)
        } else {
            Rc::new(Words)
        };
        tree.set_measured_leaf(key, epoch, Some(source)).unwrap();
    }
    for child in &node.2 {
        insert(tree, Some(key), child);
    }
    key
}

fn registry() -> SolverRegistry {
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.flex = exact_layout_flex::flex_factory;
    exact_layout_grid::register_grid(&mut registry);
    registry.register_measured_leaves();
    registry
}

fn viewport() -> ConstraintSpace {
    let width = units(320);
    ConstraintSpace {
        available: [Available::Definite(width), Available::MaxContent],
        percent_basis: [Some(width), None],
        new_formatting_context: true,
        ..Default::default()
    }
}

/// `calc(10% + 6px)` and `calc(30px - 10%)`, once they are the first expressions of a tree's table.
fn calculations(table: &mut CalcTable) -> [LengthValue; 2] {
    [(6., "10"), (30., "-10")].map(|(px, percent)| {
        LengthValue::Calc(table.insert(CalcExpression {
            px,
            percent: percent.parse().unwrap(),
            ..Default::default()
        }))
    })
}

fn solve(root: &Node, budget: u32) -> CanonicalTree {
    let mut tree = SimpleTree::default();
    calculations(&mut tree.calc);
    let key = insert(&mut tree, None, root);
    let solver = tree.style(key).display.child_solver();
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    job.start(key, viewport(), solver).unwrap();
    loop {
        match job.step(&mut Budget::new(budget)) {
            Poll::Yielded => {}
            Poll::Done(answer) => return canonicalize_fragment_tree(job.arena(), answer.root),
            _ => panic!("the layout was refused"),
        }
    }
}

/// The layout that a product's synchronous turn makes, whose cold path may have the general
/// solver answer a child.
fn solve_in_turn(root: &Node) -> CanonicalTree {
    let mut tree = SimpleTree::default();
    calculations(&mut tree.calc);
    let key = insert(&mut tree, None, root);
    let solver = tree.style(key).display.child_solver();
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    job.begin_txn();
    let slices = LayoutCheckpoints::default();
    let roots = [(key, viewport(), solver)];
    let mut task = job.txn_revalidate_roots(&roots, &slices);
    slices
        .run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
        .unwrap();
    drop(task);
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
    canonicalize_fragment_tree(job.arena(), job.accepted_fragment(key).unwrap())
}

/// Checks each box's `[x, y, width, height]` in its parent, in tree order, on every path.
#[track_caller]
fn assert_boxes(root: Node, expected: &[[f32; 4]]) {
    fn walk(tree: &CanonicalTree, id: FragmentId, at: LayoutPoint, out: &mut Vec<[f32; 4]>) {
        let f = &tree.fragments[id.0 as usize];
        let value = |v: LayoutUnit| v.raw() as f32 / 64.;
        out.push([at.x, at.y, f.size.width, f.size.height].map(value));
        for child in f.children.iter() {
            walk(tree, child.fragment, child.offset, out);
        }
    }
    let layouts = [
        ("cold", solve(&root, u32::MAX)),
        ("general", solve(&root, 1)),
        ("turn", solve_in_turn(&root)),
    ];
    for (path, tree) in layouts {
        let mut boxes = vec![];
        walk(&tree, tree.root, LayoutPoint::default(), &mut boxes);
        assert_eq!(boxes, expected, "{path}");
    }
}

/// CSS Grid 3 §6.2 aligns in the grid axis as a grid does, and CSS Grid 2 §6.2 sizes an
/// item that does not stretch as fit-content.
#[test]
fn a_grid_lanes_item_that_does_not_stretch_fits_its_content() {
    let lanes = |item| node(columns(Display::GridLanes, &[50.]), vec![item]);
    let end = |s| justify(s, AlignSelf::End);
    assert_boxes(
        lanes(text(end(BoxStyle::default()))),
        &[[0., 0., 320., 80.], [0., 0., 50., 80.]],
    );
    let mut auto_margin = BoxStyle::default();
    auto_margin.margin[3] = LengthValue::Auto;
    assert_boxes(
        lanes(text(auto_margin)),
        &[[0., 0., 320., 80.], [0., 0., 50., 80.]],
    );
    let mut padded = style(Display::Block);
    padded.padding = [px(3.); 4];
    assert_boxes(
        lanes(node(end(padded), vec![])),
        &[[0., 0., 320., 6.], [44., 0., 6., 6.]],
    );
    let mut inner = style(Display::Block);
    inner.size = [px(20.), px(9.)];
    assert_boxes(
        lanes(node(end(style(Display::Block)), vec![node(inner, vec![])])),
        &[[0., 0., 320., 9.], [30., 0., 20., 9.], [0., 0., 20., 9.]],
    );
}

/// The explicit tracks of a grid exist without items (CSS Grid 2 §7.1), so they size it.
#[test]
fn a_childless_grid_has_the_size_of_its_tracks() {
    let grid = || node(columns(Display::Grid, &[30., 20.]), vec![]);
    assert_boxes(
        node(
            style(Display::Flex),
            vec![node(style(Display::Block), vec![grid()])],
        ),
        &[[0., 0., 320., 0.], [0., 0., 50., 0.], [0., 0., 50., 0.]],
    );
    let centred = justify(columns(Display::Grid, &[50.]), AlignSelf::Center);
    assert_boxes(
        node(columns(Display::Grid, &[90.]), vec![node(centred, vec![])]),
        &[[0., 0., 320., 0.], [20., 0., 50., 0.]],
    );
    let mut rows = style(Display::Grid);
    rows.grid.rows = vec![GridTrackSize::Length(px(35.))];
    assert_boxes(
        node(
            columns(Display::Grid, &[50.]),
            vec![node(rows.clone(), vec![])],
        ),
        &[[0., 0., 320., 35.], [0., 0., 50., 35.]],
    );
    rows.position = Position::Absolute;
    rows.inset = [px(0.), px(0.), LengthValue::Auto, px(0.)];
    let mut root = style(Display::Block);
    root.position = Position::Relative;
    assert_boxes(
        node(root, vec![node(rows, vec![])]),
        &[[0., 0., 320., 0.], [0., 0., 320., 35.]],
    );
}

/// Checks `read` of the root's fragment on both paths.
#[track_caller]
fn assert_root<T: PartialEq + std::fmt::Debug>(root: Node, read: fn(&Fragment) -> T, expected: T) {
    let layouts = [
        ("cold", solve(&root, u32::MAX)),
        ("general", solve(&root, 1)),
        ("turn", solve_in_turn(&root)),
    ];
    for (path, tree) in layouts {
        assert_eq!(
            read(&tree.fragments[tree.root.0 as usize]),
            expected,
            "{path}"
        );
    }
}

/// Content past a maximum height overflows the box (CSS Overflow 3 §2.2).
#[test]
fn grid_lanes_content_past_the_maximum_height_overflows() {
    let mut lanes = columns(Display::GridLanes, &[50.]);
    lanes.max_size[1] = px(50.);
    assert_root(
        node(lanes, vec![text(style(Display::Block))]),
        |f| [f.size.height, f.overflow.height],
        [50, 80].map(units),
    );
}

/// The in-flow bounds take no part of a relative offset, and a box without area adds no
/// overflow of its own (CSS Overflow 3 §2.2).
#[test]
fn a_relative_offset_moves_only_the_overflow_a_grid_item_has() {
    let scrolled = |height: f32| {
        let mut grid = columns(Display::Grid, &[50.]);
        grid.overflow = [Overflow::Hidden; 2];
        let mut item = style(Display::Block);
        item.position = Position::Relative;
        item.inset[0] = px(2.);
        item.size[1] = px(height);
        node(grid, vec![node(item, vec![])])
    };
    let height = |f: &Fragment| f.scroll.as_ref().unwrap().overflow.height;
    assert_root(scrolled(0.), height, units(0));
    assert_root(scrolled(5.), height, units(7));
}

/// In the block axis `min-content` and `max-content` are the height of the content at the
/// used width (CSS Sizing 3 §5.2).
#[test]
fn a_texts_keyword_height_limits_are_its_content_height() {
    let boxes = |display| {
        let sized = |size, min, max| {
            let mut s = style(Display::Block);
            s.align_self = AlignSelf::Start;
            (s.size[1], s.min_size[1], s.max_size[1]) = (px(size), min, max);
            text(s)
        };
        let keyword = LengthValue::Keyword;
        let mut root = style(display);
        root.size[0] = px(100.);
        root.flex_direction = FlexDirection::Column;
        let low = sized(5., keyword(SizeKeyword::MaxContent), LengthValue::Auto);
        let high = sized(70., LengthValue::Auto, keyword(SizeKeyword::MinContent));
        let both = sized(70., keyword(SizeKeyword::MinContent), px(20.));
        node(root, vec![low, high, both])
    };
    for display in [Display::Block, Display::Flex, Display::Grid] {
        assert_boxes(
            boxes(display),
            &[
                [0., 0., 100., 144.],
                [0., 0., 100., 48.],
                [0., 48., 100., 48.],
                [0., 96., 100., 48.],
            ],
        );
    }
}

/// Rows with a flex factor below one take their share of the height they gave the grid
/// (CSS Grid 2 §12.7.1), but at least their automatic minimum.
#[test]
fn fractional_rows_share_the_height_they_give_the_grid() {
    let boxes = |overflow| {
        let mut content = style(Display::Block);
        content.size[1] = px(20.);
        let mut item = style(Display::Block);
        item.overflow = [overflow; 2];
        let mut grid = style(Display::Grid);
        grid.grid.rows = vec![GridTrackSize::Fr(0.5)];
        node(grid, vec![node(item, vec![node(content, vec![])])])
    };
    let inside = [0., 0., 320., 20.];
    let hidden = [[0., 0., 320., 10.], [0., 0., 320., 5.], inside];
    assert_boxes(boxes(Overflow::Hidden), &hidden);
    assert_boxes(boxes(Overflow::Visible), &[inside; 3]);
}

/// A grid without explicit tracks ends at its last item, even before the first explicit
/// line, and an item that names only its row starts at the first implicit column.
#[test]
fn implicit_tracks_before_the_first_line_end_at_the_last_item() {
    let grid = |lines: &[[Option<i32>; 2]]| {
        let mut grid = style(Display::Grid);
        grid.grid_container.auto_tracks[1] = vec![GridTrackSize::Length(px(10.))];
        let items = lines.iter().map(|lines| {
            let mut item = style(Display::Block);
            for (axis, line) in lines.iter().enumerate() {
                if let Some(line) = line {
                    item.grid_item.placement[axis][0] = GridLine::Line(*line);
                }
            }
            node(item, vec![])
        });
        node(grid, items.collect())
    };
    assert_boxes(
        grid(&[[None, Some(-3)]]),
        &[[0., 0., 320., 10.], [0., 0., 320., 10.]],
    );
    assert_boxes(
        grid(&[[None, Some(-4)], [None, Some(-2)]]),
        &[
            [0., 0., 320., 30.],
            [0., 0., 320., 10.],
            [0., 20., 320., 10.],
        ],
    );
    assert_boxes(
        grid(&[[None, Some(3)]]),
        &[[0., 0., 320., 30.], [0., 20., 320., 10.]],
    );
    assert_boxes(
        grid(&[[None, Some(1)], [Some(-3), None]]),
        &[
            [0., 0., 320., 20.],
            [0., 0., 320., 10.],
            [0., 10., 320., 10.],
        ],
    );
    assert_boxes(
        grid(&[[Some(-3), None], [None, None]]),
        &[
            [0., 0., 320., 10.],
            [0., 0., 160., 10.],
            [160., 0., 160., 10.],
        ],
    );
}

/// What a spanning item needs past the limits of its content-sized tracks goes to those
/// tracks again, not to the others (CSS Grid 2 §12.5.1, without step 2.2, as in Chromium).
#[test]
fn a_spanning_item_grows_the_tracks_it_was_measured_for() {
    let grid = |first, empty| {
        let mut grid = style(Display::Grid);
        grid.grid.columns = vec![first, GridTrackSize::MinContent];
        grid.justify_content = JustifyContent::FlexStart;
        let mut wide = style(Display::Block);
        wide.grid_item.placement[0] = [GridLine::Line(1), GridLine::Line(3)];
        let mut items = vec![text(wide)];
        if empty {
            items.insert(0, node(style(Display::Block), vec![]));
        }
        node(grid, items)
    };
    assert_boxes(
        grid(GridTrackSize::Auto, true),
        &[[0., 0., 320., 16.], [0., 0., 160., 0.], [0., 0., 200., 16.]],
    );
    assert_boxes(
        grid(GridTrackSize::FitContent(px(21.)), false),
        &[[0., 0., 320., 80.], [0., 0., 41., 80.]],
    );
}

/// A row's automatic minimum is its items' minimum contribution, even in a grid of
/// automatic height (CSS Grid 2 §12.5): 6px, and half of what the first text still needs.
#[test]
fn an_automatic_row_starts_at_its_items_minimum_height() {
    let mut spanning = style(Display::Block);
    spanning.grid_item.placement[1] = [GridLine::Line(1), GridLine::Line(3)];
    let mut low = style(Display::Block);
    low.min_size[1] = px(6.);
    assert_boxes(
        node(
            columns(Display::Grid, &[100., 100.]),
            vec![text(spanning), text(low)],
        ),
        &[
            [0., 0., 320., 69.],
            [0., 0., 100., 69.],
            [100., 0., 100., 48.],
        ],
    );
}

/// An item over two rows shares its baseline with its first row, or with its last row for
/// `last baseline` (CSS Align 3 §9.1), and the shared baseline adds to the row's height.
#[test]
fn an_item_over_two_rows_shares_its_baseline() {
    let grid = |align, items: [(f32, f32, [GridLine; 2]); 2]| {
        let mut grid = columns(Display::Grid, &[100., 100.]);
        grid.align_items = align;
        let items = items.map(|(height, margin, rows)| {
            let mut s = style(Display::Block);
            s.size[1] = px(height);
            s.margin[2] = px(margin);
            s.grid_item.placement[1] = rows;
            node(s, vec![])
        });
        node(grid, items.into())
    };
    let both = [GridLine::Line(1), GridLine::Line(3)];
    assert_boxes(
        grid(
            AlignItems::Baseline,
            [(0., 8., [GridLine::Auto; 2]), (46., 0., both)],
        ),
        &[
            [0., 0., 320., 54.],
            [100., 46., 100., 0.],
            [0., 0., 100., 46.],
        ],
    );
    assert_boxes(
        grid(
            AlignItems::LastBaseline,
            [
                (46., 0., [GridLine::Line(2), GridLine::Auto]),
                (5., 8., both),
            ],
        ),
        &[
            [0., 0., 320., 54.],
            [0., 0., 100., 46.],
            [100., 41., 100., 5.],
        ],
    );
}

/// The last child's bottom margin adjoins the box's own only while the box ends where its
/// content does: a `max-height` below the content keeps the margin in (CSS 2 §8.3.1).
#[test]
fn a_maximum_height_that_cuts_the_content_keeps_the_last_margin_in() {
    for (max, outer, next) in [(25., 30., 25.), (32., 47., 42.), (50., 47., 42.)] {
        let mut last = style(Display::Block);
        (last.size[1], last.margin[2]) = (px(32.), px(10.));
        let mut cut = style(Display::Block);
        cut.max_size[1] = px(max);
        let mut after = style(Display::Block);
        after.size[1] = px(5.);
        let tree = node(
            style(Display::Block),
            vec![node(cut, vec![node(last, vec![])]), node(after, vec![])],
        );
        assert_boxes(
            tree,
            &[
                [0., 0., 320., outer],
                [0., 0., 320., max.min(32.)],
                [0., 0., 320., 32.],
                [0., next, 320., 5.],
            ],
        );
    }
}

/// The first row holds only an empty item, so the second one takes all 80px. Chromium does
/// not stop it at 11px and share the rest, as CSS Grid 2 §12.5.1 has it.
#[test]
fn a_spanning_item_grows_a_fit_content_row_past_its_limit() {
    let mut grid = columns(Display::Grid, &[100., 100.]);
    grid.grid.rows = [39., 11.].map(|v| GridTrackSize::FitContent(px(v))).into();
    let mut tall = style(Display::Block);
    tall.size[1] = px(80.);
    tall.grid_item.placement[1] = [GridLine::Line(1), GridLine::Line(3)];
    let items = vec![node(tall, vec![]), node(style(Display::Block), vec![])];
    assert_boxes(
        node(grid, items),
        &[
            [0., 0., 320., 80.],
            [0., 0., 100., 80.],
            [100., 0., 100., 0.],
        ],
    );
}

/// Items in one flexible row are sized together with those over several, stage by stage
/// (CSS Grid 2 §12.5, step 4). The 2px border comes first and the content's 66px are shared.
#[test]
fn one_flexible_row_is_sized_with_the_rows_an_item_spans() {
    let mut grid = columns(Display::Grid, &[100., 100.]);
    grid.grid_container.auto_tracks[1] = vec![GridTrackSize::MinMax(Box::new((
        GridTrackSize::MaxContent,
        GridTrackSize::Fr(1.),
    )))];
    let mut content = style(Display::Block);
    content.size[1] = px(68.);
    let mut tall = style(Display::Block);
    tall.grid_item.placement[1] = [GridLine::Span(3), GridLine::Auto];
    let mut low = style(Display::Block);
    low.border.top = LayoutUnit::from_raw(128);
    let items = vec![node(tall, vec![node(content, vec![])]), node(low, vec![])];
    assert_boxes(
        node(grid, items),
        &[
            [0., 0., 320., 72.],
            [0., 0., 100., 72.],
            [0., 0., 100., 68.],
            [100., 0., 100., 24.],
        ],
    );
}

/// A `min-content` or `max-content` minimum stays above a smaller maximum, and adds nothing
/// to a larger width (CSS Sizing 3 §5.2).
#[test]
fn a_keyword_minimum_width_sets_the_items_contribution() {
    let mut grid = style(Display::Grid);
    grid.grid.columns = vec![GridTrackSize::Auto; 2];
    grid.justify_content = JustifyContent::FlexStart;
    let mut item = style(Display::Block);
    item.min_size[0] = LengthValue::Keyword(SizeKeyword::MaxContent);
    item.max_size[0] = px(60.);
    let items = vec![
        node(item, vec![text(style(Display::Block))]),
        node(style(Display::Block), vec![]),
    ];
    assert_boxes(
        node(grid.clone(), items),
        &[
            [0., 0., 320., 16.],
            [0., 0., 200., 16.],
            [0., 0., 200., 16.],
            [200., 0., 0., 16.],
        ],
    );
    let mut item = style(Display::Grid);
    item.min_size[0] = LengthValue::Keyword(SizeKeyword::MinContent);
    item.size[0] = px(65.);
    grid.justify_content = JustifyContent::Normal;
    let items = vec![node(style(Display::Block), vec![]), node(item, vec![])];
    assert_boxes(
        node(grid, items),
        &[
            [0., 0., 320., 0.],
            [0., 0., 127.5, 0.],
            [127.5, 0., 65., 0.],
        ],
    );
}

/// A negative bottom margin takes a box's margin box back to its top edge at most, so the
/// end padding follows that edge (CSS Overflow 3 §2.2, as in Chromium).
#[test]
fn a_negative_end_margin_keeps_the_scrollable_overflow_at_the_box() {
    let mut scroller = style(Display::Block);
    scroller.overflow = [Overflow::Hidden; 2];
    (scroller.size[1], scroller.padding[2]) = (px(5.), px(20.));
    let mut child = style(Display::Block);
    child.size[1] = px(10.);
    (child.margin[0], child.margin[2]) = (px(6.), px(-14.));
    let height = |f: &Fragment| f.scroll.as_ref().unwrap().overflow.height;
    assert_root(node(scroller, vec![node(child, vec![])]), height, units(26));
}

/// A grid's max-content width holds an item over automatic columns in their growth limits.
/// Chromium does not raise their base sizes to it as well (CSS Grid 2 §12.5, step 3), so
/// the first column's 200px suffice for 200px over three, and 43px over three add only 1px
/// to each of the others: its column starts at 41px, with 40px from its text's longest word.
#[test]
fn a_max_content_grid_keeps_spanning_items_out_of_base_sizes() {
    let mut over_three = style(Display::Block);
    over_three.grid_item.placement[0] = [GridLine::Span(3), GridLine::Auto];
    let fitted = |items| {
        node(
            style(Display::Flex),
            vec![node(style(Display::Grid), items)],
        )
    };
    assert_boxes(
        fitted(vec![text(over_three.clone()), text(style(Display::Block))]),
        &[
            [0., 0., 320., 32.],
            [0., 0., 200., 32.],
            [0., 0., 200., 16.],
            [0., 16., 200., 16.],
        ],
    );
    over_three.size[0] = px(43.);
    assert_boxes(
        fitted(vec![text(style(Display::Block)), node(over_three, vec![])]),
        &[
            [0., 0., 320., 16.],
            [0., 0., 202., 16.],
            [0., 0., 200., 16.],
            [0., 16., 43., 0.],
        ],
    );
}

/// A relative offset moves a box after layout, so the baselines of the box around it stay
/// (CSS Positioned Layout 3 §3.3).
#[test]
fn a_relative_offset_leaves_the_parents_baseline() {
    let mut flex = style(Display::Flex);
    flex.align_items = AlignItems::Baseline;
    let mut shifted = style(Display::Block);
    shifted.position = Position::Relative;
    shifted.inset[0] = px(5.);
    let block = node(
        style(Display::Block),
        vec![node(shifted, vec![text(style(Display::Block))])],
    );
    assert_boxes(
        node(flex, vec![block, node(style(Display::Block), vec![])]),
        &[
            [0., 0., 320., 16.],
            [0., 0., 200., 16.],
            [0., 5., 200., 16.],
            [0., 0., 200., 16.],
            [200., 16., 0., 0.],
        ],
    );
}

/// Content that ends above its start through a negative margin has no height to align
/// (CSS Align 3 §5.1.1).
#[test]
fn content_that_ends_above_its_start_leaves_no_more_free_space() {
    for (height, child, y) in [(None, 0., 8.), (Some(20.), 0., 28.), (Some(20.), 6., 25.)] {
        let mut block = style(Display::Block);
        block.align_content = AlignContent::FlexEnd;
        (block.padding[0], block.padding[2]) = (px(8.), px(10.));
        block.size[1] = height.map_or(LengthValue::Auto, px);
        let mut last = style(Display::Block);
        (last.size[1], last.margin[2]) = (px(child), px(-3.));
        assert_boxes(
            node(block, vec![node(last, vec![])]),
            &[
                [0., 0., 320., 18. + height.unwrap_or(0.)],
                [0., y, 320., child],
            ],
        );
    }
}

/// `justify-self` other than `normal` fits a block to its content (CSS Align 3 §6.2), a text
/// with a keyword minimum or maximum too.
#[test]
fn an_aligned_text_with_a_keyword_limit_fits_its_content() {
    use SizeKeyword::{MaxContent, MinContent};
    let end = |width, min: Option<SizeKeyword>, max: Option<SizeKeyword>, text_box| {
        let mut block = style(Display::Block);
        block.size[0] = px(width);
        let mut child = style(Display::Block);
        child.grid_item.justify_self = GridAlignment::Standard(AlignSelf::End);
        child.min_size[0] = min.map_or(LengthValue::Auto, LengthValue::Keyword);
        child.max_size[0] = max.map_or(LengthValue::Auto, LengthValue::Keyword);
        let [_, _, _, height] = text_box;
        assert_boxes(
            node(block, vec![text(child)]),
            &[[0., 0., width, height], text_box],
        );
    };
    end(300., Some(MinContent), None, [100., 0., 200., 16.]);
    end(100., Some(MinContent), None, [0., 0., 100., 48.]);
    end(100., Some(MaxContent), None, [-100., 0., 200., 16.]);
    end(100., None, Some(MaxContent), [0., 0., 100., 48.]);
}

/// An item that stretches along row lanes keeps the height its row was sized for (CSS Grid 3
/// §3.4): five lines at its maximum width of 75px, though one line would do at 320px.
#[test]
fn an_item_stretched_along_its_lanes_keeps_its_height() {
    let mut lanes = style(Display::GridLanes);
    lanes.grid.rows = vec![GridTrackSize::Auto];
    let mut item = justify(style(Display::Block), AlignSelf::Stretch);
    item.max_size[0] = px(75.);
    for align in [AlignSelf::Stretch, AlignSelf::Start] {
        item.grid_item.align_self = GridAlignment::Standard(align);
        assert_boxes(
            node(lanes.clone(), vec![text(item.clone())]),
            &[[0., 0., 320., 80.], [0., 0., 320., 80.]],
        );
    }
}

/// A percentage gap counts as zero in a repetition count unless the box's own size is
/// definite (CSS Align 3 §8.3): 207px as a maximum holds three rows of 56px, and as a
/// height two, 20.7px apart.
#[test]
fn a_percentage_gap_takes_no_room_in_a_repetition_counted_from_a_limit() {
    let filled = |size, min, max, row| {
        let mut grid = style(Display::Grid);
        grid.size[1] = size;
        grid.min_size[1] = min;
        grid.max_size[1] = max;
        grid.gap[1] = LengthValue::Percent(0.1);
        grid.grid_container.auto_repeat[1] = Some(GridAutoRepeat {
            at: 0,
            tracks: vec![GridTrackSize::Length(px(row))],
            fit: false,
        });
        node(grid, vec![node(style(Display::Block), vec![])])
    };
    let auto = LengthValue::Auto;
    let boxes = |height, row| [[0., 0., 320., height], [0., 0., 320., row]];
    assert_boxes(filled(auto, auto, px(207.), 56.), &boxes(168., 56.));
    assert_boxes(filled(auto, px(219.), auto, 65.), &boxes(260., 65.));
    assert_boxes(filled(px(207.), auto, auto, 56.), &boxes(207., 56.));
}

/// An item over no `auto` column has no automatic minimum (CSS Grid 2 §6.6), so it counts
/// after the items over one. 40px over the last two columns take 20px of the second, and
/// the text over the first two shares its other 20px between them. A last column that
/// holds no item of its own has no growth limit yet, and takes 30px alone.
#[test]
fn an_item_over_min_content_columns_has_no_automatic_minimum() {
    let grid = |overflow, width, singles: i32| {
        let over = |from, to| {
            let mut item = style(Display::Block);
            item.grid_item.placement[0] = [GridLine::Line(from), GridLine::Line(to)];
            item
        };
        let mut words = over(1, 3);
        words.overflow = [overflow; 2];
        let mut wide = over(2, 4);
        wide.size[0] = px(width);
        let mut items = vec![text(words), node(wide, vec![])];
        items.extend((1..=singles).map(|n| node(over(n, n + 1), vec![])));
        let mut grid = style(Display::Grid);
        grid.grid.columns = vec![
            GridTrackSize::MinContent,
            GridTrackSize::MinContent,
            GridTrackSize::Auto,
        ];
        node(grid, items)
    };
    for overflow in [Overflow::Visible, Overflow::Hidden] {
        for (container, all) in [(Display::Flex, 60.), (Display::Block, 320.)] {
            assert_boxes(
                node(style(container), vec![grid(overflow, 40., 3)]),
                &[
                    [0., 0., 320., 80.],
                    [0., 0., all, 80.],
                    [0., 0., 40., 80.],
                    [10., 80., 40., 0.],
                    [0., 80., 10., 0.],
                    [10., 80., 30., 0.],
                    [40., 80., all - 40., 0.],
                ],
            );
        }
        assert_boxes(
            node(style(Display::Flex), vec![grid(overflow, 30., 2)]),
            &[
                [0., 0., 320., 80.],
                [0., 0., 70., 80.],
                [0., 0., 40., 80.],
                [20., 80., 30., 0.],
                [0., 80., 20., 0.],
                [20., 80., 20., 0.],
            ],
        );
    }
}

/// A percentage of an indefinite size counts as zero in a gap, but not the pixels `calc()`
/// adds to it (CSS Align 3 §8.3). A grid resolves the gap again at the size that gives,
/// 26px and 46px here. Lanes do not.
#[test]
fn a_calc_gap_keeps_its_pixels_while_the_size_is_indefinite() {
    let gap = [calculations(&mut CalcTable::default())[0]; 2];
    let boxes = |display, second| {
        let mut item = style(Display::Block);
        item.size[1] = px(10.);
        let mut container = style(display);
        container.gap = gap;
        assert_boxes(
            node(
                container,
                vec![node(item.clone(), vec![]), node(item, vec![])],
            ),
            &[
                [0., 0., 320., 26.],
                [0., 0., 320., 10.],
                [0., second, 320., 10.],
            ],
        );
    };
    boxes(Display::Grid, 18.59375);
    boxes(Display::GridLanes, 16.);
    let mut grid = columns(Display::Grid, &[20., 20.]);
    grid.gap = gap;
    let empty = || node(style(Display::Block), vec![]);
    assert_boxes(
        node(
            style(Display::Flex),
            vec![node(grid, vec![empty(), empty()])],
        ),
        &[
            [0., 0., 320., 0.],
            [0., 0., 46., 0.],
            [0., 0., 20., 0.],
            [30.59375, 0., 20., 0.],
        ],
    );
}

/// `auto-fill` repeats until the tracks reach the minimum height (CSS Grid 2 §7.2.3.2).
/// Chromium counts the copies in units of 1/64.
#[test]
fn rows_fill_a_minimum_height() {
    let height = |minimum: f32, row: f32| {
        let mut grid = style(Display::Grid);
        grid.min_size[1] = px(minimum);
        grid.grid_container.auto_repeat[1] = Some(GridAutoRepeat {
            at: 0,
            fit: false,
            tracks: vec![GridTrackSize::Length(px(row))],
        });
        node(grid, vec![])
    };
    let read = |f: &Fragment| f.size.height;
    assert_root(height(150., 40.), read, units(160));
    assert_root(height(143., 71.), read, units(143));
}

/// A grid-lanes scroll container scrolls what a grid does: the lanes, the items' boxes
/// and its end padding (CSS Overflow 3 §2.2).
#[test]
fn a_grid_lanes_scroll_container_has_scroll_geometry() {
    let lanes = |tracks: &[f32], child: Vec<Node>| {
        let mut lanes = columns(Display::GridLanes, tracks);
        lanes.overflow = [Overflow::Hidden; 2];
        lanes.padding = [px(3.); 4];
        lanes.size = [px(100.), px(20.)];
        node(lanes, child)
    };
    let item = |top: f32| {
        let mut s = style(Display::Block);
        s.size[1] = px(25.);
        s.margin = [px(2.); 4];
        s.position = Position::Relative;
        s.inset[0] = px(top);
        vec![node(s, vec![])]
    };
    let scrolled = |f: &Fragment| {
        let overflow = f.scroll.as_ref().unwrap().overflow;
        [overflow.width, overflow.height]
    };
    assert_root(lanes(&[50.], vec![]), scrolled, [106, 26].map(units));
    assert_root(lanes(&[50.], item(0.)), scrolled, [106, 35].map(units));
    assert_root(
        lanes(&[50., 400.], item(40.)),
        scrolled,
        [456, 70].map(units),
    );
}

/// A grid's tracks are scrollable without items (CSS Grid 2 §7.1, CSS Overflow 3 §2.2).
#[test]
fn a_childless_grid_scrolls_to_its_columns() {
    for display in [Display::Grid, Display::GridLanes] {
        let mut grid = columns(display, &[50.]);
        grid.overflow = [Overflow::Hidden; 2];
        grid.size = [px(20.), px(5.)];
        grid.position = Position::Absolute;
        grid.inset = [px(0.), LengthValue::Auto, LengthValue::Auto, px(0.)];
        let mut root = style(Display::Block);
        root.position = Position::Relative;
        let root = node(root, vec![node(grid, vec![])]);
        for budget in [u32::MAX, 1] {
            let tree = solve(&root, budget);
            let mut scrolled = tree.fragments.iter().filter_map(|f| f.scroll.as_ref());
            assert_eq!(scrolled.next().unwrap().overflow.width, units(50));
        }
    }
}

/// A minimum wider than the preferred size sets the item's contribution to its column
/// (CSS Sizing 3 §5.2), as it sets the item's own width.
#[test]
fn a_minimum_width_past_the_preferred_width_widens_its_column() {
    let grid = |columns| {
        let mut grid = style(Display::Grid);
        grid.grid.columns = columns;
        grid
    };
    let px_track = GridTrackSize::Length(px(50.));
    let flexible = vec![
        GridTrackSize::Fr(2.),
        px_track.clone(),
        GridTrackSize::Fr(1.),
    ];
    let mut item = style(Display::Block);
    item.size[0] = px(50.);
    item.min_size[0] = px(100.);
    let empty = || node(style(Display::Block), vec![]);
    assert_boxes(
        node(
            grid(flexible),
            vec![empty(), empty(), node(item.clone(), vec![])],
        ),
        &[
            [0., 0., 320., 0.],
            [0., 0., 170., 0.],
            [170., 0., 50., 0.],
            [220., 0., 100., 0.],
        ],
    );
    let mut auto = grid(vec![GridTrackSize::Auto, px_track]);
    auto.size[0] = px(120.);
    assert_boxes(
        node(auto, vec![node(item, vec![]), empty()]),
        &[[0., 0., 120., 0.], [0., 0., 100., 0.], [100., 0., 50., 0.]],
    );
}

type Placed = (LayoutSize, LayoutRect, Vec<LayoutPoint>);

fn placed(f: &Fragment) -> Placed {
    let children = f.children.iter().map(|c| c.offset).collect();
    (f.size, f.overflow, children)
}

/// Checks that a turn which sets the style of the box at `path` lays every box out as a
/// general layout of the edited tree does.
#[track_caller]
fn assert_edit(mut root: Node, path: &[usize], edited: BoxStyle) {
    fn published(job: &LayoutSession, id: FragmentId, out: &mut Vec<Placed>) {
        let fragment = job.arena().get(job.published_child(id));
        out.push(placed(&fragment));
        for child in fragment.children.iter() {
            published(job, child.fragment, out);
        }
    }
    fn fresh(tree: &CanonicalTree, id: FragmentId, out: &mut Vec<Placed>) {
        let fragment = &tree.fragments[id.0 as usize];
        out.push(placed(fragment));
        for child in fragment.children.iter() {
            fresh(tree, child.fragment, out);
        }
    }
    let mut tree = SimpleTree::default();
    let key = insert(&mut tree, None, &root);
    let target = path.iter().fold(key, |k, &i| tree.children(k)[i]);
    let roots = [(key, viewport(), tree.style(key).display.child_solver())];
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    for edit in [None, Some(edited.clone())] {
        job.begin_txn();
        if let Some(style) = edit {
            job.txn_set_style(target, style);
        }
        let slices = LayoutCheckpoints::default();
        let mut task = job.txn_revalidate_roots(&roots, &slices);
        slices
            .run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX))
            .unwrap();
        drop(task);
        while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
    }
    let mut after = vec![];
    published(&job, job.accepted_fragment(key).unwrap(), &mut after);

    path.iter().fold(&mut root, |node, &i| &mut node.2[i]).0 = edited;
    let tree = solve(&root, 1);
    let mut expected = vec![];
    fresh(&tree, tree.root, &mut expected);
    assert_eq!(after, expected);
}

/// A record of the lanes numbers their items as the container's children.
#[test]
fn an_edit_beside_a_hidden_grid_lanes_item_places_each_item_once() {
    let hidden = node(style(Display::None), vec![]);
    let item = node(style(Display::Block), vec![]);
    let mut taller = style(Display::Block);
    taller.size[1] = px(100.);
    assert_edit(
        node(columns(Display::GridLanes, &[50.]), vec![hidden, item]),
        &[1],
        taller,
    );
}

/// Margins that collapse through a box move it above the content before it, or end its
/// parent's content inside it (CSS 2 §8.3.1). Either way it overflows its parent.
#[test]
fn an_edit_keeps_the_overflow_a_collapsed_negative_margin_makes() {
    for side in [0, 2] {
        let mut inner = style(Display::Block);
        inner.margin[side] = px(-4.);
        inner.size[1] = px(2.);
        let mut taller = inner.clone();
        taller.size[1] = px(3.);
        let block = |children| node(style(Display::Block), children);
        assert_edit(
            block(vec![block(vec![node(inner, vec![])])]),
            &[0, 0],
            taller,
        );
    }
}

#[test]
fn a_childless_absolute_box_shrinks_to_its_content() {
    let place = |mut s: BoxStyle| {
        s.position = Position::Absolute;
        s.inset = [px(0.), px(10.), LengthValue::Auto, LengthValue::Auto];
        s.padding = [px(5.); 4];
        s
    };
    let mut root = style(Display::Block);
    root.position = Position::Relative;
    root.size[1] = px(100.);
    assert_boxes(
        node(
            root,
            vec![
                node(place(style(Display::Block)), vec![]),
                text(place(style(Display::Block))),
                node(place(columns(Display::Grid, &[50.])), vec![]),
            ],
        ),
        &[
            [0., 0., 320., 100.],
            [300., 0., 10., 10.],
            [100., 0., 210., 26.],
            [250., 0., 60., 10.],
        ],
    );
}

/// A 100 by 80 box with absolute texts, whose insets are top, right, bottom and left.
fn absolute_texts(mut root: BoxStyle, insets: &[[Option<f32>; 4]]) -> Node {
    root.position = Position::Relative;
    root.size = [px(100.), px(80.)];
    let children = insets.iter().map(|inset| {
        let mut s = style(Display::Block);
        s.position = Position::Absolute;
        s.inset = inset.map(|v| v.map_or(LengthValue::Auto, px));
        text(s)
    });
    node(root, children.collect())
}

/// The shrink-to-fit width of CSS Positioned Layout 3 §5.1: the content's, but no more than
/// the room the insets leave, and no less than one word. The boxes are Chromium's.
#[test]
fn an_absolute_text_wraps_in_the_room_its_insets_leave() {
    let top = Some(0.);
    let insets = [
        [top, None, None, Some(0.)],
        [top, Some(10.), None, None],
        [top, Some(-20.), None, None],
        [top, None, None, Some(90.)],
        [top, None, None, Some(0.)],
        [top, None, None, Some(0.)],
    ];
    let mut root = absolute_texts(style(Display::Block), &insets);
    root.2[1].0.padding = [px(5.); 4];
    root.2[4].0.max_size[0] = px(60.);
    root.2[5].0.overflow = [Overflow::Hidden; 2];
    root.2[5].0.size[1] = px(20.);
    assert_boxes(
        root,
        &[
            [0., 0., 100., 80.],
            [0., 0., 100., 48.],
            [0., 0., 90., 58.],
            [0., 0., 120., 32.],
            [90., 0., 40., 80.],
            [0., 0., 60., 80.],
            [0., 0., 100., 20.],
        ],
    );

    let mut centred = style(Display::Flex);
    centred.align_items = AlignItems::Center;
    centred.justify_content = JustifyContent::Center;
    assert_boxes(
        absolute_texts(centred, &[[None; 4], [Some(10.), None, None, None]]),
        &[
            [0., 0., 100., 80.],
            [0., 16., 100., 48.],
            [0., 10., 100., 48.],
        ],
    );
    for root in [style(Display::Block), columns(Display::Grid, &[100.])] {
        assert_boxes(
            absolute_texts(root, &[[None; 4]]),
            &[[0., 0., 100., 80.], [0., 0., 100., 48.]],
        );
    }
}

/// An item's containing block has the container's height in the stacking axis
/// (CSS Grid 3 §4.4), and a percentage needs that height to be definite.
#[test]
fn a_grid_lanes_item_resolves_percentages_against_a_definite_height() {
    let lanes = |height| {
        let mut half = style(Display::Block);
        half.size[1] = LengthValue::Percent(0.5);
        let mut minimum = style(Display::Block);
        minimum.min_size[1] = LengthValue::Percent(0.75);
        let mut moved = style(Display::Block);
        moved.position = Position::Relative;
        moved.inset[0] = LengthValue::Percent(0.25);
        let mut content = style(Display::Block);
        content.size[1] = px(20.);
        let mut lanes = columns(Display::GridLanes, &[50., 40., 40.]);
        lanes.size[1] = height;
        let moved = node(moved, vec![node(content, vec![])]);
        node(lanes, vec![node(half, vec![]), text(minimum), moved])
    };
    assert_boxes(
        lanes(px(120.)),
        &[
            [0., 0., 320., 120.],
            [0., 0., 50., 60.],
            [50., 0., 40., 90.],
            [90., 30., 40., 20.],
            [0., 0., 40., 20.],
        ],
    );
    assert_boxes(
        lanes(LengthValue::Auto),
        &[
            [0., 0., 320., 80.],
            [0., 0., 50., 0.],
            [50., 0., 40., 80.],
            [90., 0., 40., 20.],
            [0., 0., 40., 20.],
        ],
    );
    for (from, to) in [
        (px(120.), px(200.)),
        (px(120.), LengthValue::Auto),
        (LengthValue::Auto, px(120.)),
    ] {
        assert_edit(lanes(from), &[], lanes(to).0);
    }
}

/// The first lane is at the start edge, which is the right one in right-to-left text.
#[test]
fn right_to_left_grid_lanes_start_at_the_right_edge() {
    fn right_to_left(mut root: Node) -> Node {
        root.0.writing.direction = Direction::Rtl;
        root.2 = root.2.into_iter().map(right_to_left).collect();
        root
    }
    let item = |width, height| {
        let mut s = style(Display::Block);
        s.size = [width, px(height)];
        s
    };
    let mut spanning = item(LengthValue::Auto, 10.);
    spanning.grid_item.placement[0] = [GridLine::Span(2), GridLine::Auto];
    spanning.position = Position::Relative;
    spanning.inset[3] = px(5.);
    let mut container = columns(Display::GridLanes, &[50., 50.]);
    container.grid_container.flow_tolerance = GridFlowTolerance::Length(px(0.));
    let root = || {
        let items = [
            item(LengthValue::Auto, 20.),
            item(LengthValue::Auto, 30.),
            item(px(20.), 10.),
            spanning.clone(),
        ];
        let items = items.map(|s| node(s, vec![])).into();
        node(
            style(Display::Block),
            vec![right_to_left(node(container.clone(), items))],
        )
    };
    assert_boxes(
        root(),
        &[
            [0., 0., 320., 40.],
            [0., 0., 320., 40.],
            [270., 0., 50., 20.],
            [220., 0., 50., 30.],
            [300., 20., 20., 10.],
            [225., 30., 100., 10.],
        ],
    );
    let mut narrower = root().2.remove(0).0;
    narrower.size[0] = px(200.);
    assert_edit(root(), &[0], narrower);
    let mut taller = root().2.remove(0).2.remove(0).0;
    taller.size[1] = px(45.);
    assert_edit(root(), &[0, 0], taller);
}

/// Content past the left edge can be scrolled to, as the inline end is there.
#[test]
fn right_to_left_grid_lanes_scroll_to_the_left() {
    let mut container = columns(Display::GridLanes, &[70., 70.]);
    container.grid_container.flow_tolerance = GridFlowTolerance::Length(px(0.));
    container.writing.direction = Direction::Rtl;
    container.size = [px(100.), px(40.)];
    container.padding = [px(5.); 4];
    container.overflow = [Overflow::Hidden; 2];
    let mut first = style(Display::Block);
    first.writing = container.writing;
    first.size[1] = px(20.);
    let mut second = first.clone();
    second.size[1] = px(60.);
    second.margin = [px(3.); 4];
    let items = vec![node(first, vec![]), node(second, vec![])];
    let root = node(style(Display::Block), vec![node(container, items)]);
    for budget in [u32::MAX, 1] {
        let tree = solve(&root, budget);
        let scroll = tree.fragments.iter().find_map(|f| f.scroll.as_deref());
        let expected = LayoutRect {
            x: units(-40),
            y: units(0),
            width: units(150),
            height: units(76),
        };
        assert_eq!(scroll.unwrap().overflow, expected);
    }
}

/// The tracks and the items' boxes can be scrolled to, not the items' margins past their
/// tracks (CSS Overflow 3 §2.2 leaves those to the browser).
#[test]
fn a_grid_does_not_scroll_to_margins_past_its_tracks() {
    let grid = |display, rows: Vec<GridTrackSize>| {
        let mut item = style(Display::Block);
        item.size = [px(20.); 2];
        (item.margin[1], item.margin[2]) = (px(20.), px(20.));
        let mut grid = columns(display, &[20.]);
        grid.size = [px(30.); 2];
        grid.overflow = [Overflow::Hidden; 2];
        grid.grid.rows = rows;
        node(grid, vec![node(item, vec![])])
    };
    let extent = |f: &Fragment| {
        let overflow = f.scroll.as_ref().unwrap().overflow;
        [overflow.width, overflow.height]
    };
    let fixed = vec![GridTrackSize::Length(px(20.))];
    assert_root(grid(Display::Grid, fixed), extent, [30, 30].map(units));
    assert_root(grid(Display::Grid, vec![]), extent, [30, 40].map(units));
    assert_root(
        grid(Display::GridLanes, vec![]),
        extent,
        [30, 40].map(units),
    );
}

/// Fixed tracks keep their size whatever their items hold, a text in a row lane fits the
/// container, and an absolute child moves to its insets (CSS Grid 3 §3, §4).
#[test]
fn grid_lanes_size_their_tracks_and_items_as_a_grid() {
    let sized = |width, height| {
        let mut s = style(Display::Block);
        s.size = [px(width), px(height)];
        s
    };
    let rows = |track| {
        let mut s = style(Display::GridLanes);
        s.grid.rows = vec![GridTrackSize::Length(px(track))];
        s
    };
    let item = node(style(Display::Block), vec![node(sized(50., 10.), vec![])]);
    assert_boxes(
        node(rows(20.), vec![item]),
        &[[0., 0., 320., 20.], [0., 0., 50., 20.], [0., 0., 50., 10.]],
    );
    let lanes = node(
        columns(Display::GridLanes, &[20.]),
        vec![node(sized(50., 10.), vec![])],
    );
    assert_boxes(
        node(style(Display::Flex), vec![lanes]),
        &[[0., 0., 320., 10.], [0., 0., 20., 10.], [0., 0., 50., 10.]],
    );
    let mut narrow = rows(20.);
    narrow.size[0] = px(100.);
    assert_boxes(
        node(
            style(Display::Block),
            vec![node(narrow, vec![text(BoxStyle::default())])],
        ),
        &[
            [0., 0., 320., 20.],
            [0., 0., 100., 20.],
            [0., 0., 100., 20.],
        ],
    );
    let mut square = style(Display::GridLanes);
    square.position = Position::Relative;
    square.size = [px(100.); 2];
    let mut corner = sized(10., 10.);
    corner.position = Position::Absolute;
    (corner.inset[1], corner.inset[2]) = (px(0.), px(0.));
    let square = node(square, vec![node(corner, vec![])]);
    assert_boxes(
        node(style(Display::Block), vec![square]),
        &[
            [0., 0., 320., 100.],
            [0., 0., 100., 100.],
            [90., 90., 10., 10.],
        ],
    );
}

/// An item aligns in the space up to the next one in its lanes, or up to the container's
/// end. `stretch` ignores the maximum size, as in Chromium.
#[test]
fn a_grid_lanes_item_aligns_in_the_space_after_it() {
    let lanes = |align, item: BoxStyle| {
        let mut lanes = columns(Display::GridLanes, &[100.]);
        lanes.size[1] = px(90.);
        lanes.grid_container.align_items = GridAlignment::Standard(align);
        node(lanes, vec![text(item)])
    };
    let mut low = style(Display::Block);
    low.max_size[1] = px(20.);
    assert_boxes(
        lanes(AlignSelf::Stretch, low),
        &[[0., 0., 320., 90.], [0., 0., 100., 90.]],
    );
    assert_boxes(
        lanes(AlignSelf::Center, style(Display::Block)),
        &[[0., 0., 320., 90.], [0., 21., 100., 48.]],
    );
}

/// A negative margin takes room from the gap after its item, but does not move the next
/// item up past the start of this one.
#[test]
fn a_negative_margin_takes_the_gap_after_a_grid_lanes_item() {
    let lanes = |heights: &[(f32, f32)]| {
        let mut lanes = columns(Display::GridLanes, &[100.]);
        lanes.gap[1] = px(2.);
        let items = heights.iter().map(|&(margin, height)| {
            let mut item = style(Display::Block);
            item.margin[0] = px(margin);
            item.size[1] = px(height);
            node(item, vec![])
        });
        node(lanes, items.collect())
    };
    assert_boxes(
        lanes(&[(-4., 3.), (0., 0.)]),
        &[[0., 0., 320., 1.], [0., -4., 100., 3.], [0., 1., 100., 0.]],
    );
    assert_boxes(
        lanes(&[(0., 10.), (-4., 1.), (0., 0.)]),
        &[
            [0., 0., 320., 12.],
            [0., 0., 100., 10.],
            [0., 8., 100., 1.],
            [0., 12., 100., 0.],
        ],
    );
}

#[test]
fn a_text_fills_a_flow_root() {
    assert_boxes(
        node(style(Display::FlowRoot), vec![text(BoxStyle::default())]),
        &[[0., 0., 320., 16.], [0., 0., 320., 16.]],
    );
}

/// A flex line gives an item held at a limit that size and shares the rest among the others,
/// a shrinking one by the items' sizes, and factors below one take only their part (CSS
/// Flexbox 1 §9.7).
#[test]
fn a_flex_line_shares_what_its_items_limits_leave() {
    let item = |base: f32, min: f32, max: f32, grow: f32| {
        let mut item = style(Display::Block);
        item.size = [px(base), px(10.)];
        item.min_size[0] = px(min);
        item.max_size[0] = px(max);
        item.flex_grow = grow;
        item
    };
    for (width, items, used) in [
        (
            100.,
            vec![
                item(10., 0., 20., 1.),
                item(10., 0., 32., 1.),
                item(10., 0., 100., 1.),
            ],
            vec![20., 32., 48.],
        ),
        (
            60.,
            vec![item(80., 50., 90., 1.), item(40., 0., 90., 1.)],
            vec![50., 10.],
        ),
        (100., vec![item(0., 0., 100., 0.25)], vec![25.]),
    ] {
        let mut line = style(Display::Flex);
        line.size[0] = px(width);
        let mut boxes = vec![[0., 0., width, 10.]];
        let mut at = 0.;
        for size in used {
            boxes.push([at, 0., size, 10.]);
            at += size;
        }
        let items = items.into_iter().map(|item| node(item, vec![])).collect();
        assert_boxes(node(line, items), &boxes);
    }
}
