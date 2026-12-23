//! Seeded: a scroll container that also folds each placed child into its
//! discarded overflow rectangle does uncounted duplicate work unless the
//! fold is counted. The scroll work law refuses it at two sizes.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

/// After each step, folds every newly placed child a second time into the
/// rectangle a scroll container discards.
struct Duplicate {
    frame: BlockFrame,
    seeded: bool,
    folded: usize,
}

impl SolverFrame for Duplicate {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let step = work_seed::step_once(&mut self.frame, ctx, budget);
        if !self.seeded {
            return step;
        }
        // Publication takes the children; nothing is left to fold then.
        for at in self.folded..self.frame.flow.children.len() {
            let child = *self.frame.flow.children.get(at).unwrap();
            let r = ctx.arena.get(child.fragment).overflow;
            self.frame.flow.include_overflow(r, child.offset);
        }
        self.folded = self.folded.max(self.frame.flow.children.len());
        budget.layout_work.scroll_rectangles +=
            core::mem::take(&mut self.frame.flow.unused_overflow_folds);
        step
    }
}

fn visits(n: usize, seeded: bool) -> u32 {
    let root = BoxStyle {
        display: Display::Block,
        overflow: [Overflow::Hidden; 2],
        size: [LengthValue::Px(200.), LengthValue::Px(20.)],
        ..Default::default()
    };
    let frame = move |frame| -> Box<dyn SolverFrame> {
        Box::new(Duplicate {
            frame,
            seeded,
            folded: 0,
        })
    };
    let mut visits = 0;
    let record = |work: &LayoutWork| visits += work.scroll_rectangles;
    work_seed::run(work_seed::rows(root, n), (200, 8), frame, record, |_, _| ());
    visits
}

/// Two rectangles per in-flow child (its visual and its flow contribution),
/// and a third, counted, when the child is also folded where it is discarded.
#[test]
fn a_fold_into_the_discarded_rectangle_is_counted_as_scroll_work() {
    for n in [8, 64] {
        assert_eq!(visits(n, false), 2 * n as u32);
        let seeded = visits(n, true);
        assert_eq!(seeded, 3 * n as u32);
        assert!(seeded > 2 * n as u32);
    }
}
