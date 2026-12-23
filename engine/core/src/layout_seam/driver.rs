//! The minimal delegated layout seam between `exact-core` and LLP 1186 solvers.
//! `exact-core` owns no layout solver; a session delegates tree layout, subtree
//! relayout boundaries and transactional rollback to a per-session `LayoutDriver`.
use super::{Constraints, LayoutKind, OwnedTextRun, Rect, TextSource};
use crate::{style_ir::ComputedStyle, CoreFault, SlotId};
use alloc::boxed::Box;

/// Margins, corner-adapted margins, readable content and its corner variant
/// in target coordinates. Each group of four bits selects physical edges.
#[derive(Clone, Default)]
pub struct ViewRegions {
    pub edges: u16,
    /// Edges read continuously since the last mounted measurement.
    pub measured_edges: u16,
    pub generation: u32,
    pub measured: Option<alloc::rc::Rc<[[i32; 4]; 4]>>,
}

/// A mounted measurement can wait for publication while the style changes.
#[derive(Default)]
pub struct ViewReport {
    pub generation: u32,
    pub edges: u16,
    pub bands: Option<[[i32; 4]; 4]>,
}

impl ViewRegions {
    pub fn changed(&self, old: Option<&[[i32; 4]; 4]>, next: Option<&[[i32; 4]; 4]>) -> bool {
        match (old, next) {
            (Some(a), Some(b)) => a
                .iter()
                .flatten()
                .zip(b.iter().flatten())
                .enumerate()
                .any(|(i, (old, new))| self.edges & (1 << i) != 0 && old != new),
            (a, b) => a.is_some() != b.is_some(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnerBlock {
    pub size: Constraints,
    pub band: [i32; 4],
    pub cover: bool,
    /// Owner-local docked overlap, or None to inherit the document measurement.
    pub keyboard: Option<i32>,
    /// Physical navigation widths beside this controller, independent of clearance.
    pub bar: [i32; 2],
    /// Container edges and keyboard actually reserved during route placement.
    pub reserved: u8,
    /// Physical left and right system minimums, independent of the safe band.
    pub minimum_margins: Option<[i32; 2]>,
    /// Opening gap before the first headerless grouped card, in layout units.
    pub first_section_top: i32,
    /// The route's named title scroller. Without one, follow the first child at each level.
    pub title_scroll: Option<SlotId>,
    /// A local list margin lets the list consume the distance to the controller edge.
    pub grouped_card_floor: Option<i32>,
    /// Physical regions for this allocation, in the document region order.
    pub regions: Option<[[i32; 4]; 5]>,
}

/// Distances from one reader to the reserving boxes between it and its
/// controller or scroll view. An ordinary path allocates nothing.
#[derive(Default)]
pub struct PaddingPath(alloc::vec::Vec<([i64; 2], Constraints, [i32; 4])>);

impl PaddingPath {
    pub fn push(&mut self, offset: [i64; 2], width: i32, height: i32, edges: [i32; 4]) {
        self.0.push((offset, Constraints { width, height }, edges));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// A scroll surface consumes the outer band. A reservation below
    /// that surface still contributes to its own descendants.
    pub fn observed(
        self,
        owner: Option<OwnerBlock>,
        consumed: bool,
        [x, y, w, h]: [i64; 4],
    ) -> Option<[i32; 4]> {
        let outer = owner.filter(|_| !consumed).map(|o| (o, x, y));
        self.resolve(outer)
            .map(|(local, left, top)| local.overlap(left, top, w, h))
            .or_else(|| owner.map(|_| [0; 4]))
    }

    /// Project incoming bands into each box before adding its own reservation.
    /// The reader keeps its controller coordinates for geometry and native guides.
    pub fn resolve(self, outer: Option<(OwnerBlock, i64, i64)>) -> Option<(OwnerBlock, i64, i64)> {
        let mut result = outer;
        for ([x, y], size, edges) in self.0.into_iter().rev() {
            let mut band = result.map_or([0; 4], |(owner, left, top)| {
                let (w, h) = (i64::from(size.width), i64::from(size.height));
                owner.overlap(left - x, top - y, w, h)
            });
            for (depth, edge) in band.iter_mut().zip(edges) {
                *depth = depth.saturating_add(edge).max(0);
            }
            let local = OwnerBlock {
                size,
                band,
                reserved: 15,
                ..Default::default()
            };
            result = Some((local, x, y));
        }
        result
    }
}

impl OwnerBlock {
    pub fn with_title_scroll(mut self, scroll: Option<SlotId>) -> Self {
        self.title_scroll = scroll.filter(|_| self.first_section_top == 0);
        self
    }

    pub const GROUPED_GAP: i32 = 35 * 64;

    /// Only the title scroller omits the ordinary grouped section gap (LLP 1263 R115).
    pub fn section_top(&self, port: SlotId, automatic: bool) -> i32 {
        if self.first_section_top == 0 && !self.title_scroll.map_or(automatic, |id| id == port) {
            Self::GROUPED_GAP
        } else {
            self.first_section_top
        }
    }

    /// The same bottom band can be reserved by the safe area and the keyboard.
    pub fn reserved_depth(&self, edge: usize, ignored: u16) -> i32 {
        self.depth(edge, ignored, self.keyboard.unwrap_or_default())
    }

    fn depth(&self, edge: usize, ignored: u16, keyboard: i32) -> i32 {
        let bits = u16::from(self.reserved) & !ignored;
        let safe = if bits & (1 << edge) != 0 {
            self.band[edge]
        } else {
            0
        };
        if edge == 2 && bits & 16 != 0 {
            safe.max(keyboard)
        } else {
            safe
        }
    }

    pub fn clearance(&self) -> [i32; 4] {
        // A docked keyboard can cover the remaining height of a short pane.
        let height = self.size.height - self.reserved_depth(0, 0);
        let keyboard = self.keyboard.unwrap_or_default().min(height);
        core::array::from_fn(|i| self.depth(i, 0, keyboard))
    }

    /// The port reaches back through clearance paid to the controller.
    /// Padding internal to a descendant leaves the keyboard gap unchanged.
    pub fn port_terms(
        &self,
        [x, y, w, h]: [i64; 4],
        mut overlap: [i32; 4],
        ignored: u8,
        consumed: bool,
    ) -> ([i32; 4], [i32; 4], i64, Option<i32>) {
        for (edge, depth) in overlap.iter_mut().enumerate() {
            if ignored & (1 << edge) != 0 {
                *depth = 0;
            }
        }
        if consumed {
            return (overlap, [0; 4], i64::MAX, None);
        }
        let gaps = self.gaps(x, y, w, h);
        let mut reach = [0; 4];
        for (i, gap) in gaps.into_iter().enumerate() {
            if !self.cover && gap == i64::from(self.band[i]) {
                reach[i] = self.band[i];
            }
        }
        let gap = (gaps[2] - i64::from(reach[2])).max(0);
        (overlap, reach, gap, self.keyboard)
    }

    pub fn gaps(&self, x: i64, y: i64, width: i64, height: i64) -> [i64; 4] {
        [
            y,
            i64::from(self.size.width) - x - width,
            i64::from(self.size.height) - y - height,
            x,
        ]
    }

    /// A box reaching beyond the allocation observes at most the full band.
    pub fn overlap(&self, x: i64, y: i64, width: i64, height: i64) -> [i32; 4] {
        self.overlap_with(self.band, x, y, width, height)
    }

    pub fn overlap_with(
        &self,
        mut band: [i32; 4],
        x: i64,
        y: i64,
        width: i64,
        height: i64,
    ) -> [i32; 4] {
        let gaps = self.gaps(x, y, width, height);
        for (depth, gap) in band.iter_mut().zip(gaps) {
            *depth = (i64::from(*depth) - gap.max(0)).max(0) as i32;
        }
        band
    }

    /// Require a positive content rectangle after rounding each edge to layout units.
    pub fn from_points(width: f32, height: f32, edges: [f32; 4], cover: bool) -> Option<Self> {
        use super::LayoutEnv;
        let size = Constraints::from_points(width, height)?;
        let band = LayoutEnv::edges_units(edges)?;
        if band[0] >= size.height - band[2] || band[3] >= size.width - band[1] {
            return None;
        }
        Some(Self {
            size,
            band,
            cover,
            ..Self::default()
        })
    }
}

/// Why a solver refused a layout the driver handed it. A refusal keeps its name
/// across the seam; admission refuses by the same key where the plan states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LayoutRefusalKey {
    GridTrackLimit,
    WritingMode,
    PositionedBlockAlignment,
    UnlinkedFlex,
    UnlinkedGrid,
    UnlinkedInline,
    UnlinkedColumns,
    UnlinkedSolver,
    Space,
    Fragmentation,
    Length,
    Leaf,
    Node,
    /// A font size outside its range, or an `em` length past the coordinates.
    FontRange,
    ReverseScroll,
    #[cfg(exact_layout_diagnostics)]
    UnstableInsets,
}
impl LayoutRefusalKey {
    // Mobile release builds keep the same rollback without linking the diagnostic.
    #[cfg(exact_layout_diagnostics)]
    pub const UNSTABLE_INSETS: CoreFault = CoreFault::LayoutRefused(Self::UnstableInsets);
    #[cfg(not(exact_layout_diagnostics))]
    pub const UNSTABLE_INSETS: CoreFault = CoreFault::InvalidPlan;

    /// What the author does about the refusal.
    pub fn fix(self) -> &'static str {
        match self {
            Self::GridTrackLimit => "limit the grid to 4,096 tracks per axis",
            Self::ReverseScroll => "put the reversed row or column inside the scroll container",
            #[cfg(exact_layout_diagnostics)]
            Self::UnstableInsets => "Layout did not settle. If a local inset moves the box that reads it, use the inset as padding on a stationary parent.",
            Self::FontRange => "keep each font size at or under 3,355,443 points",
            _ => "repair the plan or launch URL, or regenerate its evaluator links",
        }
    }

    pub fn key(self) -> &'static str {
        Self::KEYS[self as usize].1
    }
    /// The refusal a key names.
    pub fn named(key: &str) -> Option<Self> {
        Self::KEYS.iter().find(|&&(_, s)| s == key).map(|&(k, _)| k)
    }

    const KEYS: &'static [(Self, &'static str)] = &[
        (Self::GridTrackLimit, "layout.grid-track-limit"),
        (Self::WritingMode, "layout.writing-mode"),
        (
            Self::PositionedBlockAlignment,
            "layout.positioned-block-alignment",
        ),
        (Self::UnlinkedFlex, "layout.solver.flex"),
        (Self::UnlinkedGrid, "layout.solver.grid"),
        (Self::UnlinkedInline, "layout.solver.inline"),
        (Self::UnlinkedColumns, "layout.solver.columns"),
        (Self::UnlinkedSolver, "layout.solver"),
        (Self::Space, "layout.space"),
        (Self::Fragmentation, "layout.fragmentation"),
        (Self::Length, "layout.length"),
        (Self::Leaf, "layout.measured-leaf"),
        (Self::Node, "layout.node"),
        (Self::FontRange, "layout.font-range"),
        (Self::ReverseScroll, "layout.reverse-scroll"),
        #[cfg(exact_layout_diagnostics)]
        (Self::UnstableInsets, "layout.unstable-insets"),
    ];
}

