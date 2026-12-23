//! A length inside a column reads the column's height once that is definite. A column as tall
//! as its content is laid out again only where one does, so a box that begins or stops to
//! read it must reach the boxes above. Every edit here equals a fresh layout of its result.
use exact_layout::*;

const ALL: bool = false;

type Change = fn(&mut BoxStyle);
use LengthValue::{Percent, Px};

fn zero_basis(s: &mut BoxStyle) {
    s.flex_basis = Percent(0.);
    s.flex_grow = 1.;
    s.min_size[1] = Px(0.);
}

fn full(s: &mut BoxStyle) {
    s.size[1] = Percent(1.);
}

/// What the column, and the box around it, can be.
const COLUMNS: &[(&str, Change)] = &[
    ("auto", |_| {}),
    ("row", |s| s.flex_direction = FlexDirection::Row),
    ("min", |s| s.min_size[1] = Px(50.)),
    ("max", |s| s.max_size[1] = Px(10.)),
    ("loose-max", |s| s.max_size[1] = Px(100.)),
    ("grow", |s| s.flex_grow = 1.),
    ("basis", |s| s.flex_basis = Px(50.)),
    ("wrap", |s| s.flex_wrap = FlexWrap::Wrap),
    ("block", |s| s.display = Display::Block),
    ("grid", |s| s.display = Display::Grid),
    ("full", full),
    ("padding", |s| s.padding = [Px(3.); 4]),
    ("px", |s| s.size[1] = Px(60.)),
    ("end", |s| s.justify_content = JustifyContent::End),
];

/// What the item can be.
const ITEMS: &[(&str, Change)] = &[
    ("zero", zero_basis),
    ("ten", |s| {
        zero_basis(s);
        s.flex_basis = Percent(0.1);
    }),
    ("full", full),
    ("zero-wrapping", |s| {
        zero_basis(s);
        s.flex_wrap = FlexWrap::Wrap;
    }),
    ("ten-wrapping", |s| {
        zero_basis(s);
        s.flex_basis = Percent(0.1);
        s.flex_wrap = FlexWrap::Wrap;
    }),
    ("auto", |_| {}),
    ("zero-half-wrapping", |s| {
        zero_basis(s);
        s.size[1] = Percent(0.5);
        s.flex_wrap = FlexWrap::Wrap;
    }),
    ("zero-half-growing", |s| {
        zero_basis(s);
        s.flex_grow = 0.5;
    }),
    ("zero-rigid", |s| {
        zero_basis(s);
        s.flex_grow = 0.;
    }),
    ("zero-and-half", |s| {
        zero_basis(s);
        s.size[1] = Percent(0.5);
    }),
    ("half", |s| s.size[1] = Percent(0.5)),
    ("px", |s| s.size[1] = Px(30.)),
    ("full-margin", |s| {
        full(s);
        s.margin[0] = Px(5.);
    }),
    ("full-margin-%", |s| {
        full(s);
        s.margin[0] = Percent(0.1);
    }),
    ("full-padding-%", |s| {
        full(s);
        s.padding[0] = Percent(0.1);
    }),
    ("full-min", |s| {
        full(s);
        s.min_size[1] = Px(40.);
    }),
    ("full-min-%", |s| {
        full(s);
        s.min_size[1] = Percent(0.5);
    }),
    ("full-max", |s| {
        full(s);
        s.max_size[1] = Px(10.);
    }),
    ("full-max-%", |s| {
        full(s);
        s.max_size[1] = Percent(0.5);
    }),
    ("full-grid", |s| {
        full(s);
        s.display = Display::Grid;
    }),
    ("full-content-box", |s| {
        full(s);
        s.box_sizing = BoxSizing::ContentBox;
        s.padding = [Px(3.); 4];
    }),
    ("full-gap-%", |s| {
        full(s);
        s.gap[1] = Percent(0.5);
    }),
    ("full-at-end", |s| {
        full(s);
        s.align_self = AlignSelf::End;
    }),
    ("full-ratio", |s| {
        full(s);
        s.aspect_ratio = Some(AspectRatio::new(2., 1.));
    }),
    ("full-inset-%", |s| {
        full(s);
        s.position = Position::Relative;
        s.inset[0] = Percent(0.5);
    }),
    ("full-basis", |s| {
        full(s);
        s.flex_basis = Px(8.);
    }),
];

/// How the item lays out what it holds, unless `ITEMS` says so.
const INSIDES: &[(&str, Change)] = &[
    ("column", |_| {}),
    ("block", |s| s.display = Display::Block),
    ("row", |s| s.flex_direction = FlexDirection::Row),
];

