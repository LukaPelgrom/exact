//! Boxes measured in Chromium 159: both solvers give them.

use super::*;

/// A box, its children and, in a `BlockText` leaf, its number of words.
struct Tree(BoxStyle, Vec<Tree>, i32);

/// Words 40 px wide on lines 16 px high, with the first baseline at 12.
struct Words(i32);
impl MeasureLeaf for Words {
    fn natural_block_is_final(&self) -> bool {
        true
    }
    fn baseline_stays_in_box(&self) -> bool {
        false
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let word = support::px(40.).raw();
        let width = known[0].map_or(word * self.0, LayoutUnit::raw);
        let on_a_line = (width / word).max(1);
        let content = support::px(16. * ((self.0 + on_a_line - 1) / on_a_line) as f32);
        let width = LayoutUnit::from_raw(width);
        let mut m = LeafMetrics::fixed([width, known[1].unwrap_or(content)]);
        if known[0].is_none() {
            m.contributions[0].min_content = support::px(40.);
        }
        m.contributions[1] = MinMaxSizes::fixed(content);
        m.baseline = Some(support::px(12.));
        Ok(m)
    }
}

fn insert(
    tree: &mut SimpleTree,
    parent: Option<NodeKey>,
    Tree(style, kids, words): &Tree,
) -> NodeKey {
    let node = tree.insert(parent, style.clone());
    if style.leaf_sizing == LeafSizing::BlockText {
        let text = std::rc::Rc::new(Words(*words));
        tree.set_measured_leaf(node, tree.epoch(node), Some(text))
            .unwrap();
    }
    for kid in kids {
        insert(tree, Some(node), kid);
    }
    node
}

/// Appends the width, height, x and y of each box in tree order, from the root's corner.
fn boxes(t: &CanonicalTree, id: FragmentId, at: LayoutPoint, out: &mut Vec<[f64; 4]>) {
    let f = &t.fragments[id.0 as usize];
    out.push([f.size.width, f.size.height, at.x, at.y].map(|v| v.to_f64()));
    let mut kids: Vec<_> = f.children.iter().collect();
    kids.sort_by_key(|c| t.fragments[c.fragment.0 as usize].node.index);
    for c in kids {
        let at = LayoutPoint {
            x: at.x + c.offset.x,
            y: at.y + c.offset.y,
        };
        boxes(t, c.fragment, at, out);
    }
}

fn check(case: &str, tree: Tree, expected: &[[f64; 4]]) {
    let build = || {
        let mut out = SimpleTree::default();
        assert_eq!(LengthValue::Calc(out.calc.insert(calc_length())), calc());
        let root = insert(&mut out, None, &tree);
        (out, root)
    };
    let (cold, general, _) = solve(build);
    for (solver, t) in [("cold", &cold), ("general", &general)] {
        let mut got = vec![];
        boxes(t, t.root, LayoutPoint::default(), &mut got);
        assert_eq!(got, expected, "{case}, {solver}");
    }
}

fn px(v: f32) -> LengthValue {
    LengthValue::Px(v)
}

fn pct(v: f32) -> LengthValue {
    LengthValue::Percent(v)
}

const AUTO: LengthValue = LengthValue::Auto;
const FIT: LengthValue = LengthValue::Keyword(SizeKeyword::FitContent);
const MAX: LengthValue = LengthValue::Keyword(SizeKeyword::MaxContent);
const MIN: LengthValue = LengthValue::Keyword(SizeKeyword::MinContent);

fn calc_length() -> CalcExpression {
    CalcExpression {
        px: 6.,
        percent: "10".parse().unwrap(),
        ..Default::default()
    }
}

/// `calc(10% + 6px)`, the first length in the table of every tree.
fn calc() -> LengthValue {
    LengthValue::Calc(CalcTable::default().insert(calc_length()))
}

/// A flex container that does not shrink, edited by `edit`.
fn flex(edit: impl Fn(&mut BoxStyle), kids: Vec<Tree>) -> Tree {
    let mut style = BoxStyle {
        display: Display::Flex,
        flex_shrink: 0.,
        align_content: AlignContent::FlexStart,
        ..Default::default()
    };
    edit(&mut style);
    Tree(style, kids, 1)
}

fn column(edit: impl Fn(&mut BoxStyle), kids: Vec<Tree>) -> Tree {
    flex(
        |s| {
            s.flex_direction = FlexDirection::Column;
            edit(s);
        },
        kids,
    )
}

fn wrapping(edit: impl Fn(&mut BoxStyle), kids: Vec<Tree>) -> Tree {
    column(
        |s| {
            s.flex_wrap = FlexWrap::Wrap;
            edit(s);
        },
        kids,
    )
}

fn sized(width: f32, height: f32) -> Tree {
    flex(|s| s.size = [px(width), px(height)], vec![])
}

fn words(count: i32, edit: impl Fn(&mut BoxStyle)) -> Tree {
    let mut text = flex(edit, vec![]);
    text.0.display = Display::Block;
    text.0.leaf_sizing = LeafSizing::BlockText;
    text.2 = count;
    text
}