/// Scrollport and scrollable extent in 1/64 px units from the solver's `ScrollGeometry`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollBounds {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub overflow_width: i32,
    pub overflow_height: i32,
    /// Physical bottom for readers that position content relative to the origin.
    pub overflow_bottom: i32,
    pub padding: [i32; 4],
}

impl super::LayoutRow {
    pub(super) fn edge_flags(&self, style: &ComputedStyle) -> u8 {
        use crate::style_ir::{StylePropId, StyleValue};
        let present = matches!(
            self.interior.as_deref(),
            Some([super::LayoutInterior::Scroll(_)])
        );
        let mut flags = u8::from(present) << 1;
        if self.kind == LayoutKind::Scroll {
            if style.horizontal_scroll() {
                flags |= super::HORIZONTAL_SCROLL;
            }
            if let Some(StyleValue::Keyword(width)) = style.extension(StylePropId::SCROLLBAR_WIDTH)
            {
                flags |= (width as u8) << 4;
            }
        }
        flags
    }
}

impl super::Extended {
    /// A box without its own scroll geometry is its own port.
    pub fn scroll(&self) -> Option<ScrollBounds> {
        (self.edge_flags & 2 != 0).then_some(self.bounds)
    }

    pub(super) fn field_margin_units(&self) -> [i32; 2] {
        if cfg!(all(exact_native, exact_android_canvas)) && self.scroll().is_none() {
            [self.bounds.top, self.bounds.overflow_bottom]
        } else {
            [0; 2]
        }
    }

