#![forbid(unsafe_code)]
//! Inline layout repairs, each reproduced here before it was made.
mod common;
#[path = "common/policies.rs"]
mod policies;
use common::*;
use exact_layout::*;

fn all_solvers() -> SolverRegistry {
    let mut r = registry();
    policies::register(&mut r);
    r
}

/// Runs to completion within `steps` slices, or fails: a layout that never
/// finishes is a failure, not a hang.
fn bounded(job: &mut LayoutJob, budget: u32, steps: u32) -> Result<AcceptedLayout, LayoutRefusal> {
    for _ in 0..steps {
        match job.step(&mut Budget::new(budget)) {
            Poll::Done(a) => return Ok(a),
            Poll::Refused(error) => return Err(error),
            Poll::Yielded => (),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let shaped = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                }
            }
        }
    }
    panic!("the layout did not finish in {steps} slices")
}

#[test]
fn an_undefined_central_baseline_refuses_the_paragraph() {
    let writing = Writing {
        mode: WritingMode::VerticalRl,
        ..Writing::default()
    };
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, BoxStyle { writing, ..block() });
    tree.set_text(root, "A".into());
    let mut solvers = registry();
    solvers.block = |_, kind| {
        Ok(Box::new(
            exact_layout_block::BlockFrame::new(kind)
                .with_font_services(Box::new(DeterministicShaper { em: f32::NAN })),
        ))
    };
    let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
    let mut offer = space(100);
    offer.writing = writing;
    job.start(root, offer, Solver::Block).unwrap();
    assert_eq!(
        bounded(&mut job, 1, 10_000).unwrap_err(),
        LayoutRefusal::InvalidLength(UnitDiagnostic::NanInput)
    );
    assert!(job.accepted_root().is_none());
}

#[test]
fn vertical_line_centers_split_odd_leading_from_the_right() {
    for (mode, height, first) in [
        (WritingMode::VerticalLr, 17, 9),
        (WritingMode::VerticalRl, 17, 8),
        (WritingMode::VerticalLr, 15, 8),
        (WritingMode::VerticalRl, 15, 7),
    ] {
        let mut tree = SimpleTree::default();
        let writing = Writing {
            mode,
            ..Writing::default()
        };
        let root = tree.insert(None, BoxStyle { writing, ..block() });
        tree.set_text(root, "A\u{2028}B".into());
        tree.set_text_style(
            root,
            TextStyle {
                line_height: Some(px(height)),
                ..TextStyle::default()
            },
        );
        let mut job = session(tree);
        let mut offer = space(100);
        offer.writing = writing;
        job.start(root, offer, Solver::Block).unwrap();
        let id = finish(&mut job, 1).root;
        let fragment = job.arena().get(id);
        assert_eq!(fragment.size.width, px(2 * height));
        assert_eq!(fragment.baselines.first, Some(px(first)));
        assert_eq!(fragment.baselines.last, Some(px(height + first)));
    }
}

#[test]
fn an_overflowing_line_without_height_ends_at_the_float_it_meets() {
    for line_height in [0, 1, 16] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let mut float = sized(40., 50.);
        float.float = FloatSide::Right;
        tree.insert(Some(root), float);
        let mut paragraph = sized(0., 16.);
        paragraph.margin[3] = LengthValue::Px(100.);
        paragraph.writing.direction = Direction::Rtl;
        let paragraph = tree.insert(Some(root), paragraph);
        let style = TextStyle {
            line_height: Some(px(line_height)),
            ..TextStyle::default()
        };
        tree.set_text_style(paragraph, style);
        tree.set_text(paragraph, "a".into());
        let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
        job.start(root, space(100), Solver::Block).unwrap();
        let root = bounded(&mut job, 1, 10_000).unwrap().root;
        let root = job.arena().get(root);
        let text = root.children.get(1).unwrap();
        let line = line_summaries(job.arena(), &job.arena().get(text.fragment))[0];
        assert_eq!(text.offset.x + line.1, px(44), "line height {line_height}");
    }
}

#[test]
fn a_line_spanning_a_float_stands_beside_it_even_without_outer_height() {
    // The shape resolver still leaves out a float without height.
    for (solvers, height, x) in [
        (registry(), 0., 30),
        (registry(), 1., 30),
        (all_solvers(), 0., 0),
        (all_solvers(), 1., 30),
    ] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        tree.insert(Some(root), sized(100., 10.));
        let mut float = sized(30., height);
        float.float = FloatSide::Left;
        tree.insert(Some(root), float);
        let mut paragraph = block();
        paragraph.margin[0] = LengthValue::Px(-5.);
        let paragraph = tree.insert(Some(root), paragraph);
        tree.set_text(paragraph, "a".into());
        let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
        job.start(root, space(100), Solver::Block).unwrap();
        let root = bounded(&mut job, 1, 10_000).unwrap().root;
        let root = job.arena().get(root);
        let text = root.children.get(2).unwrap();
        assert_eq!(text.offset.y, px(5));
        let lines = line_summaries(job.arena(), &job.arena().get(text.fragment));
        assert_eq!(lines[0].1, px(x));
    }
}