#[test]
fn a_wrapping_column_breaks_at_its_own_height_while_its_content_is_measured() {
    // Each page is a column. The wrapping column in it holds two boxes 20 px wide.
    let case = |name: &str, page: LengthValue, edit: fn(&mut BoxStyle), h: [f64; 4]| {
        let [first, second, column, all] = h;
        let inner = wrapping(
            edit,
            vec![sized(20., first as f32), sized(20., second as f32)],
        );
        check(
            name,
            self::column(|s| s.size = [px(300.), page], vec![inner]),
            &[
                [300., all, 0., 0.],
                [300., column, 0., 0.],
                [20., first, 0., 0.],
                [20., second, 20., 0.],
            ],
        );
    };
    let maximum = |s: &mut BoxStyle| s.max_size[1] = px(70.);
    case("maximum", AUTO, maximum, [32., 50., 50., 50.]);
    let height = |s: &mut BoxStyle| {
        s.size[1] = px(20.);
        s.flex_basis = px(0.);
    };
    case("height", AUTO, height, [8., 16., 16., 16.]);
    // A percentage does not resolve while the content is measured, so the content that the
    // automatic minimum or the maximum reads is one line tall.
    let height = |s: &mut BoxStyle| {
        s.size[1] = pct(1.);
        s.padding[2] = px(8.);
        s.flex_shrink = 1.;
    };
    case("percent height", px(150.), height, [46., 112., 158., 150.]);
    let maximum = |s: &mut BoxStyle| s.max_size[1] = pct(0.5);
    case("percent maximum", px(36.), maximum, [8., 12., 18., 36.]);
}

#[test]
fn a_wrapping_column_beside_a_positioned_box_breaks_at_its_maximum() {
    let placed = flex(
        |s| {
            s.position = Position::Absolute;
            s.margin[2] = AUTO;
        },
        vec![],
    );
    let maximum = |s: &mut BoxStyle| s.max_size[1] = px(70.);
    let inner = wrapping(maximum, vec![sized(20., 16.), sized(20., 60.)]);
    check(
        "maximum",
        column(|s| s.size[0] = px(300.), vec![placed, inner]),
        &[
            [300., 60., 0., 0.],
            [0., 0., 0., 0.],
            [300., 60., 0., 0.],
            [20., 16., 0., 0.],
            [20., 60., 20., 0.],
        ],
    );
}

#[test]
fn an_item_of_a_wrapping_column_sizes_its_line_at_its_used_height() {
    // The second item takes the 60 px the first leaves, which hold one of its two boxes.
    for align in [AlignItems::FlexStart, AlignItems::Stretch] {
        let grows = |s: &mut BoxStyle| {
            s.flex_grow = 1.;
            s.flex_basis = px(0.);
            s.min_size[1] = px(0.);
        };
        let page = |s: &mut BoxStyle| {
            s.size = [px(300.), px(100.)];
            s.align_items = align;
        };
        let inner = wrapping(grows, vec![sized(30., 40.), sized(50., 40.)]);
        check(
            &format!("{align:?}"),
            wrapping(page, vec![sized(10., 40.), inner]),
            &[
                [300., 100., 0., 0.],
                [10., 40., 0., 0.],
                [80., 60., 0., 40.],
                [30., 40., 0., 40.],
                [50., 40., 30., 40.],
            ],
        );
    }
    // The height of an item in a column of automatic height is not definite: percentages of
    // it do not resolve, for its width as for its height.
    let full = flex(|s| s.size = [px(50.), pct(1.)], vec![sized(50., 16.)]);
    let page = |s: &mut BoxStyle| {
        s.size[0] = px(300.);
        s.align_items = AlignItems::FlexStart;
    };
    check(
        "indefinite height",
        wrapping(page, vec![wrapping(|_| {}, vec![sized(30., 16.), full])]),
        &[
            [300., 32., 0., 0.],
            [50., 32., 0., 0.],
            [30., 16., 0., 0.],
            [50., 16., 0., 16.],
            [50., 16., 0., 16.],
        ],
    );
}

#[test]
fn an_item_fits_its_width_again_when_percentages_inside_it_resolve() {
    // The item is 0 tall, and so is the wrapping column in it, which breaks at that height.
    let inner = |s: &mut BoxStyle| {
        s.size[1] = pct(1.);
        s.flex_basis = px(0.);
        s.min_size[1] = px(0.);
    };
    let inner = wrapping(inner, vec![sized(200., 16.), sized(8., 0.)]);
    let page = |s: &mut BoxStyle| {
        s.size = [px(300.), px(400.)];
        s.align_items = AlignItems::FlexStart;
    };
    check(
        "resolved to zero",
        column(page, vec![column(|_| {}, vec![inner])]),
        &[
            [300., 400., 0., 0.],
            [208., 0., 0., 0.],
            [208., 0., 0., 0.],
            [200., 16., 0., 0.],
            [8., 0., 200., 0.],
        ],
    );
}

