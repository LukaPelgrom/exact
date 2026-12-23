//! Inline alignment of block-level boxes in block flow (CSS Box Alignment 3
//! §6.1): counted child layouts cold, cached and after one child's edit at
//! two sizes eightfold apart, and edited layouts equal to fresh ones under
//! generated edits.
#![cfg(debug_assertions)]
use super::common;
use common::*;
use exact_layout::*;
use std::{cell::Cell, rc::Rc};

fn aligned(justify: AlignSelf) -> BoxStyle {
    let mut style = block();
    style.grid_container.justify_items = GridAlignment::Standard(justify);
    style
}

fn aligned_registry() -> SolverRegistry {
    registry().with_configured_factory(|q| {
        (q.solver == Solver::Block).then(|| {
            Ok(
                Box::new(exact_layout_block::BlockFrame::new(&q.kind).with_block_alignment())
                    as Box<dyn SolverFrame>,
            )
        })
    })
}

#[test]
fn legacy_alignment_places_normal_blocks_at_their_used_width() {
    for budget in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let mut parent = aligned(AlignSelf::Center);
        parent.grid_container.legacy_text_align = true;
        let root = tree.insert(None, parent);
        let normal = |width| {
            let mut child = sized(width, 8.);
            child.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Normal);
            child
        };
        let mut limited = normal(0.);
        limited.size[0] = LengthValue::Auto;
        limited.max_size[0] = LengthValue::Px(40.);
        tree.insert(Some(root), limited);
        tree.insert(Some(root), sized(40., 8.));
        tree.insert(Some(root), normal(140.));
        let mut margin = normal(40.);
        margin.margin[1] = LengthValue::Auto;
        tree.insert(Some(root), margin);
        let mut stretch = normal(40.);
        stretch.grid_item.justify_self = GridAlignment::Standard(AlignSelf::Stretch);
        tree.insert(Some(root), stretch);
        let releases = LayoutReleases::default();
        let mut job = releases.job(1, 1, tree, aligned_registry());
        for (align, width, x) in [
            (TextAlign::Right, 100, 60),
            (TextAlign::Center, 100, 30),
            (TextAlign::Left, 100, 0),
            (TextAlign::Right, 120, 80),
        ] {
            let applied = job.write(move |tree| {
                tree.set_text_style(
                    root,
                    TextStyle {
                        text_align: align,
                        ..Default::default()
                    },
                );
            });
            assert_eq!(applied, WriteDisposition::Applied);
            let id = run(&mut job, root, width, budget).root;
            let boxes: Vec<_> = job
                .arena()
                .get(id)
                .children
                .iter()
                .map(|c| (c.offset.x, job.arena().get(c.fragment).size.width))
                .collect();
            assert_eq!(
                boxes,
                [(x, 40), ((width - 40) / 2, 40), (0, 140), (0, 40), (0, 40)]
                    .map(|(x, w)| (px(x), px(w)))
            );
        }
    }
}

#[test]
fn a_text_only_edit_moves_a_nested_block_and_rolls_back() {
    let text = |text_align| TextStyle {
        text_align,
        ..Default::default()
    };
    let offset = |job: &LayoutJob| {
        let root = job.arena().get(job.accepted_root().unwrap());
        let placed = root.children.get(0).unwrap();
        let parent = job.arena().get(job.published_child(placed.fragment));
        parent.children.get(0).unwrap().offset.x
    };
    for limit in [1, u32::MAX] {
        let mut tree = SimpleTree::default();
        let root = tree.insert(None, block());
        let mut style = block();
        style.grid_container.legacy_text_align = true;
        let parent = tree.insert(Some(root), style);
        tree.set_text_style(parent, text(TextAlign::Left));
        tree.insert(Some(parent), sized(40., 10.));
        let mut job = LayoutReleases::default().into_job(1, 1, tree, aligned_registry());
        let roots = [(root, space(100), Solver::Block)];
        let slices = LayoutCheckpoints::default();
        let revalidate = |job: &mut LayoutJob| {
            let mut task = job.txn_revalidate_roots(&roots, &slices);
            loop {
                let mut budget = Budget::new(limit);
                if let std::task::Poll::Ready(result) = slices.poll(task.as_mut(), &mut budget) {
                    result.unwrap();
                    break;
                }
                assert!(budget.spent > 0);
            }
        };
        revalidate(&mut job);
        job.settle();
        assert_eq!(offset(&job), px(0));
        job.begin_txn();
        job.txn_set_text_style(parent, text(TextAlign::Center));
        revalidate(&mut job);
        assert_eq!(offset(&job), px(30));
        while job.rollback_txn(&mut Budget::new(limit)).is_none() {}
        assert_eq!(job.tree().text_style(parent).text_align, TextAlign::Left);
        assert_eq!(offset(&job), px(0));
        job.begin_txn();
        job.txn_set_text_style(parent, text(TextAlign::Right));
        revalidate(&mut job);
        while !job.commit_txn(&mut Budget::new(limit)) {}
        assert_eq!(offset(&job), px(60));
    }
}