    pub fn field_margins(&self) -> [f32; 2] {
        self.field_margin_units().map(super::points)
    }

    pub fn content_insets(&self) -> Option<[f32; 4]> {
        let edges = self.bounds.padding;
        (self.scroll().is_none() && edges != [0; 4]).then(|| edges.map(super::points))
    }

    pub fn scrollbar_width(&self) -> u8 {
        (self.edge_flags >> 4) & 3
    }

    pub fn horizontal_scroll(&self) -> bool {
        self.edge_flags & super::HORIZONTAL_SCROLL != 0
    }

    #[cfg(test)]
    pub(crate) fn clear_scroll(&mut self) {
        if self.scroll().is_some() {
            self.edge_flags &= !2;
            self.bounds = ScrollBounds::default();
        }
    }
}

impl ScrollBounds {
    /// The main-axis offset is a magnitude, even when overflow starts before the port.
    pub fn travel(self) -> (f64, f64) {
        let span = |extent: i32, port: i32| (f64::from(extent) - f64::from(port)).max(0.) / 64.;
        (
            span(self.overflow_width, self.width),
            span(self.overflow_height, self.height),
        )
    }
}

/// Additional geometry for a scroll container, text label or editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutInterior {
    Scroll(ScrollBounds),
    /// Top, right, bottom and left distances from the border box to the content, in 1/64 px.
    FieldInsets([i32; 4]),
}

