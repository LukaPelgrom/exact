//! The balanced column block size of a row (Multicol 1 §7.1), searched one
//! cut a step so the layout budget charges and checkpoints every cut.
//!
//! The runs between forced breaks are found first, each from one cut at an
//! unbounded height; the count limits implicit breaks only, so each run
//! takes a column of its own whatever the count. The implicit breaks the
//! count leaves go, one at a time, to the run whose columns are tallest;
//! the tallest column after that, at least the tallest piece no break
//! enters and at least 1 px, is the first height tried. A height fits when
//! the row's content ends within the column count and no column ended at a
//! break that violates a break-avoidance or line rule; otherwise it grows
//! by the least shortage, as the browser's balancer stretches. At the
//! height left the search ends with that height (the content overflows into
//! more columns, or a violation stands because no taller column exists).
//! A search that has not fitted after `MAX_PASSES` heights is refused.
use super::*;

/// The most heights one row's search tries before it refuses.
pub const MAX_PASSES: u32 = 64;

enum Stage {
    /// Finding the runs between forced breaks, from `at`.
    Runs {
        at: Option<Resume>,
        runs: Vec<(i64, i64)>,
    },
    /// Trying `low` for the column `column` of the row, from `at`.
    Probe {
        count: i64,
        low: U,
        passes: u32,
        at: Resume,
        column: i64,
        least: Option<U>,
        violated: bool,
    },
}

pub struct Balancer {
    segment: std::ops::Range<usize>,
    start: Resume,
    end: U,
    maximum: U,
    count: i64,
    stage: Stage,
}

impl Balancer {
    pub fn new(
        segment: std::ops::Range<usize>,
        start: Resume,
        end: U,
        maximum: U,
        count: i64,
    ) -> Self {
        let at = Some(start.clone());
        Self {
            segment,
            start,
            end,
            maximum,
            count,
            stage: Stage::Runs {
                at,
                runs: Vec::new(),
            },
        }
    }

    pub fn start(self) -> Resume {
        self.start
    }

    /// One cut of the search; the block size once it is known.
    pub fn step(
        &mut self,
        ctx: &StepContext<'_>,
        content: &Fragment,
    ) -> Result<Option<U>, LayoutRefusal> {
        let pixel = U::from_raw(64);
        match &mut self.stage {
            Stage::Runs { at, runs } => {
                if let Some(from) = at.take() {
                    let column = cut::column_in(
                        ctx,
                        content,
                        &from,
                        U::MAX,
                        self.segment.clone(),
                        cut::CutPurpose::Balance,
                    )?;
                    let next = column.next.clone();
                    column.release(&ctx.arena);
                    let run_end = next.as_ref().map_or(self.end, Resume::start);
                    runs.push((i64::from((run_end - from.start()).max(ZERO).raw()), 1));
                    *at = next;
                    return Ok(None);
                }
                let runs = std::mem::take(runs);
                self.first_height(ctx, content, runs, pixel)
            }
            Stage::Probe {
                count,
                low,
                passes,
                at,
                column,
                least,
                violated,
            } => {
                let cut = cut::column_in(
                    ctx,
                    content,
                    at,
                    *low,
                    self.segment.clone(),
                    cut::CutPurpose::Balance,
                )?;
                let next = cut.next.clone();
                if let Some(shortage) = cut.shortage {
                    *least = Some(least.map_or(shortage, |l| l.min(shortage)));
                }
                *violated |= cut.violates && next.is_some();
                cut.release(&ctx.arena);
                *column += 1;
                let finished = next.is_none();
                if let Some(next) = next {
                    *at = next;
                }
                if !finished && *column < *count {
                    return Ok(None);
                }
                if finished && !*violated {
                    return Ok(Some(*low));
                }
                match *least {
                    Some(shortage) if *low + shortage < self.maximum => {
                        *passes += 1;
                        if *passes >= MAX_PASSES {
                            return Err(LayoutRefusal::UnsupportedFragmentation(
                                "column balancing that does not settle",
                            ));
                        }
                        *low = *low + shortage;
                        *at = self.start.clone();
                        *column = 0;
                        *least = None;
                        *violated = false;
                        Ok(None)
                    }
                    // No taller column fits under the height left: the row
                    // takes it, or the whole run's height if that is less.
                    _ => {
                        let natural = (self.end - self.start.start()).max(*low);
                        Ok(Some(self.maximum.min(natural)))
                    }
                }
            }
        }
    }

    fn first_height(
        &mut self,
        ctx: &StepContext<'_>,
        content: &Fragment,
        mut runs: Vec<(i64, i64)>,
        pixel: U,
    ) -> Result<Option<U>, LayoutRefusal> {
        let count = self.count.max(runs.len() as i64);
        let tallest_share = |runs: &[(i64, i64)]| {
            (0..runs.len())
                .max_by_key(|&i| (runs[i].0 + runs[i].1 - 1) / runs[i].1)
                .unwrap()
        };
        for _ in runs.len() as i64..count {
            let i = tallest_share(&runs);
            runs[i].1 += 1;
        }
        let i = tallest_share(&runs);
        let share = unit((runs[i].0 + runs[i].1 - 1) / runs[i].1);
        let tallest = cut::tallest_unbreakable(ctx, content, self.segment.clone())?;
        let mut low = share.max(tallest).max(pixel);
        if self.segment == (0..1) {
            if let Some(child) = cut::leading::leaf(ctx, content) {
                let margin = child.offset.y;
                if margin >= low {
                    let height = i64::from(ctx.arena.borrow(child.fragment).size.height.raw());
                    // Each empty trial lacks the complete first box. Skip
                    // equally spaced trial heights until its border starts inside.
                    low = if height == 0 {
                        margin
                    } else {
                        let first = low.max(unit(height));
                        if first > margin {
                            first
                        } else {
                            let trials = i64::from((margin - first).raw()) / height + 1;
                            first + unit(trials * height)
                        }
                    };
                }
            }
        }
        if low >= self.maximum {
            return Ok(Some(self.maximum));
        }
        self.stage = Stage::Probe {
            count,
            low,
            passes: 0,
            at: self.start.clone(),
            column: 0,
            least: None,
            violated: false,
        };
        Ok(None)
    }
}
