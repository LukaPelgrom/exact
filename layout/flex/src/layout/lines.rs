//! Collecting items into flex lines (CSS Flexbox 1 §9.3 and Flexbox 2 §9.7).
use super::*;

/// Chooses the breaks of balanced lines, behind a trait so that only a factory that
/// names a search links one.
pub(crate) trait Balancing {
    fn reset(&mut self, count: usize, limit: U, gap: U);
    /// Takes one step, reading the outer size of an item from `outer`. Returns whether
    /// every break is chosen.
    fn step(&mut self, outer: &dyn Fn(usize) -> i64) -> bool;
    /// The end of the line that starts at an item.
    fn end(&self, start: usize) -> usize;
    fn fits_scratch(&self) -> bool;
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Breaks {
    Single,
    Greedy(U),
    Balanced(U),
}

impl Breaks {
    fn new(wrap: FlexWrap, limit: Option<U>) -> Self {
        match limit {
            None => Self::Single,
            Some(_) if wrap == FlexWrap::Nowrap => Self::Single,
            Some(n) if wrap.is_balanced() => Self::Balanced(n),
            Some(n) => Self::Greedy(n),
        }
    }
}

impl Layout {
    fn content_limit(&self, border_box: U) -> U {
        let (a, m) = (self.c.main, &self.c.metrics);
        (m.clamp(a, border_box) - m.edges[a]).max(ZERO)
    }

    // An intrinsic bound alone preserves the measured lines. A new
    // width from stretching or fitting calls for breaks at the assigned height.
    fn fits_its_content(&self) -> bool {
        self.c.main == 1
            && self.c.metrics.size[1].is_none()
            && !self.space.ignore_own_size[1]
            && self.space.fixed[1].is_some_and(|(_, definite)| !definite.0)
    }

    fn wrap_limit(&self) -> Option<U> {
        let a = self.c.main;
        if self.fits_its_content() {
            return self.c.break_height.map(|h| self.content_limit(h));
        }
        self.c.inner[a].or_else(|| {
            let border = match (a, self.space.available[a]) {
                (_, Available::MinContent) => ZERO,
                (0, Available::Definite(v)) => v,
                (1, _) => self
                    .space
                    .block_measurement_target()
                    .or(self.c.break_height)?,
                _ => self.c.metrics.max[0]?,
            };
            Some(self.content_limit(border))
        })
    }

    pub(super) fn collect_target(&mut self, parent: &BoxStyle, s: &BoxStyle) {
        let i = self.targets.len();
        self.targets.push(Target::new(self.items[i].target(s)));
        if i == 0 {
            self.breaks = Breaks::new(parent.flex_wrap, self.wrap_limit());
        } else if matches!(self.breaks, Breaks::Balanced(_)) {
            // Only the first item's line is known before all the sizes are in.
            return;
        }
        self.join_line(i, s);
    }

    fn join_line(&mut self, i: usize, s: &BoxStyle) {
        let item = &self.items[i];
        let target = &mut self.targets[i];
        let c = &self.c;
        let a = c.main;
        let first = self.lines.last().is_none_or(|line| match self.breaks {
            Breaks::Single => false,
            Breaks::Greedy(limit) => {
                line.hypothetical.add_unit(c.gap[a]).raw() + item.outer(c, target)
                    > i64::from(limit.raw())
            }
            Breaks::Balanced(_) => self.balance.as_ref().unwrap().end(line.start) == i,
        });
        if first {
            if let Some(l) = self.lines.last() {
                self.natural_main = self.natural_main.max(l.hypothetical.saturate_to_unit());
            }
            self.lines.push(Line {
                start: i,
                ..Default::default()
            });
        }
        let l = self.lines.last_mut().unwrap();
        let gap = if first { 0 } else { i64::from(c.gap[a].raw()) };
        let extras = item.main_extras(c) + gap;
        l.end = i + 1;
        l.extras += extras;
        l.hypothetical =
            LayoutSum::from_raw(l.hypothetical.raw() + extras).add_unit(target.hypothetical());
        l.bases.add(item.node, target.css.base, s);
        target.through = l.bases.grows;
        l.auto_margins += c.sides(a).iter().filter(|&&i| item.auto[i]).count();
        l.has_baseline |= item.shares_baseline(c);
    }

    pub(super) fn finish_base(&mut self, parent: &BoxStyle) {
        if self.items.len() > 1 && matches!(self.breaks, Breaks::Balanced(_)) {
            self.start_rebreak(1);
        } else {
            self.finish_lines(parent);
        }
    }

    fn start_rebreak(&mut self, start: usize) {
        if let Breaks::Balanced(limit) = self.breaks {
            if let Some(search) = self.links.balance {
                let gap = self.c.gap[self.c.main];
                let balance = self.balance.get_or_insert_with(search);
                balance.reset(self.items.len(), limit, gap);
            }
        }
        self.i = start;
        self.phase = Phase::Rebreak;
    }

    pub(super) fn rebreak(
        &mut self,
        tree: &dyn LayoutTree,
        parent: &BoxStyle,
    ) -> Result<(), LayoutRefusal> {
        if matches!(self.breaks, Breaks::Balanced(_)) {
            let Some(balance) = &mut self.balance else {
                return Err(LayoutRefusal::UnlinkedSolver("balanced flex lines"));
            };
            if !balance.step(&|i| self.items[i].outer(&self.c, &self.targets[i])) {
                return Ok(());
            }
        }
        self.join_line(self.i, tree.style(self.items[self.i].node));
        self.i += 1;
        if self.i == self.items.len() {
            self.i = 0;
            self.finish_lines(parent);
        }
        Ok(())
    }

    fn finish_lines(&mut self, parent: &BoxStyle) {
        let a = self.c.main;
        if let Some(l) = self.lines.last() {
            debug_assert_eq!(l.end, self.items.len());
            self.natural_main = self.natural_main.max(l.hypothetical.saturate_to_unit());
        }
        if self.items.len() > 1 && self.fits_its_content() {
            let given = Breaks::new(parent.flex_wrap, self.c.inner[1]);
            if self.breaks != given
                && Some(self.content_limit(self.natural_main + self.c.metrics.edges[1]))
                    != self.c.inner[1]
            {
                self.breaks = given;
                self.lines.clear();
                self.natural_main = ZERO;
                self.start_rebreak(0);
                return;
            }
        }
        let mut content = self.natural_main;
        if let (0, Available::Definite(v)) = (a, self.space.available[a]) {
            content = content.min((v - self.c.metrics.edges[a]).max(ZERO));
        }
        self.main = self.used_inner(a, content);
        self.phase = Phase::Line;
    }
}