/// One node's settled geometry emitted by `LayoutDriver::flush` when it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutDelta {
    pub id: SlotId,
    pub rect: Rect,
    pub baseline: i32,
    /// A measured leaf's first baseline from its content top, as the host measured
    /// it; zero for any other box. The box's `baseline` is held inside its height.
    pub first_line: i32,
    pub participates: bool,
    pub interior: Option<LayoutInterior>,
}

/// Counted solver work from one `LayoutDriver::flush` call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DriverStats {
    pub solver_work: u64,
    pub nodes_revalidated: u64,
    pub full_roots: u64,
    pub short_circuits: u64,
    pub child_questions: u64,
    #[cfg(debug_assertions)]
    pub measured_leaf_questions: u64,
    pub host_measurements: u64,
}

/// Each poll returns to the core after one layout checkpoint. Pending work
/// borrows the same driver and emitter until the flush finishes or is abandoned.
pub type LayoutFlush<'a> =
    core::pin::Pin<Box<dyn core::future::Future<Output = Result<DriverStats, CoreFault>> + 'a>>;

/// A closing host keeps polling this queue until it reports that storage is empty.
pub type LayoutRetirement = Box<dyn FnMut() -> bool>;

/// A reader that changed its computed layout on the final pass. Depths are
/// top, right, bottom, left and keyboard clearance in layout units.
pub type InsetChange = (SlotId, usize, i32, i32);

// The session, driver and host share the core's diagnostic selection.
#[cfg(exact_layout_diagnostics)]
#[derive(Default)]
pub struct InsetChanges {
    pub reads: u8,
    pub changes: alloc::vec::Vec<InsetChange>,
}
#[cfg(not(exact_layout_diagnostics))]
pub type InsetChanges = ();

#[cfg(exact_layout_diagnostics)]
#[macro_export]
macro_rules! layout_diagnostics {
    ($($body:tt)*) => { $($body)* };
}
#[cfg(not(exact_layout_diagnostics))]
#[macro_export]
macro_rules! layout_diagnostics {
    ($($body:tt)*) => {};
}