/// The place of a line of `length` 16 px characters, after floats of which the last can stand
/// in a block of its own width.
fn line_after(
    floats: &[(f32, f32, FloatSide)],
    holder: Option<f32>,
    margin: [f32; 2],
    length: usize,
    budget: u32,
) -> [LayoutUnit; 2] {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    for (i, &(width, height, side)) in floats.iter().enumerate() {
        let mut float = sized(width, height);
        float.float = side;
        float.clear = if i < 2 {
            ClearSide::None
        } else {
            ClearSide::Both
        };
        let mut parent = root;
        if let Some(width) = holder.filter(|_| i + 1 == floats.len()) {
            let mut wrapper = block();
            wrapper.size[0] = LengthValue::Px(width);
            parent = tree.insert(Some(root), wrapper);
            float.clear = ClearSide::Right;
        }
        tree.insert(Some(parent), float);
    }
    let mut paragraph = block();
    paragraph.margin[0] = LengthValue::Px(margin[0]);
    paragraph.margin[3] = LengthValue::Px(margin[1]);
    let paragraph = tree.insert(Some(root), paragraph);
    tree.set_text(paragraph, "a".repeat(length));
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
    job.start(root, space(200), Solver::Block).unwrap();
    let root = bounded(&mut job, budget, 10_000).unwrap().root;
    let root = job.arena().get(root);
    let text = root.children.get(floats.len()).unwrap();
    let line = line_summaries(job.arena(), &job.arena().get(text.fragment))[0];
    [text.offset.x + line.1, text.offset.y + line.2]
}

#[test]
fn a_line_tries_the_gaps_between_floats_in_the_order_of_an_independent_box() {
    // The gap from 110 to 180 px comes first once a later float ends it. Four characters fit
    // it, five need the gap from 0 to 180 px, and twelve fit neither.
    for (last, places) in [
        (0., [[0, 11], [0, 11], [0, 11], [0, 100]]),
        (30., [[110, 11], [0, 11], [0, 11], [0, 150]]),
        (170., [[110, 11], [0, 11], [0, 11], [0, 150]]),
    ] {
        let floats = [
            (20., 50., FloatSide::Right),
            (10., 10., FloatSide::Left),
            (110., 50., FloatSide::Left),
            (last, 50., FloatSide::Right),
        ];
        let floats = &floats[..if last == 0. { 3 } else { 4 }];
        for (length, place) in [4, 5, 11, 12].into_iter().zip(places) {
            for budget in [1, u32::MAX] {
                assert_eq!(
                    line_after(floats, None, [11., 0.], length, budget),
                    place.map(px),
                    "{length} characters before a {last} px float"
                );
            }
        }
    }
}

#[test]
fn a_later_float_closes_the_gap_beside_a_line() {
    // The later right float starts at 150 px, left of the gap from 180 px, or at 160 px in a
    // wider block, where it still reaches 180 px.
    for (holder, length, place) in [
        (170., 1, [130, 50]),
        (180., 1, [180, 0]),
        (170., 2, [130, 100]),
        (180., 2, [130, 100]),
    ] {
        let floats = [(180., 50., FloatSide::Left), (20., 50., FloatSide::Right)];
        for budget in [1, u32::MAX] {
            assert_eq!(
                line_after(&floats, Some(holder), [0., 130.], length, budget),
                place.map(px),
                "{length} characters after a {holder} px block"
            );
        }
    }
}