#[test]
fn nested_flow_roots_avoid_floats_from_the_aligned_origin() {
    for budget in [1, u32::MAX] {
        for (side, expected_y) in [(FloatSide::Left, 0), (FloatSide::Right, 50)] {
            for (legacy, auto) in [(true, false), (false, false), (false, true)] {
                let mut tree = SimpleTree::default();
                let mut parent = if legacy || auto {
                    block()
                } else {
                    aligned(AlignSelf::End)
                };
                parent.grid_container.legacy_text_align = legacy;
                let root = tree.insert(None, parent);
                if legacy {
                    tree.set_text_style(
                        root,
                        TextStyle {
                            text_align: TextAlign::Right,
                            ..Default::default()
                        },
                    );
                }
                let mut float = sized(50., 50.);
                float.float = side;
                tree.insert(Some(root), float);
                let mut wrapper = block();
                wrapper.size[0] = LengthValue::Px(40.);
                if auto {
                    wrapper.margin[3] = LengthValue::Auto;
                }
                let wrapper = tree.insert(Some(root), wrapper);
                let mut child = sized(30., 20.);
                child.display = Display::FlowRoot;
                tree.insert(Some(wrapper), child);
                let mut job = LayoutReleases::default().into_job(1, 1, tree, aligned_registry());
                let id = run(&mut job, root, 200, budget).root;
                let outer = job.arena().get(id);
                let placed = outer.children.get(1).unwrap();
                let inner = job.arena().get(placed.fragment);
                let child = inner.children.get(0).unwrap();
                assert_eq!(placed.offset.x, px(160));
                assert_eq!(
                    placed.offset.y + child.offset.y,
                    px(expected_y),
                    "{side:?} {legacy} {auto}"
                );
            }
        }
    }
}

/// A registry that counts the block frames it builds below the root (each a
/// question no cache answered). `repeat` is the excess-work seed: each frame
/// lays its box out once more, discarded, before answering.
fn counting(built: Rc<Cell<u32>>, root: NodeKey, repeat: bool) -> SolverRegistry {
    registry().with_configured_factory(move |q| {
        if q.solver != Solver::Block {
            return None;
        }
        if q.node != root {
            built.set(built.get() + 1);
        }
        let frame: Result<Box<dyn SolverFrame>, LayoutRefusal> = Ok(Box::new(
            exact_layout_block::BlockFrame::new(&q.kind).with_block_alignment(),
        ));
        Some(if repeat {
            frame.map(|frame| {
                Box::new(Twice {
                    again: Some(Box::new(
                        exact_layout_block::BlockFrame::new(&q.kind).with_block_alignment(),
                    )),
                    frame,
                }) as Box<dyn SolverFrame>
            })
        } else {
            frame
        })
    })
}

struct Twice {
    again: Option<Box<dyn SolverFrame>>,
    frame: Box<dyn SolverFrame>,
}

impl SolverFrame for Twice {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        if let Some(frame) = &mut self.again {
            return match frame.step(ctx, budget) {
                FrameStep::Finish(answer) => {
                    if let FrameAnswer::Layout(id) = answer {
                        ctx.arena.release(id);
                    }
                    self.again = None;
                    FrameStep::Continue
                }
                step => step,
            };
        }
        self.frame.step(ctx, budget)
    }
}

struct Built {
    tree: SimpleTree,
    root: NodeKey,
    container: NodeKey,
    children: Vec<NodeKey>,
}

fn build(children: usize, justify: AlignSelf) -> Built {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, block());
    let container = tree.insert(Some(root), aligned(justify));
    let children = (0..children)
        .map(|i| {
            let child = tree.insert(Some(container), block());
            tree.insert(Some(child), sized(10. + (i % 5) as f32 * 7., 3.));
            child
        })
        .collect();
    Built {
        tree,
        root,
        container,
        children,
    }
}

fn lay_out(job: &mut LayoutJob, root: NodeKey, width: i32) -> FragmentId {
    run(job, root, width, 64).root
}

/// Lays out and returns the child questions asked, answered or not from cache.
fn questions(job: &mut LayoutJob, root: NodeKey, width: i32) -> u32 {
    job.start(root, space(width), Solver::Block).unwrap();
    let mut asked = 0;
    loop {
        let mut budget = Budget::new(64);
        let poll = job.step(&mut budget);
        asked += budget.layout_work.child_questions;
        match poll {
            Poll::Done(_) => return asked,
            Poll::Yielded => (),
            other => panic!("{other:?}"),
        }
    }
}