#[test]
fn a_wrapping_column_keeps_its_lines_at_an_indefinite_height() {
    // The margin takes 3 px from the 32 px of the first two boxes.
    let page = |height: LengthValue| {
        let last = flex(
            |s| {
                s.size = [px(20.), px(0.)];
                s.margin[2] = px(-3.);
            },
            vec![],
        );
        let start = |s: &mut BoxStyle| s.align_items = AlignItems::FlexStart;
        let inner = wrapping(start, vec![sized(30., 16.), sized(50., 16.), last]);
        column(|s| s.size = [px(300.), height], vec![inner])
    };
    check(
        "indefinite",
        page(AUTO),
        &[
            [300., 29., 0., 0.],
            [300., 29., 0., 0.],
            [30., 16., 0., 0.],
            [50., 16., 0., 16.],
            [20., 0., 0., 32.],
        ],
    );
    check(
        "definite",
        page(px(400.)),
        &[
            [300., 400., 0., 0.],
            [300., 29., 0., 0.],
            [30., 16., 0., 0.],
            [50., 16., 30., 0.],
            [20., 0., 30., 16.],
        ],
    );
}

#[test]
fn a_wrapping_column_counts_its_lines_with_items_at_their_max_content_width() {
    // Half of the second item's 200 px wraps its boxes into 48 px, which do not fit under
    // the first item.
    let half = flex(
        |s| {
            s.size[0] = pct(0.5);
            s.flex_wrap = FlexWrap::Wrap;
        },
        vec![sized(80., 24.), sized(120., 24.)],
    );
    let inner = wrapping(
        |s| s.size[1] = px(60.),
        vec![sized(200., 16.), flex(|_| {}, vec![half])],
    );
    check(
        "percentage inside",
        flex(|s| s.size[0] = px(10.), vec![inner]),
        &[
            [10., 60., 0., 0.],
            [400., 60., 0., 0.],
            [200., 16., 0., 0.],
            [200., 48., 200., 0.],
            [100., 48., 200., 0.],
            [80., 24., 200., 0.],
            [120., 24., 200., 24.],
        ],
    );
    // The first item's maximum wraps its boxes into 80 px, which leave no room for the
    // second in a line of 150 px.
    let capped = wrapping(
        |s| s.max_size[0] = px(50.),
        vec![flex(
            |s| s.flex_wrap = FlexWrap::Wrap,
            vec![sized(40., 40.), sized(40., 40.)],
        )],
    );
    let inner = wrapping(|s| s.size[1] = px(150.), vec![capped, sized(50., 96.)]);
    check(
        "maximum",
        flex(|s| s.size[0] = px(10.), vec![inner]),
        &[
            [10., 150., 0., 0.],
            [100., 150., 0., 0.],
            [50., 80., 0., 0.],
            [50., 80., 0., 0.],
            [40., 40., 0., 0.],
            [40., 40., 0., 40.],
            [50., 96., 50., 0.],
        ],
    );
}

#[test]
fn an_aligned_absolute_box_that_overflows_its_insets_stays_in_its_container() {
    let positioned = |align: AlignSelf, top: f32, bottom: f32, height: f32| {
        flex(
            |s| {
                s.position = Position::Absolute;
                s.align_self = align;
                s.grid_item.align_self = GridAlignment::Standard(align);
                s.inset = [px(top), AUTO, px(bottom), AUTO];
                s.size = [px(10.), px(height)];
            },
            vec![],
        )
    };
    let page = |edit: fn(&mut BoxStyle), kids: Vec<Tree>, tops: &[(f64, f64)]| {
        let mut expected = vec![[100., 40., 0., 0.]; 2];
        expected.extend(tops.iter().map(|&(height, y)| [10., height, 0., y]));
        let page = |s: &mut BoxStyle| {
            s.position = Position::Relative;
            s.size = [px(100.), px(40.)];
            edit(s);
        };
        check("absolute", flex(|_| {}, vec![flex(page, kids)]), &expected);
    };
    let kids = || {
        vec![
            positioned(AlignSelf::Center, 0., 10., 36.),
            positioned(AlignSelf::FlexEnd, 10., 0., 50.),
            positioned(AlignSelf::FlexEnd, 0., 20., 30.),
            positioned(AlignSelf::Auto, 0., 20., 30.),
            positioned(AlignSelf::Center, 10., 10., 30.),
        ]
    };
    let tops = [(36., 0.), (50., 0.), (30., 0.), (30., 0.), (30., 5.)];
    page(|_| {}, kids(), &tops);
    page(|s| s.display = Display::Block, kids(), &tops);
    // A scroll container reaches past the edge its content is scrolled to: the top one here.
    let kids = vec![
        positioned(AlignSelf::Center, 10., 10., 60.),
        positioned(AlignSelf::FlexEnd, 10., 0., 50.),
    ];
    let scrolls_up = |s: &mut BoxStyle| {
        s.overflow = [Overflow::Hidden; 2];
        s.flex_wrap = FlexWrap::WrapReverse;
    };
    page(scrolls_up, kids, &[(60., -20.), (50., -10.)]);
}

#[test]
fn a_percentage_basis_of_an_indefinite_height_is_the_content_height() {
    let item = |height: LengthValue| {
        let half = |s: &mut BoxStyle| {
            s.flex_basis = pct(0.5);
            s.size[1] = height;
        };
        flex(half, vec![])
    };
    let page = |s: &mut BoxStyle| s.size = [px(300.), px(100.)];
    check(
        "the item's own height",
        column(page, vec![column(|_| {}, vec![item(px(60.))])]),
        &[[300., 100., 0., 0.], [300., 0., 0., 0.], [300., 0., 0., 0.]],
    );
    // The row stretches the column, whose height is then definite.
    let stretched = column(|s| s.min_size[1] = px(50.), vec![item(AUTO)]);
    let row = flex(|_| {}, vec![stretched]);
    check(
        "stretched",
        flex(|s| s.size[0] = px(300.), vec![row]),
        &[
            [300., 50., 0., 0.],
            [0., 50., 0., 0.],
            [0., 50., 0., 0.],
            [0., 25., 0., 0.],
        ],
    );
}