/// What stands beside the item.
const SIBLINGS: &[(&str, Change)] = &[
    ("none", |s| s.display = Display::None),
    ("px", |s| s.size = [Px(20.); 2]),
    ("absolute", |s| {
        s.position = Position::Absolute;
        s.size = [Px(20.); 2];
    }),
    ("empty", |_| {}),
    ("growing", |s| {
        s.flex_grow = 1.;
        s.size[0] = Px(20.);
        s.padding[0] = Px(20.);
    }),
];

/// What the item holds.
const CONTENTS: &[(&str, Change)] = &[
    ("16px", |s| s.size = [Px(40.), Px(16.)]),
    ("30px", |s| s.size = [Px(40.), Px(30.)]),
];

/// What varies. The first five are boxes in tree order: the box around the column, the column,
/// the item, what it holds and its sibling.
const PARTS: [(&str, &[(&str, Change)]); 6] = [
    ("around", COLUMNS),
    ("column", COLUMNS),
    ("item", ITEMS),
    ("content", CONTENTS),
    ("sibling", SIBLINGS),
    ("inside", INSIDES),
];
type Choice = [usize; 6];

/// The style of the box at `at`.
fn style(choice: Choice, at: usize) -> BoxStyle {
    let mut s = plain();
    if at == 2 {
        INSIDES[choice[5]].1(&mut s);
    }
    PARTS[at].1[choice[at]].1(&mut s);
    s
}

fn plain() -> BoxStyle {
    BoxStyle {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.,
        box_sizing: BoxSizing::BorderBox,
        ..Default::default()
    }
}

fn tree(choice: Choice) -> (SimpleTree, NodeKey, [NodeKey; 5]) {
    let mut tree = SimpleTree::default();
    let root = BoxStyle {
        size: [Px(320.), Px(400.)],
        ..plain()
    };
    let root = tree.insert(None, root);
    let mut keys = [root; 5];
    for (at, parent) in [None, Some(0), Some(1), Some(2), Some(1)]
        .into_iter()
        .enumerate()
    {
        let parent = parent.map_or(root, |above: usize| keys[above]);
        keys[at] = tree.insert(Some(parent), style(choice, at));
    }
    // A box of no size ends the item.
    tree.insert(Some(keys[2]), plain());
    (tree, root, keys)
}

type Boxes = Vec<(NodeKey, LayoutPoint, LayoutSize, LayoutRect)>;

fn lay_out(job: &mut LayoutSession, root: NodeKey, edits: &[(NodeKey, BoxStyle)]) -> Boxes {
    fn read(job: &LayoutSession, id: FragmentId, at: LayoutPoint, out: &mut Boxes) {
        let children: Vec<_> = job.arena().with(job.published_child(id), |f| {
            out.push((f.node, at, f.size, f.overflow));
            f.children.iter().copied().collect()
        });
        for child in children {
            read(job, child.fragment, child.offset, out);
        }
    }
    job.begin_txn();
    for (key, style) in edits {
        job.txn_set_style(*key, style.clone());
    }
    let space = ConstraintSpace {
        available: [
            Available::Definite(LayoutUnit::from_raw(320 * 64)),
            Available::MaxContent,
        ],
        new_formatting_context: true,
        ..Default::default()
    };
    let (roots, slices) = ([(root, space, Solver::Flex)], LayoutCheckpoints::default());
    let mut task = job.txn_revalidate_roots(&roots, &slices);
    let done = slices.run_to_completion(task.as_mut(), &mut Budget::new(u32::MAX));
    done.unwrap();
    drop(task);
    while !job.commit_txn(&mut Budget::new(u32::MAX)) {}
    let mut out = vec![];
    let id = job.accepted_fragment(root).unwrap();
    read(job, id, LayoutPoint::default(), &mut out);
    out
}

fn job(tree: SimpleTree, cold: bool) -> LayoutSession {
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory_with_measured_leaves);
    registry.flex = match cold {
        true => exact_layout_flex::flex_factory,
        false => exact_layout_flex::general_flex_factory,
    };
    exact_layout_grid::register_grid(&mut registry);
    LayoutReleases::default().into_job(1, 1, tree, registry)
}

/// The boxes of `choice` laid out afresh by the cold and by the general solver.
fn fresh(choice: Choice) -> [Boxes; 2] {
    [true, false].map(|cold| {
        let (tree, root, _) = tree(choice);
        lay_out(&mut job(tree, cold), root, &[])
    })
}