/// Per-session persistent layout driver. All mutations and flushes between `begin`
/// and `commit`/`rollback` are transactional (LLP 1190 C5).
pub trait LayoutDriver: core::any::Any {
    #[cfg(exact_layout_diagnostics)]
    fn inset_changes(&self) -> &[InsetChange] {
        &[]
    }
    fn retire(self: Box<Self>) -> LayoutRetirement;
    /// Install the session's text measurer before its first turn.
    fn set_text_source(&mut self, source: &TextSource);
    /// Record what a first layout left out, between turns (LLP 1186.006 D3). The
    /// session calls it when the host acknowledges a revision.
    fn settle(&mut self) {}
    fn begin(&mut self);
    #[must_use]
    fn commit(&mut self) -> bool;
    /// Undo every mutation and flush since `begin`, in work proportional to what the
    /// turn touched, and return the number of records replayed.
    #[must_use]
    fn rollback(&mut self) -> Option<u64>;

    /// One part of the mount. While it answers `false`, repeat with the same arguments.
    fn mount(
        &mut self,
        id: SlotId,
        parent: Option<SlotId>,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &str,
        root_space: Option<Constraints>,
    ) -> Result<bool, CoreFault>;

    /// One bounded part of the unmount; whether it is complete. Until it is, the
    /// caller makes this call again and no other.
    fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault>;

    /// Move `id` among `parent`'s children to sit immediately before `before` (or at the end).
    fn place_before(
        &mut self,
        id: SlotId,
        parent: SlotId,
        before: Option<SlotId>,
    ) -> Result<(), CoreFault>;

