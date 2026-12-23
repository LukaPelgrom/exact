//! Width-invariant measurement lookup for plain text leaves.
use super::CoreLeaf;
use exact_core::{
    layout_seam::{LayoutKind, Measurement, OwnedTextRun},
    style_ir::TypographyRows,
};
use exact_layout::{LayoutUnit, LeafFailure, LeafMetrics, MeasureLeaf};

impl CoreLeaf {
    pub(super) fn width_invariant_floor(
        &self,
        typo: Option<&TypographyRows>,
    ) -> Option<LayoutUnit> {
        let measurer = self.measurer.borrow();
        if !matches!(self.kind, LayoutKind::Text | LayoutKind::AbsentText)
            || self.font.field()
            || self.font.is_markdown()
            || self.reservation().is_some()
            || measurer.uses_custom_measurer()
        {
            return None;
        }
        // Android wraps pre at a finite offer. Only the grid and AppKit
        // guarantee unwrapped pre here, even below the intrinsic width.
        let invariant = if measurer.uses_default_grid() {
            typo.is_some_and(|t| matches!(t.whitespace, 2 | 4))
        } else {
            let ws = self.font.white_space();
            ws == 1 || (cfg!(exact_host_appkit) && ws == 2)
        };
        if invariant {
            return Some(LayoutUnit::ZERO);
        }
        if typo.is_some_and(|t| t.clamp == 1) && !self.text.is_ascii() {
            return None;
        }
        self.intrinsic
            .get()
            .map(|(n, _)| LayoutUnit::from_raw(n.width))
    }

    pub(super) fn cached_at_width(
        &self,
        w: LayoutUnit,
        typo: Option<&TypographyRows>,
        runs_empty: bool,
    ) -> Option<Measurement> {
        let cached = self.at_width.get();
        if let Some((_, m)) = cached.filter(|(width, _)| *width == w.raw()) {
            return Some(m);
        }
        if cached.is_none() && self.intrinsic.get().is_none() {
            return None;
        }
        let floor = runs_empty
            .then(|| self.width_invariant_floor(typo))
            .flatten()?;
        if let Some((_, m)) = cached.filter(|(width, _)| w >= floor && *width >= floor.raw()) {
            return Some(m);
        }
        let (natural, _) = self.intrinsic.get()?;
        (w.raw() >= natural.width).then_some(natural)
    }
}

pub(super) struct TypographicLeaf {
    pub(super) base: CoreLeaf,
    pub(super) typography: Option<TypographyRows>,
    pub(super) runs: Option<alloc::rc::Rc<[OwnedTextRun]>>,
}

impl MeasureLeaf for TypographicLeaf {
    fn text_can_overflow(&self) -> bool {
        self.base.text_can_overflow()
    }
    fn first_line(&self) -> i32 {
        self.base.first_line()
    }
    fn natural_block_is_final(&self) -> bool {
        self.base.natural_block_is_final()
    }
    fn baseline_stays_in_box(&self) -> bool {
        self.base.baseline_stays_in_box()
    }
    fn width_invariant_from(&self) -> Option<LayoutUnit> {
        self.runs
            .is_none()
            .then(|| self.base.width_invariant_floor(self.typography.as_ref()))
            .flatten()
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.base
            .measure_with(known, self.typography.as_ref(), self.runs.as_deref())
    }
}