#[test]
fn a_wrapping_column_breaks_at_a_height_its_flex_basis_overrides() {
    let case = |height: f32, kids: [[f32; 2]; 2], inner: [f64; 2], second: [f64; 2]| {
        let own = |s: &mut BoxStyle| {
            s.flex_basis = pct(0.5);
            s.size[1] = px(height);
        };
        let page = |s: &mut BoxStyle| {
            s.size[0] = px(300.);
            s.align_items = AlignItems::FlexStart;
        };
        let boxes = kids.map(|[w, h]| sized(w, h)).into();
        let [first, last] = kids.map(|k| k.map(f64::from));
        check(
            &format!("{height}"),
            column(page, vec![wrapping(own, boxes)]),
            &[
                [300., inner[1], 0., 0.],
                [inner[0], inner[1], 0., 0.],
                [first[0], first[1], 0., 0.],
                [last[0], last[1], second[0], second[1]],
            ],
        );
    };
    case(150., [[8., 10.], [80., 150.]], [88., 150.], [8., 0.]);
    // The lines break again at 112 px, which holds both boxes. The width stays.
    case(20., [[40., 112.], [10., 0.]], [50., 112.], [0., 112.]);
}

#[test]
fn a_wrapping_row_can_be_narrower_than_an_unshrinkable_basis() {
    let item = |basis: f32| {
        let fixed = |s: &mut BoxStyle| {
            s.flex_basis = px(basis);
            s.size[1] = px(10.);
        };
        flex(fixed, vec![])
    };
    let wraps = |s: &mut BoxStyle| {
        s.flex_wrap = FlexWrap::Wrap;
        s.flex_shrink = 1.;
    };
    let inner = flex(wraps, vec![item(120.), item(50.)]);
    check(
        "row",
        flex(|s| s.size[0] = px(90.), vec![inner]),
        &[
            [90., 20., 0., 0.],
            [90., 20., 0., 0.],
            [120., 10., 0., 0.],
            [50., 10., 0., 10.],
        ],
    );
}

#[test]
fn a_text_taller_than_its_box_keeps_its_baseline() {
    let text = |edit: fn(&mut BoxStyle)| words(1, edit);
    let case = |name: &str, text: Tree, height: f64, line: f64| {
        let page = |s: &mut BoxStyle| {
            s.size[0] = px(300.);
            s.align_items = AlignItems::Baseline;
        };
        let expected = [
            [300., line, 0., 0.],
            [40., height, 0., 0.],
            [10., 0., 40., line],
        ];
        check(name, flex(page, vec![text, sized(10., 0.)]), &expected);
    };
    case("height", text(|s| s.size[1] = px(5.)), 5., 12.);
    case("maximum", text(|s| s.max_size[1] = px(5.)), 5., 12.);
    // A scroll container's baseline stays in its border box.
    let scrolls = |s: &mut BoxStyle| {
        s.size[1] = px(5.);
        s.padding[2] = px(3.);
        s.overflow = [Overflow::Hidden; 2];
    };
    case("scroll container", text(scrolls), 8., 8.);
    let block = flex(|s| s.display = Display::Block, vec![text(scrolls)]);
    check(
        "scroll container in a block",
        flex(
            |s| s.align_items = AlignItems::Baseline,
            vec![block, sized(10., 0.)],
        ),
        &[
            [50., 8., 0., 0.],
            [40., 8., 0., 0.],
            [40., 8., 0., 0.],
            [10., 0., 40., 8.],
        ],
    );
}

#[test]
fn a_scroll_container_squeezed_by_its_row_gives_the_row_its_lower_edge_as_baseline() {
    let hidden = |s: &mut BoxStyle| s.overflow = [Overflow::Hidden; 2];
    let bordered = |s: &mut BoxStyle| {
        s.overflow = [Overflow::Hidden; 2];
        let [top, right, bottom, left] = [support::px(2.); 4];
        s.border = LayoutSides {
            top,
            right,
            bottom,
            left,
        };
    };
    for (text, width) in [(words(2, hidden), 80.), (words(2, bordered), 84.)] {
        let row = flex(|s| s.max_size[1] = px(10.), vec![text]);
        let block = flex(|s| s.display = Display::Block, vec![row]);
        let page = |s: &mut BoxStyle| {
            s.size[0] = px(320.);
            s.align_items = AlignItems::Baseline;
        };
        let squeezed = [width, 10., 0., 10.];
        check(
            "",
            flex(page, vec![block, sized(5., 20.)]),
            &[
                [320., 20., 0., 0.],
                squeezed,
                squeezed,
                squeezed,
                [5., 20., width, 0.],
            ],
        );
    }
}