#[test]
fn a_line_that_passes_over_a_gap_hides_it_from_the_next_block() {
    // Two characters fit the gap from 160 px at the top. Three move below the first float, and
    // the line of the next block then prefers the gap from 120 px that starts there.
    let short: &[(f32, f32)] = &[(160., 50.), (120., 50.), (160., 20.), (140., 60.)];
    // Here two characters pass over the first gap already.
    let long: &[(f32, f32)] = &[
        (180., 40.),
        (160., 40.),
        (120., 50.),
        (160., 20.),
        (140., 60.),
    ];
    for (floats, height, width, indent, text, x) in [
        (short, 70., 200., 0., "aa", 160),
        (short, 70., 200., 0., "aaa", 120),
        // A hanging indent starts the line before the gap it takes.
        (short, 70., 200., -1., "aa", 160),
        (short, 70., 200., -8., "aaa", 160),
        (short, 70., 200., -7., "aaa", 120),
        // A word overflows the first gap where that gap is as wide as its paragraph.
        (short, 70., 40., 0., "aaa", 160),
        (short, 70., 80., 0., "aaa", 120),
        // The line after a forced break takes the first gap at its own height.
        (short, 82., 200., 0., "aaa\naa", 120),
        (short, 70., 200., 0., "aaa\na", 120),
        // The paragraph is taller than its line. A second line takes the first gap it meets.
        (long, 100., 200., 0., "aa", 120),
        (long, 100., 200., 0., "aa\na", 160),
    ] {
        for (nested, floating, budget) in [
            (false, false, 1),
            (false, true, 1),
            (true, false, 1),
            (true, true, u32::MAX),
        ] {
            let mut tree = SimpleTree::default();
            let root = tree.insert(None, block());
            for (i, &(width, height)) in floats.iter().enumerate() {
                let mut float = sized(width, height);
                float.float = if i + 1 == floats.len() {
                    FloatSide::Right
                } else {
                    FloatSide::Left
                };
                float.clear = ClearSide::Both;
                tree.insert(Some(root), float);
            }
            // An empty independent box reads the gaps at the top first.
            let mut empty = sized(0., 0.);
            empty.display = Display::FlowRoot;
            tree.insert(Some(root), empty);
            let mut paragraph = sized(width, height);
            paragraph.margin[3] = LengthValue::Px(200. - width);
            let mut first = tree.insert(Some(root), paragraph);
            if nested {
                first = tree.insert(Some(first), block());
            }
            let mut style = TextStyle {
                white_space: WhiteSpace::PreLine,
                ..TextStyle::default()
            };
            style.properties_mut().indent.amount = LengthValue::Px(indent);
            tree.set_text_style(first, style.clone());
            if floating {
                // A float before the last character breaks the text again from its first line.
                let inline = BoxStyle {
                    display: Display::Inline,
                    ..block()
                };
                let mut float = sized(5., 2.);
                float.float = FloatSide::Left;
                let outer = tree.insert(Some(first), inline.clone());
                let (before, last) = text.split_at(text.len() - 1);
                for part in [Some(before), None, Some(last)] {
                    let node = part.map_or(&float, |_| &inline).clone();
                    let node = tree.insert(Some(outer), node);
                    if let Some(text) = part {
                        tree.set_text_style(node, style.clone());
                        tree.set_text(node, text.into());
                    }
                }
            } else {
                tree.set_text(first, text.into());
            }
            let next = tree.insert(Some(root), block());
            tree.set_text(next, "aa".into());
            let mut job = LayoutReleases::default().into_job(1, 1, tree, registry());
            job.start(root, space(200), Solver::Block).unwrap();
            let root = bounded(&mut job, budget, 10_000).unwrap().root;
            let root = job.arena().get(root);
            let next = root.children.get(floats.len() + 2).unwrap();
            let line = line_summaries(job.arena(), &job.arena().get(next.fragment))[0];
            assert_eq!(
                [next.offset.x + line.1, next.offset.y + line.2],
                [px(x), px(height as i32)],
                "after {text:?} in {width} by {height} px, indent: {indent}, nested: {nested}, floating: {floating}"
            );
        }
    }
}

/// A paragraph of zero width beside a float finishes, with shape
/// exclusions enabled and disabled, and both give the same lines.
#[test]
fn a_zero_width_paragraph_beside_a_float_finishes_with_shapes_on_and_off() {
    let mut lines = vec![];
    for solver in [Solver::Block, Solver::Shapes] {
        let mut t = SimpleTree::default();
        let root = t.insert(None, block());
        t.insert(
            Some(root),
            BoxStyle {
                float: FloatSide::Left,
                ..sized(40., 30.)
            },
        );
        let paragraph = t.insert(Some(root), sized(0., 0.));
        t.set_style(
            paragraph,
            BoxStyle {
                size: [LengthValue::Px(0.), LengthValue::Auto],
                ..block()
            },
        );
        t.set_text(paragraph, "ab cd".into());
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, t, all_solvers());
        job.start(root, space(100), solver).unwrap();
        let a = bounded(&mut job, 64, 10_000).unwrap();
        let root_fragment = job.arena().get(a.root);
        let p = job
            .arena()
            .get(root_fragment.children.get(1).unwrap().fragment);
        lines.push(line_summaries(job.arena(), &p));
    }
    assert_eq!(lines[0], lines[1]);
}

