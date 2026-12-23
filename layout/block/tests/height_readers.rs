//! A length inside a column reads the column's height once that is definite. A column as tall
//! as its content is laid out again only where one does, so a box that begins or stops to
//! read it must reach the boxes above. Every edit here equals a fresh layout of its result.
use exact_layout::*;

const ALL: bool = false;
const SEED: u64 = 1;

type Change = fn(&mut BoxStyle);
use LengthValue::{Auto, Percent, Px};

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
    ("px-by-basis", |s| {
        s.flex_basis = Px(36.);
        s.size[1] = Px(60.);
    }),
    ("zero-px", |s| {
        zero_basis(s);
        s.size[1] = Px(60.);
        s.min_size[1] = Auto;
    }),
    ("row-centered", |s| {
        s.flex_direction = FlexDirection::Row;
        s.align_items = AlignItems::Center;
    }),
    ("row-px", |s| {
        s.flex_direction = FlexDirection::Row;
        s.size[1] = Px(60.);
    }),
    ("row-max", |s| {
        s.flex_direction = FlexDirection::Row;
        s.max_size[1] = Px(25.);
    }),
    ("row-wrapping", |s| {
        s.flex_direction = FlexDirection::Row;
        s.flex_wrap = FlexWrap::Wrap;
    }),
    ("self-centered", |s| s.align_self = AlignSelf::Center),
    ("absolute", |s| s.position = Position::Absolute),
    ("absolute-held", |s| {
        s.position = Position::Absolute;
        s.inset = [Px(0.); 4];
    }),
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
    ("px-low", |s| s.size[1] = Px(10.)),
    ("min-row", |s| {
        s.flex_direction = FlexDirection::Row;
        s.min_size[1] = Px(50.);
    }),
    ("max-%", |s| s.max_size[1] = Percent(0.5)),
    ("max-%-row", |s| {
        s.flex_direction = FlexDirection::Row;
        s.max_size[1] = Percent(0.5);
    }),
    ("shrinks", |s| {
        s.flex_shrink = 1.;
        s.min_size[1] = Px(0.);
    }),
    ("shrinks-row", |s| {
        s.flex_direction = FlexDirection::Row;
        s.flex_shrink = 1.;
        s.min_size[1] = Px(0.);
    }),
    ("shrinks-clipped", |s| {
        s.flex_shrink = 1.;
        s.overflow = [Overflow::Hidden; 2];
    }),
    ("basis-low", |s| {
        s.flex_basis = Px(10.);
        s.min_size[1] = Px(0.);
    }),
    ("basis-%", |s| {
        s.flex_basis = Percent(0.1);
        s.min_size[1] = Px(0.);
    }),
    ("zero", |s| {
        s.flex_basis = Px(0.);
        s.flex_grow = 1.;
        s.min_size[1] = Px(0.);
    }),
    ("zero-%", |s| {
        s.flex_basis = Percent(0.);
        s.flex_grow = 1.;
        s.min_size[1] = Px(0.);
    }),
    ("grid-px", |s| {
        s.display = Display::Grid;
        s.grid.rows = [GridTrackSize::Length(Px(10.))].into_iter().collect();
    }),
    ("grid-fr", |s| {
        s.display = Display::Grid;
        s.grid.rows = [GridTrackSize::Fr(1.)].into_iter().collect();
    }),
    ("grid-%", |s| {
        s.display = Display::Grid;
        s.grid.rows = [GridTrackSize::Length(Percent(0.5))].into_iter().collect();
    }),
    ("grid-max", |s| {
        s.display = Display::Grid;
        s.max_size[1] = Px(25.);
    }),
    ("ratio", |s| {
        s.size[0] = Px(40.);
        s.aspect_ratio = Some(AspectRatio::new(4., 1.));
        s.min_size[1] = Px(0.);
    }),
    ("half", |s| s.size[1] = Percent(0.5)),
    ("negative-margin", |s| s.margin[2] = Px(-10.)),
];

