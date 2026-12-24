//! Resumable flex layout (LLP 1186 §§2–4, 6a).
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use exact_layout::no_std_prelude::{self, *};
mod alignment;
mod distribution;
mod fast_path;
mod geometry;
mod intrinsic;
mod item;
mod layout;
mod resume;
mod simple_inline;

use exact_layout::*;
pub use fast_path::{diagnose_fast_path_exit, FastPathExitReason};
use FlexMode::{Fast, General, Quirks};

enum State {
    Pooled(layout::FlexScratch),
    Initial(
        QuestionKind,
        layout::FlexScratch,
        Option<Box<dyn resume::Resuming>>,
    ),
    Layout(layout::Layout),
    /// The scratch is kept for the frame's next question.
    Intrinsic(Box<intrinsic::Intrinsic>, layout::FlexScratch),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlexMode {
    Fast,
    General,
    Quirks,
}

/// What a factory gives its frames.
struct Links {
    mode: FlexMode,
    children: fn(NodeKey) -> BoxChildren,
    /// The search for `flex-wrap: balance`. A frame without it refuses two or more items
    /// that have a size to break at; no other question needs the search.
    balance: Option<fn() -> Box<dyn layout::Balancing>>,
}

pub struct FlexFrame {
    state: State,
    links: &'static Links,
}

impl FlexFrame {
    fn new(kind: &QuestionKind, links: &'static Links) -> Self {
        Self {
            state: State::Initial(kind.clone(), layout::FlexScratch::default(), None),
            links,
        }
    }

    #[cold]
    #[inline(never)]
    fn check_nested_scroll_break(tree: &dyn LayoutTree, node: NodeKey) -> bool {
        let is_nested_row = |s: &BoxStyle| {
            s.display == Display::Flex
                && s.is_scroll_container()
                && s.align_items == AlignItems::Baseline
        };
        tree.parent(node)
            .is_some_and(|p| is_nested_row(tree.style(p)))
            && tree.children(node).iter().any(|&n| {
                let s = tree.style(n);
                s.display != Display::None && s.column_style().breaks.contains(&ColumnBreak::Force)
            })
            && core::iter::successors(tree.parent(node), |&n| tree.parent(n))
                .any(|n| tree.style(n).establishes_columns())
    }

    #[inline(never)]
    fn init_state(&mut self, ctx: &StepContext<'_>, parent: &BoxStyle) -> Option<FrameStep> {
        let State::Initial(kind, scratch, resume) = &mut self.state else {
            return None;
        };
        if parent.display == Display::Flex
            && parent.is_scroll_container()
            && parent.align_items == AlignItems::Baseline
            && Self::check_nested_scroll_break(ctx.tree, ctx.node)
        {
            return Some(FrameStep::Refuse(LayoutRefusal::UnsupportedFragmentation(
                "forced breaks inside nested baseline-aligned scrolling rows",
            )));
        }
        match kind {
            QuestionKind::Layout(space) | QuestionKind::Measure(space) => {
                let space = *space;
                let scratch = core::mem::take(scratch);
                match layout::Layout::new_with_scratch(
                    ctx.node,
                    parent,
                    space,
                    ctx,
                    self.links,
                    resume.take(),
                    (self.links.children)(ctx.node),
                    scratch,
                ) {
                    Ok(layout) => self.state = State::Layout(layout),
                    Err(error) => return Some(error.into()),
                }
            }
            QuestionKind::Intrinsic(input) => {
                let input = *input;
                match intrinsic::Intrinsic::new(
                    ctx.node,
                    input,
                    ctx,
                    (self.links.children)(ctx.node),
                ) {
                    Ok(frame) => {
                        let scratch = core::mem::take(scratch);
                        self.state = State::Intrinsic(Box::new(frame), scratch);
                    }
                    Err(error) => return Some(error.into()),
                }
            }
        }
        None
    }