/// A float, a line of text beside it, then a cleared empty block with a top
/// margin as the last child: the parent ends at the cleared block's border
/// edge, the float's bottom (deep seed 13131: the pinned browser's parent
/// is as tall as the float).
#[test]
fn a_parent_ends_at_a_last_cleared_empty_block_after_a_line_beside_a_float() {
    let mut t = SimpleTree::default();
    let root = t.insert(None, block());
    let parent = t.insert(Some(root), block());
    t.insert(
        Some(parent),
        BoxStyle {
            float: FloatSide::Left,
            ..sized(20., 40.)
        },
    );
    let text = t.insert(Some(parent), block());
    t.set_text(text, "ab".into());
    let cleared = t.insert(
        Some(parent),
        BoxStyle {
            clear: ClearSide::Both,
            margin: [
                LengthValue::Px(12.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
            ],
            ..block()
        },
    );
    let mut job = session(t);
    let a = run(&mut job, root, 200, u32::MAX);
    let scene = fresh_walk(job.arena(), a.root);
    let edge = scene.records[&(cleared, 0)].placement.offset.y;
    assert_eq!(edge, px(40));
    assert_eq!(scene.records[&(parent, 0)].geometry.size.height, px(40));
}

/// `vertical-align: calc(5px + 50%)` on a 20 px line height is a 15 px
/// shift, and `50%` a 10 px one, as their pixel equivalents are.
#[test]
fn percentage_and_calc_vertical_alignment_resolve_against_the_line_height() {
    fn layout(align: impl Fn(&mut SimpleTree) -> VerticalAlign) -> SceneModel {
        let mut t = SimpleTree::default();
        let root = t.insert(None, block());
        t.set_text(root, "a ".into());
        let span = t.insert(Some(root), BoxStyle::default());
        t.set_text(span, "b".into());
        let value = align(&mut t);
        t.set_text_style(
            span,
            TextStyle {
                vertical_align: value,
                line_height: Some(px(20)),
                ..Default::default()
            },
        );
        let mut job = session(t);
        let a = run(&mut job, root, 200, u32::MAX);
        fresh_walk(job.arena(), a.root)
    }
    let calc = layout(|t| {
        let id = t.calc.insert(CalcExpression {
            px: 5.,
            percent: "50".parse::<AuthoredPercentage>().unwrap(),
            ..Default::default()
        });
        VerticalAlign::Length(LengthValue::Calc(id))
    });
    let pixels = layout(|_| VerticalAlign::Length(LengthValue::Px(15.)));
    assert_eq!(calc, pixels);
    let percent = layout(|_| {
        VerticalAlign::Length(LengthValue::AuthoredPercent(
            "50".parse::<AuthoredPercentage>().unwrap(),
        ))
    });
    let ten = layout(|_| VerticalAlign::Length(LengthValue::Px(10.)));
    assert_eq!(percent, ten);
    assert_ne!(ten, layout(|_| VerticalAlign::Baseline));
}

/// Margins seed 10374: a right float 20 px tall with a 1 px bottom margin, a
/// 1 px block, then an empty block with a 20 px top margin that clears the
/// float. The pinned browser places the cleared block at 21 px and makes
/// the parent 21 px tall: the parent ends at the cleared block's border edge.
#[test]
fn a_parent_ends_at_a_cleared_empty_block_whose_margin_clearance_overrides() {
    let mut t = SimpleTree::default();
    let root = t.insert(None, block());
    let parent = t.insert(Some(root), block());
    t.insert(
        Some(parent),
        BoxStyle {
            float: FloatSide::Right,
            margin: [
                LengthValue::Px(0.),
                LengthValue::Px(0.),
                LengthValue::Px(1.),
                LengthValue::Px(0.),
            ],
            ..sized(0., 20.)
        },
    );
    t.insert(
        Some(parent),
        BoxStyle {
            size: [LengthValue::Auto, LengthValue::Px(1.)],
            ..block()
        },
    );
    let cleared = t.insert(
        Some(parent),
        BoxStyle {
            clear: ClearSide::Right,
            margin: [
                LengthValue::Px(20.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
                LengthValue::Px(0.),
            ],
            ..block()
        },
    );
    let mut job = session(t);
    let a = run(&mut job, root, 800, u32::MAX);
    let scene = fresh_walk(job.arena(), a.root);
    assert_eq!(scene.records[&(cleared, 0)].placement.offset.y, px(21));
    assert_eq!(scene.records[&(parent, 0)].geometry.size.height, px(21));
}