/// The same after an edit from `from`. A turn before that shows the boxes, since a
/// first layout records nothing that a later edit could trust.
fn edited(from: Choice, choice: Choice) -> [Boxes; 2] {
    let changed = (0..from.len()).find(|&i| from[i] != choice[i]).unwrap();
    let at = if changed == 5 { 2 } else { changed };
    [true, false].map(|cold| {
        let (mut tree, root, keys) = tree(from);
        let around = style(from, 0);
        let hidden = BoxStyle {
            display: Display::None,
            ..around.clone()
        };
        tree.set_style(keys[0], hidden);
        let mut job = job(tree, cold);
        lay_out(&mut job, root, &[]);
        lay_out(&mut job, root, &[(keys[0], around)]);
        lay_out(&mut job, root, &[(keys[at], style(choice, at))])
    })
}

fn name(choice: Choice) -> String {
    let part = |(i, c): (usize, usize)| format!("{} {}", PARTS[i].0, PARTS[i].1[c].0);
    let parts: Vec<_> = choice.into_iter().enumerate().map(part).collect();
    parts.join(", ")
}

/// The trees whose every edit is tried: all of them, or a few.
fn starts() -> Vec<Choice> {
    let mut starts = vec![[0; 6]];
    // The content is only edited, so all trees begin with the same.
    for (part, few) in [(0, 3), (1, 2), (2, 3), (3, 1), (4, 2), (5, 2)] {
        let all = if part == 3 { 1 } else { PARTS[part].1.len() };
        let count = if ALL { all } else { few };
        starts = starts
            .into_iter()
            .flat_map(|start| {
                (0..count).map(move |choice| {
                    let mut start = start;
                    start[part] = choice;
                    start
                })
            })
            .collect();
    }
    starts
}

/// How many edits of `starts` were tried, those that differ from a fresh layout and the trees
/// on which the solvers differ.
fn check(starts: &[Choice]) -> (usize, Vec<String>) {
    let (mut tried, mut wrong) = (0, vec![]);
    for &from in starts {
        for (part, (part_name, choices)) in PARTS.into_iter().enumerate() {
            for to in (0..choices.len()).filter(|&to| to != from[part]) {
                let mut choice = from;
                choice[part] = to;
                tried += 1;
                let (fresh, edited) = (fresh(choice), edited(from, choice));
                for (i, solver) in ["cold", "general"].into_iter().enumerate() {
                    if edited[i] != fresh[i] {
                        let (from, to) = (name(from), choices[to].0);
                        wrong.push(format!("EDIT {solver}: {from}: {part_name} to {to}"));
                    }
                }
                if fresh[0] != fresh[1] {
                    wrong.push(format!("FRESH: {}", name(choice)));
                }
            }
        }
    }
    (tried, wrong)
}

#[test]
fn an_edit_shows_in_every_box_whose_height_it_reads() {
    let starts = starts();
    let found: Vec<_> = std::thread::scope(|scope| {
        let parts = starts.chunks(starts.len().div_ceil(12));
        let threads: Vec<_> = parts.map(|part| scope.spawn(|| check(part))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let tried: usize = found.iter().map(|(tried, _)| tried).sum();
    let wrong: Vec<_> = found.into_iter().flat_map(|(_, wrong)| wrong).collect();
    let count = wrong.len();
    assert!(count == 0, "{count} of {tried}:\n{}", wrong.join("\n"));
}

/// The item that begins to grow, and the one with a basis of `0%`, stand far down a long list.
#[test]
fn an_item_that_begins_to_grow_shows_in_a_long_list() {
    let lay = |edit_first: bool| {
        let mut tree = SimpleTree::default();
        let root = BoxStyle {
            size: [Px(320.), Px(4000.)],
            ..plain()
        };
        let root = tree.insert(None, root);
        let list = tree.insert(Some(root), plain());
        let row = |height| BoxStyle {
            size: [Px(20.), Px(height)],
            ..plain()
        };
        for _ in 0..100 {
            tree.insert(Some(list), row(5.));
        }
        let mut zero = plain();
        zero_basis(&mut zero);
        let zero = tree.insert(Some(list), zero);
        tree.insert(Some(zero), row(16.));
        let last = BoxStyle {
            padding: [Px(20.), Px(0.), Px(0.), Px(0.)],
            ..plain()
        };
        let growing = BoxStyle {
            flex_grow: 1.,
            ..last.clone()
        };
        let last = tree.insert(Some(list), last);
        if edit_first {
            tree.set_style(last, growing);
            return lay_out(&mut job(tree, true), root, &[]);
        }
        let mut job = job(tree, true);
        lay_out(&mut job, root, &[]);
        let narrow = BoxStyle {
            size: [Px(300.), Px(4000.)],
            ..plain()
        };
        let wide = job.tree().style(root).clone();
        lay_out(&mut job, root, &[(root, narrow)]);
        lay_out(&mut job, root, &[(root, wide)]);
        lay_out(&mut job, root, &[(last, growing)])
    };
    assert_eq!(lay(false), lay(true));
}