#[test]
fn a_negative_end_margin_keeps_scrollable_overflow_at_the_item_start() {
    // The item starts 47 or 49 px in, and its 30 or 20 px of end padding follows.
    for (margin, expected) in [
        ([0., -70., 0., 40.], [77., 39.]),
        ([40., 0., -70., 0.], [49., 69.]),
    ] {
        let build = || {
            let mut out = SimpleTree::default();
            let item = |s: &mut BoxStyle| {
                s.size = [px(12.), px(10.)];
                s.margin = margin.map(px);
            };
            let scroller = |s: &mut BoxStyle| {
                s.size = [px(5.), px(5.)];
                s.padding = [9., 30., 20., 7.].map(px);
                s.overflow = [Overflow::Hidden; 2];
                s.align_items = AlignItems::FlexStart;
            };
            let root = insert(&mut out, None, &flex(scroller, vec![flex(item, vec![])]));
            (out, root)
        };
        let (cold, general, _) = solve(build);
        for t in [cold, general] {
            let scroll = t.fragments[t.root.0 as usize].scroll.as_ref().unwrap();
            let size = [scroll.overflow.width, scroll.overflow.height].map(|v| v.to_f64());
            assert_eq!(size, expected);
        }
    }
}

/// A row as wide as its content in a 300 px row.
fn shrunk(edit: impl Fn(&mut BoxStyle), kids: Vec<Tree>) -> Tree {
    flex(|s| s.size[0] = px(300.), vec![flex(edit, kids)])
}

#[test]
fn a_calc_minimum_keeps_its_pixels_without_a_basis() {
    let item = |edit: fn(&mut BoxStyle)| shrunk(|_| {}, vec![flex(edit, vec![])]);
    check(
        "height",
        item(|s| s.min_size[1] = calc()),
        &[[300., 6., 0., 0.], [0., 6., 0., 0.], [0., 6.59375, 0., 0.]],
    );
    // The minimum is 10% of the row's width in the end.
    check(
        "width",
        item(|s| s.min_size[0] = calc()),
        &[[300., 0., 0., 0.], [6., 0., 0., 0.], [6.59375, 0., 0., 0.]],
    );
}

#[test]
fn a_calc_margin_keeps_its_pixels_in_the_content_width() {
    let item = flex(|s| s.margin[3] = calc(), vec![sized(20., 10.)]);
    check(
        "margin",
        shrunk(|_| {}, vec![item]),
        &[
            [300., 10., 0., 0.],
            [26., 10., 0., 0.],
            [20., 10., 8.59375, 0.],
            [20., 10., 8.59375, 0.],
        ],
    );
}

#[test]
fn a_calc_gap_keeps_its_pixels_without_a_basis() {
    let boxes = || vec![sized(10., 10.), sized(10., 10.)];
    let gap = |s: &mut BoxStyle| s.gap[1] = calc();
    check(
        "row gap",
        column(
            |s| s.size[0] = px(300.),
            vec![wrapping(gap, boxes()), column(gap, boxes())],
        ),
        &[
            [300., 52., 0., 0.],
            [300., 26., 0., 0.],
            [10., 10., 0., 0.],
            [10., 10., 0., 16.],
            [300., 26., 0., 26.],
            [10., 10., 0., 26.],
            [10., 10., 0., 42.],
        ],
    );
    // The gap is 10% of the row's width in the end.
    check(
        "column gap",
        shrunk(|s| s.gap[0] = calc(), boxes()),
        &[
            [300., 10., 0., 0.],
            [26., 10., 0., 0.],
            [10., 10., 0., 0.],
            [10., 10., 18.59375, 0.],
        ],
    );
}

#[test]
fn a_percentage_gap_counts_once_the_column_height_is_definite() {
    // The column keeps the height of its text when the row stretches it.
    let gap = |s: &mut BoxStyle| s.gap[1] = pct(0.1);
    let inner = column(gap, vec![words(3, |_| {}), sized(5., 0.)]);
    let outer = column(|_| {}, vec![inner]);
    check(
        "gap",
        flex(|s| s.size[0] = px(300.), vec![outer]),
        &[
            [300., 16., 0., 0.],
            [120., 16., 0., 0.],
            [120., 16., 0., 0.],
            [120., 16., 0., 0.],
            [5., 0., 0., 17.59375],
        ],
    );
}

#[test]
fn a_relative_box_moves_by_a_percentage_of_a_stretched_height() {
    let relative = |s: &mut BoxStyle| {
        s.position = Position::Relative;
        s.inset[0] = pct(0.5);
    };
    let text = words(3, relative);
    let row = flex(|_| {}, vec![text]);
    check(
        "stretched",
        flex(|s| s.size[0] = px(300.), vec![row]),
        &[
            [300., 16., 0., 0.],
            [120., 16., 0., 0.],
            [120., 16., 0., 8.],
        ],
    );
    // The content raises the 20 px height, and 10% stays 2 px.
    let raised = |s: &mut BoxStyle| {
        s.size = [px(88.), px(20.)];
        s.min_size[1] = MIN;
    };
    let item = |s: &mut BoxStyle| {
        s.position = Position::Relative;
        s.size[1] = px(30.);
        s.inset[2] = pct(0.1);
    };
    check(
        "raised",
        column(raised, vec![flex(item, vec![])]),
        &[[88., 30., 0., 0.], [88., 30., 0., -2.]],
    );
}

