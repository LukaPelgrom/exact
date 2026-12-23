//! Helper environment for `try_patch_prev_grid`: eligibility, offset recovery,
//! natural row-height probing, item finalization, and `ColdObs` recording.
use super::ItemSolvers;
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::simple_inline::support::{
    can_reuse_prebuilt, col_span_area_x, insert_or_reuse_childless, positioned_item_offset,
    record_grid_child_obs, solve_childless_item,
};
use crate::tracks::Track;
use exact_layout::*;

/// An item laid out to measure its row: its fragment, the inline size its column fixed,
/// and its run.
pub(super) type Prebuilt = (FragmentId, Option<(LayoutUnit, Definite)>, u64);

#[derive(Clone, Copy, Default)]
pub(super) struct ItemCell {
    pub(super) row_start: u16,
    pub(super) row_end: u16,
    pub(super) col_start: u8,
    pub(super) col_end: u8,
}

/// When normalization drops the area basis, undo the margin subtraction
/// only if the offer or a stretched border box still determines the area.
/// Row recovery already knows the column width for percentage edges.
pub(super) fn recover_extent(
    tree: &dyn LayoutTree,
    parent: &BoxStyle,
    calc: &CalcTable,
    node: NodeKey,
    space: &ConstraintSpace,
    axis: usize,
    column: Option<LayoutUnit>,
) -> Option<LayoutUnit> {
    if let Some(size) = space.percent_basis[axis] {
        return Some(size);
    }
    let style = tree.style(node);
    let margin = |side: usize| {
        let length = style.margin[side];
        if length == LengthValue::Auto || column.is_none() && length.reads_basis(calc) {
            return None;
        }
        Some(
            resolve_length(length, column, calc)
                .ok()?
                .unwrap_or_default(),
        )
    };
    let [start, end] = [[3, 1], [0, 2]][axis];
    let (before, after) = (margin(start)?, margin(end)?);
    if let Available::Definite(offer) = space.available[axis] {
        if offer > LayoutUnit::ZERO || (before == LayoutUnit::ZERO && after == LayoutUnit::ZERO) {
            return Some(offer + before + after);
        }
    }
    let (fixed, _) = space.fixed[axis]?;
    let align = item_alignment(parent, style, axis).0;
    let stretched = (align == AlignSelf::Stretch
        || (align == AlignSelf::Normal && style.aspect_ratio.is_none()))
        && !style.leaf_sizing.is_replaced()
        && style.size[axis] == LengthValue::Auto
        && (style.min_size[axis] == LengthValue::Auto || style.min_size[axis].is_zero_px())
        && style.max_size[axis] == LengthValue::Auto
        && (column.is_some() || !style.padding.iter().any(|p| p.reads_basis(calc)));
    if !stretched || fixed <= box_edges(style, column, calc).ok()?[axis] {
        return None;
    }
    Some(fixed + before + after)
}

/// A changed item with its final size and place. `in_slot` tells that the previous grid
/// already had its fragment.
pub(super) struct PatchedItem {
    pub(super) id: FragmentId,
    pub(super) child: ChildSummary,
    pub(super) offset: LayoutPoint,
    run: u64,
    in_slot: bool,
    fitted: bool,
}

pub(super) struct PatchEnv<'a, 'b> {
    pub(super) ctx: &'a StepContext<'b>,
    pub(super) sp: &'a ConstraintSpace,
    pub(super) info: &'a NodeInfo<'a>,
    pub(super) s: &'a BoxStyle,
    pub(super) geom: &'a BoxGeometry,
    pub(super) cols: &'a [Track],
    pub(super) calc: &'a CalcTable,
    pub(super) pf: FragmentId,
    pub(super) solvers: ItemSolvers,
    pub(super) prev_serial: Option<u64>,
    pub(super) kids: &'a [NodeKey],
    pub(super) cells: &'a [ItemCell],
    pub(super) dirty: &'a [usize],
    pub(super) dirty_flags: &'a [(bool, bool)],
    pub(super) max_row: usize,
    pub(super) last_item: usize,
    pub(super) row_gap: LayoutUnit,
    pub(super) old_size: LayoutSize,
    pub(super) old_bl: Baselines,
    pub(super) old_proof: HeightProof,
    pub(super) relaxed_block_fixed: bool,
    pub(super) required_fixed_h: Option<LayoutUnit>,
}

