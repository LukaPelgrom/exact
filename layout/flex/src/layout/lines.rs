//! Collecting items into flex lines (CSS Flexbox 1 §9.3).
use super::*;

impl Layout {
    pub(super) fn add_to_line(&mut self, parent: &BoxStyle, s: &BoxStyle) {
        let i = self.targets.len();
        self.targets.push(Target::new(self.items[i].target(s)));
        let limit = if self.fits_its_content(parent) {
            self.content_limit(self.c.break_height)
        } else {
            self.wrap_limit()
        };
        self.join_line(parent, s, i, limit);
    }

    fn join_line(&mut self, parent: &BoxStyle, s: &BoxStyle, i: usize, limit: Option<U>) {
        let item = &self.items[i];
        let c = &self.c;
        let a = c.main;
        let target = &mut self.targets[i];
        let extras = item.margin_sum(c, a) + i64::from(item.metrics.edges[item.axis].raw());
        let outer = extras + i64::from(target.hypothetical().raw());
        let gap = i64::from(c.gap[a].raw());
        if self.lines.last().is_none_or(|l| {
            parent.flex_wrap != FlexWrap::Nowrap
                && limit.is_some_and(|v| l.hypothetical.raw() + gap + outer > i64::from(v.raw()))
        }) {
            if let Some(l) = self.lines.last() {
                self.natural_main = self.natural_main.max(l.hypothetical.saturate_to_unit());
            }
            self.lines.push(Line {
                start: i,
                end: i,
                ..Default::default()
            });
        }
        let l = self.lines.last_mut().unwrap();
        let gap = if l.start == l.end { 0 } else { gap };
        l.end += 1;
        l.extras += extras + gap;
        l.hypothetical = LayoutSum::from_raw(l.hypothetical.raw() + gap + outer);
        l.bases.add(item.node, target.css.base, s);
        target.through = l.bases.grows;
        l.auto_margins += c.sides(a).iter().filter(|&&i| item.auto[i]).count();
        l.has_baseline |= item.shares_baseline(c);
    }

    fn content_limit(&self, border_box: Option<U>) -> Option<U> {
        let (a, m) = (self.c.main, &self.c.metrics);
        border_box.map(|v| (m.clamp(a, v) - m.edges[a]).max(ZERO))
    }

    fn wrap_limit(&self) -> Option<U> {
        let a = self.c.main;
        self.c.inner[a].or_else(|| {
            self.content_limit(match self.space.available[a] {
                Available::Definite(v) if a == 0 => Some(v),
                Available::MinContent => Some(ZERO),
                _ if a == 1 => self.c.break_height,
                _ => self.c.metrics.max[0],
            })
        })
    }

    /// Whether this is a wrapping column whose parent gave it an indefinite height (CSS
    /// Flexbox 1 §9.8). If that is the height of its content, it keeps the lines it was
    /// measured with, though a negative margin can make them overflow it on the way. A
    /// parent that also gives it another width leaves its own height out: as in browsers,
    /// it then breaks its lines at the given height.
    fn fits_its_content(&self, parent: &BoxStyle) -> bool {
        self.c.main == 1
            && parent.flex_wrap != FlexWrap::Nowrap
            && self.space.fixed[1].is_some_and(|(_, definite)| !definite.0)
            && !self.space.ignore_own_size[1]
    }

    /// Whether the given height differs from the one the lines were measured at, the
    /// column's own or else its content's, so that it breaks them.
    pub(super) fn breaks_again(&self, parent: &BoxStyle) -> bool {
        let own = parent.size[1].is_nonneg_finite_px();
        let measured = self.c.metrics.size[1].filter(|_| own);
        let measured = measured.unwrap_or(self.natural_main + self.c.metrics.edges[1]);
        self.items.len() > 1
            && self.fits_its_content(parent)
            && self.content_limit(Some(measured)) != self.c.inner[1]
    }

    /// Collects one item again, at the given height. Returns whether it was the last one.
    pub(super) fn rebreak(&mut self, tree: &dyn LayoutTree, parent: &BoxStyle) -> bool {
        if self.i == 0 {
            self.lines.clear();
            self.natural_main = ZERO;
        }
        let limit = self.wrap_limit();
        let s = tree.style(self.items[self.i].node);
        self.join_line(parent, s, self.i, limit);
        self.i += 1;
        if self.i < self.items.len() {
            return false;
        }
        self.i = 0;
        let last = self.lines.last().unwrap().hypothetical.saturate_to_unit();
        self.natural_main = self.natural_main.max(last);
        true
    }
}