    #[inline(never)]
    fn step_intrinsic(
        frame: &mut intrinsic::Intrinsic,
        ctx: &StepContext<'_>,
        budget: &mut Budget,
        limit: u32,
    ) -> FrameStep {
        let mut steps = 0;
        while steps < limit && budget.charge(1) {
            steps += 1;
            let step = frame.step(
                ctx,
                #[cfg(debug_assertions)]
                budget,
            );
            if !matches!(step, FrameStep::Continue) {
                return step;
            }
        }
        FrameStep::Continue
    }
}

impl SolverFrame for FlexFrame {
    fn prepare_for_pool(&mut self) -> bool {
        let scratch = match &mut self.state {
            State::Layout(layout) => layout.take_scratch(),
            State::Initial(_, scratch, _)
            | State::Pooled(scratch)
            | State::Intrinsic(_, scratch) => core::mem::take(scratch),
        };
        self.state = State::Pooled(scratch);
        true
    }
    fn recycle(&mut self, _node: NodeKey, kind: &QuestionKind) -> bool {
        let scratch = match &mut self.state {
            State::Pooled(scratch) | State::Initial(_, scratch, _) => core::mem::take(scratch),
            _ => layout::FlexScratch::default(),
        };
        self.state = State::Initial(kind.clone(), scratch, None);
        true
    }
    fn finished_children(&self, run: CompletedChildren<'_>) {
        if matches!(&self.state, State::Layout(f) if f.independent) {
            run.keep();
        }
    }
    fn resume(&mut self, saved: &SavedChildren<'_>) -> bool {
        let State::Initial(QuestionKind::Layout(space), _, resume) = &mut self.state else {
            return false;
        };
        *resume = saved
            .placements()
            .and_then(|ctx| resume::Resume::new(ctx, space))
            .map(|saved| Box::new(saved) as _);
        resume.is_some()
    }
    fn allows_cold_inline_dispatch(&self) -> bool {
        self.links.mode == Fast
    }
    fn try_answer_cold_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        if self.links.mode != Fast {
            return None;
        }
        simple_inline::try_answer_simple_flex(kind, ctx, cold, budget)
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let mut limit = 64u32;
        let parent = ctx.tree.style(ctx.node);
        if matches!(self.state, State::Initial(..)) {
            if !budget.charge(1) {
                return FrameStep::Continue;
            }
            limit -= 1;
            if let Some(early) = self.init_state(ctx, parent) {
                return early;
            }
        }
        match &mut self.state {
            State::Initial(..) | State::Pooled(_) => unreachable!(),
            State::Layout(frame) => frame.step(ctx, parent, budget, limit),
            State::Intrinsic(frame, _) => Self::step_intrinsic(frame, ctx, budget, limit),
        }
    }
}

pub fn flex_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(FlexFrame::new(
        kind,
        &Links {
            mode: Fast,
            children: BoxChildren::new,
            balance: None,
        },
    )))
}

/// `flex_factory` for a tree that can hold `flex-wrap: balance`, whose lines the factories
/// without the search refuse.
pub fn balanced_flex_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(FlexFrame::new(
        kind,
        &Links {
            mode: Fast,
            children: BoxChildren::new,
            balance: Some(layout::balance),
        },
    )))
}

/// Horizontal flex layout with quirks mode percentage bounds on replaced items.
pub fn quirks_flex_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(FlexFrame::new(
        kind,
        &Links {
            mode: Quirks,
            children: BoxChildren::new,
            balance: None,
        },
    )))
}

/// Flex layout for a store that supplies text as measured leaves.
pub fn measured_flex_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(FlexFrame::new(
        kind,
        &Links {
            mode: Fast,
            children: BoxChildren::measured,
            balance: None,
        },
    )))
}

/// A frame that neither keeps a layout nor resumes one, and links nothing that does.
struct Whole(FlexFrame);
impl SolverFrame for Whole {
    fn prepare_for_pool(&mut self) -> bool {
        self.0.prepare_for_pool()
    }
    fn recycle(&mut self, node: NodeKey, kind: &QuestionKind) -> bool {
        self.0.recycle(node, kind)
    }
    fn allows_cold_inline_dispatch(&self) -> bool {
        self.0.allows_cold_inline_dispatch()
    }
    fn try_answer_cold_inline(
        &self,
        kind: &QuestionKind,
        ctx: &StepContext<'_>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<Result<FrameAnswer, LayoutRefusal>> {
        self.0.try_answer_cold_inline(kind, ctx, cold, budget)
    }
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        self.0.step(ctx, budget)
    }
}

/// `flex_factory` for trees no flex container of which is a column, so that none is laid
/// out again from a layout it kept. In any tree it lays out what `flex_factory` does.
pub fn row_factory(_: NodeKey, kind: &QuestionKind) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(Whole(FlexFrame::new(
        kind,
        &Links {
            mode: Fast,
            children: BoxChildren::new,
            balance: None,
        },
    ))))
}

/// Row layout for a store that supplies text as measured leaves.
pub fn measured_row_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(Whole(FlexFrame::new(
        kind,
        &Links {
            mode: Fast,
            children: BoxChildren::measured,
            balance: None,
        },
    ))))
}

/// Reference path for development comparisons. Uses the same registry boundary.
pub fn general_flex_factory(
    _: NodeKey,
    kind: &QuestionKind,
) -> Result<Box<dyn SolverFrame>, LayoutRefusal> {
    Ok(Box::new(FlexFrame::new(
        kind,
        &Links {
            mode: General,
            children: BoxChildren::new,
            balance: Some(layout::balance),
        },
    )))
}

pub fn register_flex(registry: &mut SolverRegistry) {
    registry.flex = flex_factory;
}