fn law(children: usize, repeat: bool) -> [[u32; 2]; 3] {
    let Built {
        tree,
        root,
        children: keys,
        ..
    } = build(children, AlignSelf::Center);
    let built = Rc::new(Cell::new(0));
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, counting(built.clone(), root, repeat));
    let count = |job: &mut LayoutJob| {
        let before = built.get();
        let asked = questions(job, root, 300);
        [built.get() - before, asked]
    };
    let cold = count(&mut job);
    let cached = count(&mut job);
    let last = *keys.last().unwrap();
    assert_eq!(
        job.write(move |tree| {
            let mut style = tree.style(last).clone();
            style.padding[1] = LengthValue::Px(4.);
            tree.set_style(last, style);
        }),
        WriteDisposition::Applied
    );
    let edited = count(&mut job);
    [cold, cached, edited]
}

/// The law: an aligned child and its box are each laid out once and asked
/// for intrinsic sizes once cold (at most four frames a child), none are
/// laid out on a cached layout, and an edit to one child lays out only that
/// child, its box and the container; each layout asks at most four questions
/// a child, answered or not from cache. Seed: each frame lays its box out
/// once more before answering.
#[test]
fn aligned_children_work_is_bounded_by_the_children_changed() {
    for count in [8, 64] {
        let start = std::time::Instant::now();
        let reading = law(count, false);
        println!(
            "{count} children: cold, cached, edited frames {reading:?} in {:?}",
            start.elapsed()
        );
        let n = count as u32;
        let admissible = |[cold, cached, edited]: [[u32; 2]; 3]| {
            cold[0] <= 4 * n + 1
                && cached[0] == 0
                && edited[0] <= 5
                && [cold, cached, edited].iter().all(|r| r[1] <= 4 * n + 2)
        };
        assert!(admissible(reading), "{count}: {reading:?}");
        let seeded = law(count, true);
        assert!(
            !admissible(seeded),
            "the doubled frames are refused: {seeded:?}"
        );
    }
}

#[derive(Clone, Debug)]
enum Edit {
    Justify(AlignSelf),
    Legacy(TextAlign),
    Own(usize, GridAlignment),
    Width(usize, f32),
    Add,
    Remove(usize),
}

fn apply(tree: &mut SimpleTree, container: NodeKey, children: &mut Vec<NodeKey>, edit: &Edit) {
    match edit {
        Edit::Justify(justify) => tree.set_style(container, aligned(*justify)),
        Edit::Legacy(align) => {
            let mut style = aligned(AlignSelf::Normal);
            style.grid_container.legacy_text_align = true;
            tree.set_style(container, style);
            tree.set_text_style(
                container,
                TextStyle {
                    text_align: *align,
                    ..Default::default()
                },
            );
        }
        Edit::Own(at, own) => {
            let mut style = tree.style(children[*at]).clone();
            style.grid_item.justify_self = *own;
            tree.set_style(children[*at], style);
        }
        Edit::Width(at, width) => {
            let inner = tree.children(children[*at])[0];
            tree.set_style(inner, sized(*width, 3.));
        }
        Edit::Add => {
            let child = tree.insert(Some(container), block());
            tree.insert(Some(child), sized(41., 2.));
            children.push(child);
        }
        Edit::Remove(at) => tree.remove(children.remove(*at)),
    }
}

/// Compare edited and fresh layout after changes to container and child
/// alignment, content widths, child lists and available width, including
/// edits after a cancelled layout.
#[test]
fn edited_aligned_layouts_equal_fresh_layouts() {
    check_edits(false);
    check_edits(true);
}