impl<'a, 'b> PatchEnv<'a, 'b> {
    #[inline]
    pub(super) fn col_area_x(&self, cell: ItemCell) -> (i64, LayoutUnit) {
        col_span_area_x(
            self.cols,
            self.geom.start[0],
            usize::from(cell.col_start),
            usize::from(cell.col_end),
        )
    }

    pub(super) fn item_eligible(&self, ch: NodeKey, cinfo: &NodeInfo<'_>) -> Option<(bool, bool)> {
        let (tree, s) = (self.ctx.tree, self.s);
        Some(self.solvers.eligible(tree, s, self.calc, ch, cinfo)?.0)
    }

    pub(super) fn expected_offset(
        &self,
        cs: &BoxStyle,
        is_leaf: bool,
        area: [(i64, LayoutUnit); 2],
        sz: LayoutSize,
    ) -> Option<LayoutPoint> {
        let fgeo =
            ItemGeometry::new((self.geom, self.s), (cs, is_leaf), area, false, self.calc).ok()?;
        Some(positioned_item_offset(&fgeo, cs, sz, self.calc)?.0)
    }

    pub(super) fn recover_row_h(
        &self,
        ch: NodeKey,
        sp: &ConstraintSpace,
        col_w: LayoutUnit,
    ) -> Option<LayoutUnit> {
        recover_extent(self.ctx.tree, self.s, self.calc, ch, sp, 1, Some(col_w))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn measure_natural_height(
        &self,
        idx: usize,
        cinfo: &NodeInfo<'_>,
        (has_kids, is_leaf): (bool, bool),
        old_frag: FragmentId,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<(LayoutUnit, Option<Prebuilt>)> {
        let ch = self.kids[idx];
        let cs = cinfo.style;
        if !self.geom.natural_height_suffices(cs, self.calc) {
            return None;
        }
        let (area_x, col_w) = self.col_area_x(self.cells[idx]);
        let mut mgeo = ItemGeometry::new(
            (self.geom, self.s),
            (cs, is_leaf),
            [(area_x, col_w), (0, LayoutUnit::ZERO)],
            true,
            self.calc,
        )
        .ok()?;
        let mb = mgeo.margin[1][0].unwrap_or_default() + mgeo.margin[1][1].unwrap_or_default();
        if has_kids {
            if mgeo.fit_inline {
                return None;
            }
            let (cid, crun, _) = cold.layout_child(
                self.ctx,
                (ch, cinfo),
                mgeo.space,
                None,
                Some(old_frag),
                budget,
            )?;
            let h = self.ctx.arena.read_child(cid, cs)?.size.height;
            Some((h + mb, Some((cid, mgeo.space.fixed[0], crun))))
        } else {
            let (_, h, _, _, _) =
                solve_childless_item(self.ctx.tree, ch, cs, &mut mgeo, is_leaf, cold.leaf_memos)?;
            Some((h + mb, None))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finalize_item(
        &self,
        idx: usize,
        cinfo: &NodeInfo<'_>,
        (has_kids, is_leaf): (bool, bool),
        row_area: (i64, LayoutUnit),
        old_frag: FragmentId,
        prebuilt: &mut Option<Prebuilt>,
        baselines: &mut Baselines,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<PatchedItem> {
        let ch = self.kids[idx];
        let cs = cinfo.style;
        let area = [self.col_area_x(self.cells[idx]), row_area];
        let mut fgeo =
            ItemGeometry::new((self.geom, self.s), (cs, is_leaf), area, false, self.calc).ok()?;
        let arena = self.ctx.arena;
        let slot = Some((self.pf, idx));
        let fitted = fgeo.fit_inline;
        let (id, run, in_slot, child) = if has_kids {
            if fgeo.fit_inline {
                return None;
            }
            let probe = prebuilt.take_if(|&mut (id, fixed_x, _)| {
                let height = arena.with(id, |f| f.size.height);
                can_reuse_prebuilt(self.ctx.tree, ch, cinfo, fixed_x, &fgeo.space, height)
            });
            let (id, run, in_slot) = if let Some((id, _, run)) = probe {
                (id, run, false)
            } else {
                let prev = Some(old_frag);
                cold.layout_child(self.ctx, (ch, cinfo), fgeo.space, slot, prev, budget)?
            };
            (id, run, in_slot, arena.read_child(id, cs)?)
        } else {
            let solved =
                solve_childless_item(self.ctx.tree, ch, cs, &mut fgeo, is_leaf, cold.leaf_memos)?;
            insert_or_reuse_childless(arena, cold, slot, (ch, cinfo), &fgeo.space, solved)
        };
        let placed = positioned_item_offset(&fgeo, cs, child.size, self.calc)
            .filter(|_| child.proof != HeightProof::Unproved);
        let Some((offset, flow)) = placed else {
            arena.release(id);
            return None;
        };
        // Removing a projection can change the exported line without resizing the item.
        let (height, lines) = (child.size.height, child.baselines);
        super::record_baselines(baselines, idx, self.last_item, flow[1], height, lines);
        Some(PatchedItem {
            id,
            child,
            offset,
            run,
            in_slot,
            fitted,
        })
    }

    pub(super) fn recover_cell_row(
        &self,
        jp: PlacedChild,
        ch: NodeKey,
        cell: ItemCell,
    ) -> Option<(LayoutUnit, Option<i64>)> {
        let (sp_id, sz) = self.ctx.arena.with(jp.fragment, |f| (f.key.0, f.size));
        let sp = self.ctx.arena.space(sp_id);
        let (_, cw) = self.col_area_x(cell);
        let rh = self.recover_row_h(ch, &sp, cw)?;
        let info = self.ctx.tree.node_info(ch);
        let is_leaf = info.children.is_empty() && info.has_leaf;
        let ry = self
            .expected_offset(info.style, is_leaf, [(0, cw), (0, rh)], sz)
            .map(|zero_off| i64::from(jp.offset.y.raw()) - i64::from(zero_off.y.raw()));
        Some((rh, ry))
    }

    pub(super) fn commit_child(
        &self,
        list: &mut ChildList,
        idx: usize,
        row_auto: bool,
        item: PatchedItem,
        cold: &mut ColdContext<'_>,
    ) {
        let arena = self.ctx.arena;
        if let Some(pser) = self.prev_serial.filter(|_| !item.in_slot) {
            let cell = self.cells[idx];
            record_grid_child_obs(
                arena,
                cold,
                (self.ctx.node, pser),
                (self.kids[idx], self.ctx.tree.style(self.kids[idx]).display),
                self.cols,
                (
                    usize::from(cell.col_start),
                    usize::from(cell.col_end),
                    row_auto,
                ),
                (item.id, item.run),
                (item.fitted, false),
            );
        }
        list.replace(
            arena,
            idx,
            PlacedChild {
                offset: item.offset,
                fragment: item.id,
            },
        );
        arena.release(item.id);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_fragment(
        &self,
        size: LayoutSize,
        children: ChildList,
        baselines: Baselines,
        height_changed: bool,
        touched: u32,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> FragmentId {
        let proof = match (
            self.relaxed_block_fixed,
            self.required_fixed_h,
            height_changed,
        ) {
            (true, Some(_), _) => HeightProof::Definite,
            (true, None, _) | (false, _, true) => HeightProof::Measured,
            (false, _, false) => self.old_proof,
        };
        budget.charge(touched.saturating_mul(3).saturating_add(3));
        let frag = Fragment {
            node: self.ctx.node,
            size,
            children,
            baselines,
            padding: self.geom.padding,
            border: self.s.border,
            overflow: border_box(size),
            proof,
            provisional: self.ctx.provisional,
            ..Default::default()
        };
        let id = self
            .ctx
            .arena
            .insert_box(self.ctx.key, self.sp, self.info, frag);
        if let Some(pser) = self.prev_serial {
            cold.set_last_serial(pser);
        }
        id
    }
}