#[test]
fn a_row_stretches_its_items_to_the_height_its_content_gives() {
    let row = |minimum: LengthValue, item: Tree| {
        let given = move |s: &mut BoxStyle| {
            s.size = [px(88.), px(20.)];
            s.min_size[1] = minimum;
        };
        flex(given, vec![item, sized(10., 59.)])
    };
    let expected = |item: [f64; 2]| {
        [
            [88., 59., 0., 0.],
            [item[0], item[1], 0., 0.],
            [10., 59., item[0], 0.],
        ]
    };
    let empty = || flex(|_| {}, vec![]);
    check("empty", row(MIN, empty()), &expected([0., 59.]));
    check("text", row(MAX, words(1, |_| {})), &expected([40., 59.]));
    let capped = flex(|s| s.max_size[1] = px(55.), vec![]);
    check("maximum", row(FIT, capped), &expected([0., 55.]));
    // An item that already has the raised height keeps the percentages of the given one.
    let inner = |s: &mut BoxStyle| {
        s.size = [px(5.), pct(1.)];
        s.margin[0] = px(39.);
    };
    let nested = flex(|s| s.min_size[1] = MIN, vec![flex(inner, vec![])]);
    check(
        "unchanged",
        row(MIN, nested),
        &[
            [88., 59., 0., 0.],
            [5., 59., 0., 0.],
            [5., 20., 0., 39.],
            [10., 59., 5., 0.],
        ],
    );
    // A maximum lowers the outer row from 400 px to its own 50 px minimum.
    let relative = |s: &mut BoxStyle| {
        s.position = Position::Relative;
        s.inset[2] = pct(0.5);
    };
    let inner = column(|s| s.max_size[1] = MAX, vec![flex(relative, vec![])]);
    let lowered = |s: &mut BoxStyle| {
        s.min_size[1] = px(50.);
        s.max_size[1] = FIT;
    };
    check(
        "lowered",
        flex(
            |s| s.size = [px(300.), px(400.)],
            vec![flex(lowered, vec![inner])],
        ),
        &[
            [300., 400., 0., 0.],
            [0., 50., 0., 0.],
            [0., 0., 0., 0.],
            [0., 0., 0., -25.],
        ],
    );
}

#[test]
fn a_growing_item_keeps_its_basis_under_a_keyword_height_limit() {
    let grows = |s: &mut BoxStyle| {
        s.flex_grow = 1.;
        s.flex_shrink = 1.;
        s.min_size[1] = px(0.);
    };
    let page = |inner: Tree| flex(|s| s.size = [px(300.), px(100.)], vec![inner]);
    let capped = column(|s| s.max_size[1] = MIN, vec![words(1, grows)]);
    check(
        "maximum",
        page(capped),
        &[[300., 100., 0., 0.], [40., 16., 0., 0.], [40., 16., 0., 0.]],
    );
    let raised = |s: &mut BoxStyle| {
        s.size[1] = px(10.);
        s.min_size[1] = FIT;
    };
    check(
        "minimum",
        page(column(raised, vec![words(1, grows)])),
        &[[300., 100., 0., 0.], [40., 16., 0., 0.], [40., 16., 0., 0.]],
    );
}

#[test]
fn a_fit_content_limit_is_the_content_size_being_found() {
    // The width of a text of five words in a box as wide as its content.
    let case = |name: &str, width: LengthValue, container: Tree, expected: [f64; 3]| {
        let mut container = container;
        container.0.size[0] = width;
        let [outer, inner, height] = expected;
        check(
            name,
            flex(|s| s.size[0] = px(300.), vec![container]),
            &[
                [300., height, 0., 0.],
                [outer, height, 0., 0.],
                [inner, height, 0., 0.],
            ],
        );
    };
    let minimum = |s: &mut BoxStyle| s.min_size[0] = FIT;
    let maximum = |s: &mut BoxStyle| s.max_size[0] = FIT;
    let row = |edit: fn(&mut BoxStyle)| flex(|_| {}, vec![words(5, edit)]);
    let stack = |edit: fn(&mut BoxStyle)| column(|_| {}, vec![words(5, edit)]);
    case("column, minimum", MIN, stack(minimum), [40., 40., 80.]);
    case("column, maximum", MIN, stack(maximum), [40., 40., 80.]);
    case("widest column", MAX, stack(minimum), [200., 200., 16.]);
    case("row, minimum", MIN, row(minimum), [40., 200., 16.]);
    // In a row, a width that cannot flex takes the narrowest fit.
    let narrow = |s: &mut BoxStyle| {
        s.size[0] = px(30.);
        s.min_size[0] = FIT;
    };
    case("row, width", MAX, row(narrow), [40., 40., 80.]);
    case("column, width", MAX, stack(narrow), [200., 200., 16.]);
}

#[test]
fn a_keyword_maximum_reads_the_content_of_an_item_with_a_width() {
    let item = |s: &mut BoxStyle| {
        s.size[0] = px(30.);
        s.flex_basis = px(120.);
        s.min_size[0] = px(0.);
        s.max_size[0] = MAX;
    };
    let inner = flex(|_| {}, vec![words(3, item)]);
    check(
        "basis",
        flex(|s| s.size[0] = px(300.), vec![inner]),
        &[
            [300., 16., 0., 0.],
            [120., 16., 0., 0.],
            [120., 16., 0., 0.],
        ],
    );
}