/// What the item can be.
const ITEMS: &[(&str, Change)] = &[
    ("zero", zero_basis),
    ("ten", |s| {
        zero_basis(s);
        s.flex_basis = Percent(0.1);
    }),
    ("full", full),
    ("zero-px", |s| {
        zero_basis(s);
        s.size[1] = Px(150.);
        s.min_size[1] = Auto;
    }),
    ("zero-px-least-0", |s| {
        zero_basis(s);
        s.size[1] = Px(150.);
    }),
    ("px-basis-px", |s| {
        // Its minimum makes it as tall as what it holds.
        s.flex_basis = Px(16.);
        s.size[1] = Px(150.);
    }),
    ("px", |s| s.size[1] = Px(30.)),
    ("wrapping", |s| s.flex_wrap = FlexWrap::Wrap),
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
    ("clipped", |s| s.overflow = [Overflow::Hidden; 2]),
    ("wrapping-clipped", |s| {
        s.flex_wrap = FlexWrap::Wrap;
        s.overflow = [Overflow::Hidden; 2];
    }),
    ("wrapping-px-wide", |s| {
        s.flex_wrap = FlexWrap::Wrap;
        s.size[0] = Px(40.);
    }),
    ("wrapping-start", |s| {
        s.flex_wrap = FlexWrap::Wrap;
        s.align_self = AlignSelf::Start;
    }),
    ("wrapping-max", |s| {
        s.flex_wrap = FlexWrap::Wrap;
        s.max_size[1] = Px(25.);
    }),
    ("wrapping-min", |s| {
        s.flex_wrap = FlexWrap::Wrap;
        s.min_size[1] = Px(50.);
    }),
    ("wrapping-shrinks", |s| {
        s.flex_wrap = FlexWrap::Wrap;
        s.flex_shrink = 1.;
        s.min_size[1] = Px(0.);
    }),
    ("wrapping-full", |s| {
        full(s);
        s.flex_wrap = FlexWrap::Wrap;
    }),
    ("wrapping-max-%", |s| {
        s.flex_wrap = FlexWrap::Wrap;
        s.max_size[1] = Percent(0.5);
    }),
];

/// How the item lays out what it holds, unless `ITEMS` says so.
const INSIDES: &[(&str, Change)] = &[
    ("column", |_| {}),
    ("block", |s| s.display = Display::Block),
    ("row", |s| s.flex_direction = FlexDirection::Row),
];

/// What follows in the item.
const LASTS: &[(&str, Change)] = &[
    ("20px", |s| s.size = [Px(20.); 2]),
    // It counts as a reader without being one.
    ("hidden-half", |s| {
        s.display = Display::None;
        s.size[1] = Percent(0.5);
    }),
];

/// What stands beside the column.
const NEIGHBOURS: &[(&str, Change)] = &[
    ("none", |s| s.display = Display::None),
    ("tall", |s| s.size = [Px(20.), Px(70.)]),
];

/// The outermost box.
const ROOTS: &[(&str, Change)] = &[
    ("column", |s| s.size = [Px(320.), Px(400.)]),
    ("block", |s| s.display = Display::Block),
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
    ("auto", |s| s.size[0] = Px(40.)),
    ("max-half", |s| {
        s.size[0] = Px(40.);
        s.max_size[1] = Percent(0.5);
    }),
    ("half", |s| s.size = [Px(40.), Percent(0.5)]),
    ("30px", |s| s.size = [Px(40.), Px(30.)]),
    ("negative-margin", |s| {
        s.size = [Px(40.), Px(16.)];
        s.margin[0] = Px(-5.);
    }),
    ("min-%", |s| {
        s.size = [Px(20.), Px(16.)];
        s.min_size[0] = Percent(0.5);
    }),
];

/// The box that each of `PARTS` is a property of. The boxes are the one around the column, the
/// column, the item, what it holds, its sibling, the box beside the column, the one after what the item holds and the root.
const BOX: [usize; 9] = [0, 1, 2, 3, 4, 5, 6, ROOT, 2];
const ROOT: usize = 7;

/// What varies.
const PARTS: [(&str, &[(&str, Change)]); 9] = [
    ("around", COLUMNS),
    ("column", COLUMNS),
    ("item", ITEMS),
    ("content", CONTENTS),
    ("sibling", SIBLINGS),
    ("neighbour", NEIGHBOURS),
    ("last", LASTS),
    ("root", ROOTS),
    ("inside", INSIDES),
];
type Choice = [usize; 9];

/// The style of the box at `at`.
fn style(choice: Choice, at: usize) -> BoxStyle {
    let mut s = plain();
    if at == 2 {
        INSIDES[choice[8]].1(&mut s);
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

/// The tree and its boxes, in the order of `BOX`.
fn tree(choice: Choice) -> (SimpleTree, [NodeKey; 8]) {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, style(choice, ROOT));
    let mut keys = [root; 8];
    for (at, parent) in [ROOT, 0, 1, 2, 1, 0, 2].into_iter().enumerate() {
        keys[at] = tree.insert(Some(keys[parent]), style(choice, at));
    }
    let held = BoxStyle {
        size: [Px(20.), Px(8.)],
        ..plain()
    };
    tree.insert(Some(keys[3]), held);
    (tree, keys)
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
    let solver = job.tree().style(root).display.child_solver();
    let width = LayoutUnit::from_raw(320 * 64);
    let space = ConstraintSpace {
        percent_basis: [Some(width), None],
        available: [Available::Definite(width), Available::MaxContent],
        new_formatting_context: true,
        ..Default::default()
    };
    let (roots, slices) = ([(root, space, solver)], LayoutCheckpoints::default());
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
        let (tree, keys) = tree(choice);
        lay_out(&mut job(tree, cold), keys[ROOT], &[])
    })
}