fn check_edits(with_legacy: bool) {
    let initial = || {
        let mut built = build(5, AlignSelf::End);
        if with_legacy {
            // An auto-width block needs room to move under legacy alignment.
            let mut limited = block();
            limited.max_size[0] = LengthValue::Px(40.);
            built.tree.set_style(built.children[0], limited);
        }
        built
    };
    let Built {
        tree,
        root,
        container,
        children,
    } = initial();
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, aligned_registry());
    let shared = Rc::new(std::cell::RefCell::new(children));
    let mut log = Vec::new();
    let mut width = 300;
    let mut state = 0x6c07_8965_u32;
    let mut next = |below: u32| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) % below
    };
    let places = [
        AlignSelf::Start,
        AlignSelf::End,
        AlignSelf::Center,
        AlignSelf::Normal,
        AlignSelf::Stretch,
    ];
    let mut kinds = vec![0usize; if with_legacy { 8 } else { 7 }];
    for _ in 0..10 * kinds.len() {
        let kind = next(kinds.len() as u32) as usize;
        let count = shared.borrow().len();
        let at = next(count as u32) as usize;
        let edit = match kind {
            0 => Some(Edit::Justify(places[next(5) as usize])),
            1 => Some(Edit::Own(
                at,
                match next(4) {
                    0 => GridAlignment::Safe(AlignSelf::Center),
                    1 => GridAlignment::SelfEnd { safe: false },
                    2 => GridAlignment::Left { safe: false },
                    _ => GridAlignment::Standard(AlignSelf::Auto),
                },
            )),
            2 => Some(Edit::Width(at, 5. + next(400) as f32)),
            3 if count < 9 => Some(Edit::Add),
            4 if count > 2 => Some(Edit::Remove(at)),
            5 => {
                width = 50 + 40 * next(8) as i32;
                None
            }
            6 => {
                job.start(root, space(width + 5), Solver::Block).unwrap();
                let _ = job.step(&mut Budget::new(4));
                job.cancel();
                None
            }
            7 => Some(Edit::Legacy(
                [TextAlign::Left, TextAlign::Right, TextAlign::Center][next(3) as usize],
            )),
            _ => continue,
        };
        kinds[kind] += 1;
        if let Some(edit) = edit {
            let (keys, applied) = (shared.clone(), edit.clone());
            assert_eq!(
                job.write(move |tree| apply(tree, container, &mut keys.borrow_mut(), &applied)),
                WriteDisposition::Applied
            );
            log.push(edit);
        }
        let id = lay_out(&mut job, root, width);
        let edited = canonicalize_fragment_tree(job.arena(), id);
        let Built {
            mut tree,
            mut children,
            ..
        } = initial();
        for edit in &log {
            tree.begin_turn();
            apply(&mut tree, container, &mut children, edit);
        }
        let releases = LayoutReleases::default();
        let mut fresh = releases.job(1, 1, tree, aligned_registry());
        let id = lay_out(&mut fresh, root, width);
        assert_eq!(
            edited,
            canonicalize_fragment_tree(fresh.arena(), id),
            "edit kind {kind}"
        );
    }
    assert!(
        kinds.iter().all(|&n| n > 0),
        "each kind of edit ran: {kinds:?}"
    );
}

fn legacy_right() -> (SimpleTree, NodeKey) {
    let mut tree = SimpleTree::default();
    let mut parent = block();
    parent.grid_container.legacy_text_align = true;
    let root = tree.insert(None, parent);
    tree.set_text_style(
        root,
        TextStyle {
            text_align: TextAlign::Right,
            ..Default::default()
        },
    );
    (tree, root)
}

#[test]
fn a_scan_of_authored_edges_links_alignment_through_display_contents() {
    let (mut tree, root) = legacy_right();
    let wrapper = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Contents,
            float: FloatSide::Left,
            ..block()
        },
    );
    let child = tree.insert(Some(wrapper), sized(30., 5.));
    let linked = [(wrapper, root), (child, wrapper)]
        .iter()
        .any(|&(node, parent)| {
            exact_layout_block::requests_alignment(tree.style(node), tree.style(parent))
        });
    let solvers = if linked {
        aligned_registry()
    } else {
        registry()
    };
    let mut job = LayoutReleases::default().into_job(1, 1, tree, solvers);
    let id = run(&mut job, root, 300, 1).root;
    assert_eq!(
        job.arena().get(id).children.get(0).unwrap().offset.x,
        px(270)
    );
}

#[test]
fn a_frame_without_alignment_refuses_an_aligned_child() {
    let check = |tree: SimpleTree, root, limit| {
        let mut job = session(tree);
        job.start(root, space(300), Solver::Block).unwrap();
        let refusal = loop {
            let mut budget = Budget::new(limit);
            match job.step(&mut budget) {
                Poll::Refused(reason) => break Some(reason),
                Poll::Done(_) => break None,
                Poll::Yielded => assert!(budget.spent > 0),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            refusal,
            Some(LayoutRefusal::UnlinkedSolver("block alignment"))
        );
    };
    let legacy = || {
        let (mut tree, root) = legacy_right();
        tree.insert(Some(root), sized(30., 5.));
        (tree, root)
    };
    for limit in [1, 64, u32::MAX] {
        let Built { tree, root, .. } = build(2, AlignSelf::Center);
        check(tree, root, limit);
        let (tree, root) = legacy();
        check(tree, root, limit);

        // Linking the rules alone must make both trees lay out.
        let releases = LayoutReleases::default();
        let Built { tree, root, .. } = build(2, AlignSelf::Center);
        let mut job = releases.job(1, 1, tree, aligned_registry());
        run(&mut job, root, 300, limit);
        let (tree, root) = legacy();
        let mut job = releases.job(1, 1, tree, aligned_registry());
        let id = run(&mut job, root, 300, limit).root;
        let x = job.arena().get(id).children.get(0).unwrap().offset.x;
        assert_eq!(x, px(270));
    }
}