#[test]
fn a_wrapping_column_finds_a_keyword_width_at_its_flexed_height() {
    let inner = |s: &mut BoxStyle| {
        s.size[0] = MAX;
        s.min_size[1] = px(0.);
        s.flex_basis = px(0.);
    };
    let texts = vec![words(6, |_| {}), words(5, |_| {})];
    check(
        "basis",
        column(|s| s.size[0] = px(300.), vec![wrapping(inner, texts)]),
        &[
            [300., 0., 0., 0.],
            [440., 0., 0., 0.],
            [240., 16., 0., 0.],
            [200., 16., 240., 0.],
        ],
    );
}

#[test]
fn a_column_as_wide_as_its_text_gives_its_growing_item_a_definite_height() {
    let grow = |s: &mut BoxStyle| {
        s.flex_grow = 1.;
        s.flex_shrink = 1.;
        s.min_size[1] = px(0.);
    };
    let full = |s: &mut BoxStyle| {
        s.size[1] = pct(1.);
        s.padding[0] = px(8.);
    };
    let growing = flex(grow, vec![words(1, full)]);
    let text = column(|_| {}, vec![words(5, |_| {}), growing]);
    check(
        "",
        flex(|s| s.size = [px(300.), px(40.)], vec![text]),
        &[
            [300., 40., 0., 0.],
            [200., 40., 0., 0.],
            [200., 16., 0., 0.],
            [200., 24., 0., 16.],
            [40., 32., 0., 16.],
        ],
    );
}

#[test]
fn text_stretched_below_its_baseline_keeps_it() {
    let short = flex(|s| s.max_size[1] = px(10.), vec![words(1, |_| {})]);
    check(
        "",
        flex(
            |s| {
                s.size[0] = px(300.);
                s.align_items = AlignItems::Baseline;
            },
            vec![short, words(1, |_| {})],
        ),
        &[
            [300., 16., 0., 0.],
            [40., 10., 0., 0.],
            [40., 10., 0., 0.],
            [40., 16., 40., 0.],
        ],
    );
}

#[test]
fn a_percentage_of_a_definite_height_breaks_a_wrapping_column_in_two() {
    let percent = |s: &mut BoxStyle| {
        s.min_size[1] = px(0.);
        s.flex_basis = px(0.);
        s.size[1] = pct(1.);
    };
    let bordered = |s: &mut BoxStyle| {
        s.border = LayoutSides {
            top: support::px(1.),
            right: support::px(1.),
            bottom: support::px(1.),
            left: support::px(1.),
        };
    };
    let items = vec![
        flex(|s| s.min_size[0] = px(10.), vec![]),
        flex(bordered, vec![]),
    ];
    let fitted = column(|_| {}, vec![wrapping(percent, items)]);
    let outer = column(|s| s.align_items = AlignItems::FlexStart, vec![fitted]);
    check(
        "",
        column(|s| s.size = [px(300.), px(400.)], vec![outer]),
        &[
            [300., 400., 0., 0.],
            [300., 0., 0., 0.],
            [12., 0., 0., 0.],
            [12., 0., 0., 0.],
            [10., 0., 0., 0.],
            [2., 2., 10., 0.],
        ],
    );
}

#[test]
fn a_wrapping_column_stretched_to_another_width_breaks_its_lines_at_its_height() {
    let raised = |s: &mut BoxStyle| s.margin[0] = px(-14.);
    // The 16 px text does not fit below the empty box in the column's 2 px.
    let items = vec![flex(|_| {}, vec![]), words(1, |_| {}), flex(raised, vec![])];
    let inner = wrapping(|_| {}, items);
    check(
        "",
        wrapping(|s| s.size[0] = px(300.), vec![words(5, |_| {}), inner]),
        &[
            [300., 18., 0., 0.],
            [200., 16., 0., 0.],
            [200., 2., 0., 16.],
            [0., 0., 0., 16.],
            [40., 16., 0., 16.],
            [40., 0., 0., 18.],
        ],
    );
}

#[test]
fn a_wrapping_column_with_a_baseline_reads_the_min_content_width_of_an_item() {
    let rigid = |s: &mut BoxStyle| {
        s.flex_basis = px(120.);
        s.flex_shrink = 0.;
    };
    let narrow = |s: &mut BoxStyle| {
        s.size[0] = LengthValue::Keyword(SizeKeyword::MinContent);
        s.flex_wrap = FlexWrap::Wrap;
    };
    let items = vec![
        flex(narrow, vec![flex(rigid, vec![])]),
        flex(|s| s.align_self = AlignSelf::Baseline, vec![]),
    ];
    check(
        "",
        flex(|s| s.size[0] = px(300.), vec![wrapping(|_| {}, items)]),
        &[
            [300., 0., 0., 0.],
            [0., 0., 0., 0.],
            [0., 0., 0., 0.],
            [120., 0., 0., 0.],
            [0., 0., 0., 0.],
        ],
    );
}