/// The box in which `from` and `choice` differ, and its style in `choice`.
fn edit(keys: &[NodeKey], from: Choice, choice: Choice) -> (NodeKey, BoxStyle) {
    let at = BOX[(0..from.len()).find(|&i| from[i] != choice[i]).unwrap()];
    (keys[at], style(choice, at))
}

/// What comes before the edit. A first layout records nothing that a later edit could trust.
#[derive(Clone, Copy, Debug)]
enum Before {
    First,
    /// A turn that shows the boxes.
    Shown,
    /// An edit of another box or property, from this tree.
    Edited(Choice),
}

/// The same after an edit from `from`.
fn edited(from: Choice, choice: Choice, before: Before) -> [Boxes; 2] {
    [true, false].map(|cold| {
        let start = match before {
            Before::Edited(start) => start,
            _ => from,
        };
        let (mut tree, keys) = tree(start);
        let first = match before {
            Before::First => None,
            Before::Shown => {
                let around = style(from, 0);
                let hidden = BoxStyle {
                    display: Display::None,
                    ..around.clone()
                };
                tree.set_style(keys[0], hidden);
                Some((keys[0], around))
            }
            Before::Edited(start) => Some(edit(&keys, start, from)),
        };
        let mut job = job(tree, cold);
        lay_out(&mut job, keys[ROOT], &[]);
        if let Some(first) = first {
            lay_out(&mut job, keys[ROOT], &[first]);
        }
        lay_out(&mut job, keys[ROOT], &[edit(&keys, from, choice)])
    })
}

fn name(choice: Choice) -> String {
    let part = |(i, c): (usize, usize)| format!("{} {}", PARTS[i].0, PARTS[i].1[c].0);
    let parts: Vec<_> = choice.into_iter().enumerate().map(part).collect();
    parts.join(", ")
}

/// The trees whose every edit is tried: some that hold an item which reads the height or is
/// excused from it, or many of all that the properties make.
fn starts() -> Vec<Choice> {
    if ALL {
        let mut state = SEED;
        let mut below = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 16) as usize % n
        };
        return (0..30_000)
            .map(|_| PARTS.map(|(_, choices)| below(choices.len())))
            .collect();
    }
    let mut starts = vec![[0; 9]];
    for (part, few) in [7, 2, 4, 3, 2, 1, 1, 1, 2].into_iter().enumerate() {
        starts = starts
            .into_iter()
            .flat_map(|start| {
                (0..few).map(move |choice| {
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
                let fresh = fresh(choice);
                // Before an edit inside, the surroundings change.
                let mut start = from;
                let other = if part == 0 { 1 + tried % 8 } else { 0 };
                let there = PARTS[other].1.len();
                start[other] = (from[other] + 1 + tried % (there - 1)) % there;
                for before in [Before::First, Before::Shown, Before::Edited(start)] {
                    let edited = edited(from, choice, before);
                    for (i, solver) in ["cold", "general"].into_iter().enumerate() {
                        if edited[i] != fresh[i] {
                            let (from, to) = (name(from), choices[to].0);
                            let turn = match before {
                                Before::Edited(start) => {
                                    format!(
                                        "second (from {} {})",
                                        PARTS[other].0, PARTS[other].1[start[other]].0
                                    )
                                }
                                before => format!("{before:?}").to_lowercase(),
                            };
                            wrong
                                .push(format!("EDIT {solver}-{turn}: {from}: {part_name} to {to}"));
                        }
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

/// In a column a flex basis replaces the item's height in pixels, so what is inside the item
/// reads the column's height, once that is definite.
#[test]
fn a_box_that_begins_to_read_through_a_replaced_height_shows() {
    let find = |part: usize, name: &str| {
        let found = PARTS[part].1.iter().position(|c| c.0 == name);
        found.unwrap()
    };
    let choice = |[around, item, content]: [&str; 3]| {
        let mut choice = [0; 9];
        choice[0] = find(0, around);
        choice[2] = find(2, item);
        choice[3] = find(3, content);
        choice[4] = find(4, "px");
        choice[7] = find(7, "block");
        choice
    };
    let edits = [
        (["row", "zero-px", "auto"], ["row", "zero-px", "max-half"]),
        (["row", "zero-px", "auto"], ["row", "zero-px", "half"]),
        (["row", "px-basis-px", "half"], ["row", "auto", "half"]),
        (
            ["row-centered", "zero-px", "half"],
            ["row", "zero-px", "half"],
        ),
        (
            ["row-centered", "zero-px", "max-half"],
            ["row", "zero-px", "max-half"],
        ),
    ];
    for (from, to) in edits {
        let what = format!("{from:?} to {to:?}");
        // The row around the column does not stretch it at first.
        let start = if from[0] == "row" {
            "row-centered"
        } else {
            "row-px"
        };
        let start = choice([start, from[1], from[2]]);
        let (from, to) = (choice(from), choice(to));
        for before in [Before::First, Before::Shown, Before::Edited(start)] {
            assert_eq!(edited(from, to, before), fresh(to), "{before:?}, {what}");
        }
    }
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