    fn set_style(&mut self, id: SlotId, style: &ComputedStyle) -> Result<(), CoreFault>;
    /// Apply the same update as `set_style` and optionally lend the retained
    /// value to the session. Never allocate a copy just to return it here.
    fn set_and_retain_style(
        &mut self,
        id: SlotId,
        style: &ComputedStyle,
    ) -> Result<Option<alloc::rc::Rc<ComputedStyle>>, CoreFault> {
        self.set_style(id, style)?;
        Ok(None)
    }
    /// One part of the text edit. While it answers `false`, repeat with the same arguments.
    fn set_text(&mut self, id: SlotId, text: &str) -> Result<bool, CoreFault>;
    /// Whether the host measures a text leaf as rendered Markdown.
    fn set_markdown(&mut self, _id: SlotId, _enabled: bool) -> Result<bool, CoreFault> {
        Ok(false)
    }
    /// Attach or clear multi-run styled spans on a Tier-1 text leaf (LLP 1186.005 D1).
    fn set_text_runs(
        &mut self,
        _id: SlotId,
        _runs: Option<alloc::boxed::Box<[OwnedTextRun]>>,
    ) -> Result<(), CoreFault> {
        Ok(())
    }
    fn set_kind(&mut self, id: SlotId, kind: LayoutKind) -> Result<(), CoreFault>;
    /// Only caption images need their source before the first layout pass.
    #[cfg(any(
        not(exact_core_product),
        exact_native,
        exact_button_metrics,
        exact_canvas_images
    ))]
    fn set_button_symbol(&mut self, _id: SlotId, _source: &str) -> Result<bool, CoreFault> {
        Ok(false)
    }
    /// Whether the last cell measurement confirmed that the caption has no glyph.
    #[cfg(all(exact_host_appkit, any(not(exact_core_product), exact_canvas_images)))]
    fn button_symbol_missing(&self, _id: SlotId) -> bool {
        false
    }
    /// Update or clear a replaced box's host-reported natural size in points.
    fn set_intrinsic_size(
        &mut self,
        _id: SlotId,
        _size: Option<(f32, f32)>,
    ) -> Result<(), CoreFault> {
        Ok(())
    }
    /// Update or clear width/height reservation candidates (`\n`-separated) for a live text node.
    fn set_text_reservation(
        &mut self,
        _id: SlotId,
        _reservation: Option<&str>,
    ) -> Result<(), CoreFault> {
        Ok(())
    }
    /// Update or clear a table cell's `colspan` (`row == false`) or `rowspan` (`row == true`).
    fn set_table_span(
        &mut self,
        _id: SlotId,
        _row: bool,
        _span: Option<u32>,
    ) -> Result<(), CoreFault> {
        Ok(())
    }
    /// Only mounted boxes whose current style reads view-local regions.
    fn view_regions(&self) -> Option<&alloc::collections::BTreeMap<SlotId, ViewRegions>> {
        None
    }
    fn set_view_regions(&mut self, _id: SlotId, _report: ViewReport) {}
    /// Settled padding and matching math inset limits, in 1/64 px.
    /// A matching source remains present while its inset is zero.
    fn scroll_padding(&self, _id: SlotId) -> ([i32; 4], [Option<i32>; 4]) {
        ([0; 4], [None; 4])
    }
    /// The root used by box lengths in rem, independent of inherited text size.
    fn set_root_font(&mut self, body: crate::style_ir::BodyFont) -> Result<bool, CoreFault>;
    /// Update the viewport safe-area insets in 1/64 px (`[top, right, bottom, left]`).
    fn set_insets(&mut self, _values: [i32; 4]) -> Result<(), CoreFault> {
        Ok(())
    }
    /// Update the complete document layout environment (`LLP 1245.000` S1).
    /// Defaults to forwarding quantized safe-area insets to [`Self::set_insets`].
    fn set_env(&mut self, env: &super::LayoutEnv) -> Result<(), CoreFault> {
        env.safe_area_units().map_or(Ok(()), |u| self.set_insets(u))
    }
    /// The physical allocation supplies insets. The pane's fixed content axes
    /// after clearance supply container lengths, including before a host report.
    fn set_owner(
        &mut self,
        _id: SlotId,
        _owner: Option<OwnerBlock>,
        _container: Option<(i32, Option<i32>)>,
    ) {
    }
    /// Cover (`covered == true`, solver `display: none`) or uncover a box in layout without
    /// changing its authored `ComputedStyle`.
    fn set_covered(&mut self, _id: SlotId, _covered: bool) -> Result<(), CoreFault> {
        Ok(())
    }
    /// Opt-in native button caption sizing policy (`LLP 1258.003` D1). Off by default so
    /// hostless comparison tests and kernel previews keep exact `64×34 pt` geometry.
    fn set_native_button_sizing(&mut self, _enabled: bool) {}
    #[cfg(any(exact_host_appkit, exact_button_metrics))]
    fn remeasure_text(&mut self) {}
    fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault>;

    /// Revalidate dirty subtrees and invoke `emit` only for nodes whose settled
    /// geometry changed since the previous flush or commit.
    fn flush<'a>(
        &'a mut self,
        text: &'a TextSource,
        emit: &'a mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> LayoutFlush<'a>;

    /// Synchronous flush for non-resumable turns (`CoreSession::turn`).
    /// Drivers that support full-budget revalidation may override this to avoid
    /// per-unit async yields; the default polls [`Self::flush`] to completion.
    fn flush_sync(
        &mut self,
        text: &TextSource,
        emit: &mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> Result<DriverStats, CoreFault> {
        let mut work = self.flush(text, emit);
        let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
        loop {
            if let core::task::Poll::Ready(result) = work.as_mut().poll(&mut cx) {
                break result;
            }
        }
    }

    /// Encoded Tier-2 glyph lines (UTF-8 wire payload) for a text box laid out by
    /// the inline engine, or `None` for Tier-1 measured leaves and non-text boxes.
    fn glyph_lines(&self, _id: SlotId) -> Option<alloc::string::String> {
        None
    }

    /// Encoded Tier-2 glyph lines with the slot's settled `text-decoration-line`
    /// bitmask (`1` = underline, `2` = line-through), which does not trigger layout
    /// invalidation and may therefore live only on `CoreSession`.
    fn glyph_lines_styled(
        &self,
        id: SlotId,
        _default_decorations: u8,
    ) -> Option<alloc::string::String> {
        self.glyph_lines(id)
    }

    /// Update the host font/typography environment revision so cached Tier-2
    /// `PreparedCore` and layout fragments re-measure on Dynamic Type / Bold Text
    /// / locale / font changes (`LLP 1186.004` D3).
    fn set_env_revision(&mut self, _rev: u64) {}

    /// Exact shrink-wrap width (in 1/64 px) preserving the line count at `max_width`
    /// without overflow (`LLP 1186.004` D4), or `None` on Tier-1 drivers / non-text slots.
    fn tight_text_width(&mut self, _id: SlotId, _max_width: i32, _precision: i32) -> Option<i32> {
        None
    }
}

/// Link-selectable constructor for a session's layout driver.
pub type LayoutDriverFactory = fn() -> Box<dyn LayoutDriver>;