#[test]
fn a_wrapping_column_breaks_where_a_percentage_minimum_makes_its_text_shorter() {
    // Without the minimum the text has 3 lines, for which the content width is 240 px.
    let text = words(5, |s| {
        s.size[0] = px(90.);
        s.min_size[0] = pct(0.5);
    });
    let stretch = |s: &mut BoxStyle| s.align_content = AlignContent::Stretch;
    let inner = wrapping(stretch, vec![text, words(6, |_| {})]);
    let centered = column(|s| s.align_items = AlignItems::Center, vec![inner]);
    check(
        "",
        column(|s| s.size = [px(300.), px(400.)], vec![centered]),
        &[
            [300., 400., 0., 0.],
            [300., 48., 0., 0.],
            [300., 48., 0., 0.],
            [150., 32., 0., 0.],
            [300., 16., 0., 32.],
        ],
    );
}

/// At its own content width such an item wraps a text that its layout gives more room, and
/// the row around the column gives the column the height of that layout.
#[test]
fn a_wrapping_column_breaks_for_any_percentage_width_inside_an_item_of_percentage_width() {
    let case = |name: &str, width: f32, count, edit: fn(&mut BoxStyle), row: [[f64; 2]; 3]| {
        let block = |s: &mut BoxStyle| (s.display, s.size[0]) = (Display::Block, pct(width));
        let items = vec![flex(block, vec![words(count, edit)]), sized(400., 0.)];
        let centered = |s: &mut BoxStyle| {
            s.size[0] = pct(1.);
            s.align_items = AlignItems::Center;
        };
        let centered = column(centered, vec![wrapping(|_| {}, items)]);
        let [column, item, text] = row.map(|[w, x]| [w, 16., x, 0.]);
        let page = [500., 16., 0., 0.];
        check(
            name,
            flex(|s| s.size[0] = px(500.), vec![centered]),
            &[page, page, column, item, text, [400., 0., column[2], 16.]],
        );
    };
    let overhangs = |s: &mut BoxStyle| (s.size[0], s.margin[1]) = (pct(1.), px(-8.));
    case(
        "negative margin",
        0.5,
        2,
        overhangs,
        [[472., 14.], [236., 14.], [236., 14.]],
    );
    let whole = [[500., 0.], [500., 0.], [250., 0.]];
    case("width", 1., 3, |s| s.size[0] = pct(0.5), whole);
    case("maximum", 1., 3, |s| s.max_size[0] = pct(0.5), whole);
    let padded = [[480., 10.], [240., 10.], [240., 10.]];
    case("padding", 0.5, 2, |s| s.padding[3] = pct(0.1), padded);
    let inset = [[480., 10.], [240., 10.], [216., 34.]];
    case("margin", 0.5, 2, |s| s.margin[3] = pct(0.1), inset);
}

#[test]
fn a_wrapping_column_breaks_for_a_flex_basis_inside_an_item_of_percentage_width() {
    // At the content width of 160 px each text gets 80, too little for the second.
    let share = |count| {
        let whole = |s: &mut BoxStyle| (s.flex_grow, s.flex_basis) = (1., px(0.));
        words(count, whole)
    };
    let row = flex(|s| s.size[0] = pct(1.), vec![share(1), share(3)]);
    let centered = |s: &mut BoxStyle| {
        s.size[0] = pct(1.);
        s.align_items = AlignItems::Center;
    };
    let centered = column(centered, vec![wrapping(|_| {}, vec![row, sized(400., 0.)])]);
    let page = [500., 16., 0., 0.];
    check(
        "",
        flex(|s| s.size[0] = px(500.), vec![centered]),
        &[
            page,
            page,
            page,
            page,
            [250., 16., 0., 0.],
            [250., 16., 250., 0.],
            [400., 0., 0., 16.],
        ],
    );
}

/// A percentage minimum further inside counts under an item whose own width is a percentage.
#[test]
fn a_wrapping_column_breaks_for_a_percentage_minimum_inside_an_item_of_percentage_width() {
    let page = |item: Tree| {
        let inner = wrapping(|_| {}, vec![item, words(6, |_| {})]);
        let centered = column(|s| s.align_items = AlignItems::Center, vec![inner]);
        column(|s| s.size = [px(300.), px(400.)], vec![centered])
    };
    let text = || {
        words(5, |s| {
            s.size[0] = px(90.);
            s.min_size[0] = pct(0.5);
        })
    };
    let whole = |s: &mut BoxStyle| s.size[0] = pct(1.);
    let [outer, inner, item] = [
        [300., 48., 0., 0.],
        [300., 48., 0., 0.],
        [300., 32., 0., 0.],
    ];
    let [text_box, last] = [[150., 32., 0., 0.], [300., 16., 0., 32.]];
    let page_box = [300., 400., 0., 0.];
    check(
        "an item",
        page(flex(whole, vec![text()])),
        &[page_box, outer, inner, item, text_box, last],
    );
    check(
        "a box in an item",
        page(column(whole, vec![column(|_| {}, vec![text()])])),
        &[page_box, outer, inner, item, item, text_box, last],
    );
    check(
        "an item of automatic width",
        page(flex(|_| {}, vec![text()])),
        &[
            page_box,
            [300., 64., 0., 0.],
            [240., 64., 30., 0.],
            [240., 48., 30., 0.],
            [120., 48., 30., 0.],
            [240., 16., 30., 48.],
        ],
    );
}
