//! What the seeded work tests share: a job over one root, run in slices of a few charges,
//! whose block frames a test can replace with ones that do more work.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

/// `root` with `n` children of 2 by 1px.
pub(crate) fn rows(root: BoxStyle, n: usize) -> (SimpleTree, NodeKey) {
    let mut tree = SimpleTree::default();
    let root = tree.insert(None, root);
    for _ in 0..n {
        let child = BoxStyle {
            display: Display::Block,
            size: [LengthValue::Px(2.), LengthValue::Px(1.)],
            ..Default::default()
        };
        tree.insert(Some(root), child);
    }
    (tree, root)
}

/// Steps a frame with one charge, however many are left.
pub(crate) fn step_once(
    frame: &mut BlockFrame,
    ctx: &mut StepContext<'_>,
    budget: &mut Budget,
) -> FrameStep {
    let held = budget.remaining.saturating_sub(1);
    budget.remaining -= held;
    let step = frame.step(ctx, budget);
    budget.remaining += held;
    step
}

/// Lays `root` out in `width` px, `slice` charges at a time, and reads its fragment.
/// `record` sees the work of each slice.
pub(crate) fn run<T>(
    (tree, root): (SimpleTree, NodeKey),
    (width, slice): (i32, u32),
    frame: impl Fn(BlockFrame) -> Box<dyn SolverFrame> + 'static,
    mut record: impl FnMut(&LayoutWork),
    read: impl FnOnce(&FragmentArena, &Fragment) -> T,
) -> T {
    let mut registry = SolverRegistry::new(block_factory);
    registry.register_measured_leaves();
    let registry = registry.with_configured_factory(move |q| {
        (q.solver == Solver::Block).then(|| Ok(frame(BlockFrame::new(&q.kind))))
    });
    let releases = LayoutReleases::default();
    let mut job = releases.job(1, 1, tree, registry);
    let available = [
        Available::Definite(U::from_raw(width * 64)),
        Available::MaxContent,
    ];
    let space = ConstraintSpace::root(available, EnvRevision(1));
    job.start(root, space, Solver::Block).unwrap();
    loop {
        let mut budget = Budget::new(slice);
        let poll = job.step(&mut budget);
        record(&budget.layout_work);
        match poll {
            Poll::Done(accepted) => {
                let arena = job.arena();
                return read(arena, &arena.get(accepted.root));
            }
            Poll::Yielded => (),
            Poll::NeedsShaping(batch) => {
                for (ticket, input) in batch.requests {
                    let shaped = DeterministicShaper::default().shape(&input.request());
                    job.deliver_shaping(ticket, Ok(shaped)).unwrap();
                }
            }
            other => panic!("{other:?}"),
        }
    }
}
