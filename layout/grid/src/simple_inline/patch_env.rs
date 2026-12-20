//! Helper environment for `try_patch_prev_grid`: eligibility, offset recovery,
//! natural row-height probing, item finalization, and `ColdObs` recording.
use super::{layout_container, ItemSolvers};
use crate::geometry::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::simple_inline::support::{
    can_reuse_prebuilt, col_span_area_x, insert_grid_fragment, insert_or_reuse_childless,
    positioned_item_offset, read_container_frag, record_grid_child_obs, solve_childless_item,
};
use crate::tracks::Track;
use exact_layout::*;

#[derive(Clone, Copy, Default)]
pub(super) struct ItemCell {
    pub(super) row_start: u16,
    pub(super) row_end: u16,
    pub(super) col_start: u8,
    pub(super) col_end: u8,
}

#[inline]
pub(super) fn rect_fits_in_box(ov: LayoutRect, off: LayoutPoint, size: LayoutSize) -> bool {
    i64::from(off.x.raw()) + i64::from(ov.x.raw()) >= 0
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) >= 0
        && i64::from(off.x.raw()) + i64::from(ov.x.raw()) + i64::from(ov.width.raw())
            <= i64::from(size.width.raw())
        && i64::from(off.y.raw()) + i64::from(ov.y.raw()) + i64::from(ov.height.raw())
            <= i64::from(size.height.raw())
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
    pub(super) rec_obs: bool,
    pub(super) prev_serial: Option<u64>,
    pub(super) kids: &'a [NodeKey],
    pub(super) cells: &'a [ItemCell],
    pub(super) dirty: &'a [usize],
    pub(super) dirty_flags: &'a [(bool, bool)],
    pub(super) max_row: usize,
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
        self.solvers
            .eligible(self.ctx.tree, self.s, self.calc, ch, cinfo)
    }

    pub(super) fn expected_offset(
        &self,
        cs: &BoxStyle,
        is_leaf: bool,
        area: [(i64, LayoutUnit); 2],
        sz: LayoutSize,
    ) -> Option<(LayoutPoint, i64)> {
        let fgeo =
            ItemGeometry::new((self.geom, self.s), (cs, is_leaf), area, false, self.calc).ok()?;
        positioned_item_offset(&fgeo, cs, sz, self.calc)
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
    ) -> Option<(LayoutUnit, Option<(FragmentId, ConstraintSpace, u64)>)> {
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
            let (cid, crun, _) = layout_container(
                self.ctx,
                (ch, cinfo),
                &mgeo.space,
                None,
                Some(old_frag),
                cold,
                budget,
            )?;
            let (h, oof_empty) = self
                .ctx
                .arena
                .with(cid, |f| (f.size.height, f.out_of_flow.is_empty()));
            if !oof_empty {
                self.ctx.arena.release(cid);
                return None;
            }
            Some((h + mb, Some((cid, mgeo.space, crun))))
        } else {
            let (_, h, _, _, _) =
                solve_childless_item(self.ctx.tree, ch, cs, &mut mgeo, is_leaf, cold.leaf_memos)?;
            Some((h + mb, None))
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(super) fn finalize_item(
        &self,
        idx: usize,
        cinfo: &NodeInfo<'_>,
        (has_kids, is_leaf): (bool, bool),
        row_area: (i64, LayoutUnit),
        old_frag: FragmentId,
        prebuilt: Option<(FragmentId, ConstraintSpace, u64)>,
        cold: &mut ColdContext<'_>,
        budget: &mut Budget,
    ) -> Option<(
        FragmentId,
        LayoutSize,
        LayoutRect,
        Baselines,
        LayoutPoint,
        u64,
        bool,
    )> {
        let ch = self.kids[idx];
        let cs = cinfo.style;
        let area = [self.col_area_x(self.cells[idx]), row_area];
        let mut fgeo =
            ItemGeometry::new((self.geom, self.s), (cs, is_leaf), area, false, self.calc).ok()?;
        let arena = self.ctx.arena;
        let (cid, f_size, f_ov, f_bls, child_run, reused_prev) = if has_kids {
            if fgeo.fit_inline {
                if let Some((pid, _, _)) = prebuilt {
                    arena.release(pid);
                }
                return None;
            }
            let mut reused_pb = None;
            if let Some((pid, pspace, prun)) = prebuilt {
                let p_h = arena.with(pid, |f| f.size.height);
                if can_reuse_prebuilt(
                    self.ctx.tree,
                    ch,
                    cinfo,
                    (
                        pspace.available[0],
                        pspace.fixed[0],
                        pspace.percent_basis[0],
                    ),
                    &fgeo.space,
                    p_h,
                ) {
                    reused_pb = Some((pid, prun));
                } else {
                    arena.release(pid);
                }
            }
            let (cid, crun, reused_p) = if let Some((pid, prun)) = reused_pb {
                (pid, prun, false)
            } else {
                layout_container(
                    self.ctx,
                    (ch, cinfo),
                    &fgeo.space,
                    Some((self.pf, idx)),
                    Some(old_frag),
                    cold,
                    budget,
                )?
            };
            let (sz, ov, bl, pr) = read_container_frag(arena, cid, cs)?;
            if pr == HeightProof::Unproved {
                arena.release(cid);
                return None;
            }
            (cid, sz, ov, bl, crun, reused_p)
        } else {
            if let Some((pid, _, _)) = prebuilt {
                arena.release(pid);
            }
            let solved =
                solve_childless_item(self.ctx.tree, ch, cs, &mut fgeo, is_leaf, cold.leaf_memos)?;
            if solved.4 == HeightProof::Unproved {
                return None;
            }
            insert_or_reuse_childless(
                arena,
                cold,
                Some((self.pf, idx)),
                (ch, cinfo, is_leaf),
                &fgeo.space,
                solved,
                self.rec_obs,
            )
        };

        let Some((offset, _)) = positioned_item_offset(&fgeo, cs, f_size, self.calc) else {
            arena.release(cid);
            return None;
        };
        Some((cid, f_size, f_ov, f_bls, offset, child_run, reused_prev))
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
            .map(|(zero_off, _)| i64::from(jp.offset.y.raw()) - i64::from(zero_off.y.raw()));
        Some((rh, ry))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn commit_child(
        &self,
        list: &mut ChildList,
        idx: usize,
        display: Display,
        row_auto: bool,
        cid: FragmentId,
        offset: LayoutPoint,
        child_run: u64,
        reused_prev: bool,
        cold: &mut ColdContext<'_>,
    ) {
        let arena = self.ctx.arena;
        if let Some(pser) = self.prev_serial.filter(|_| !reused_prev) {
            let cell = self.cells[idx];
            record_grid_child_obs(
                arena,
                cold,
                (self.ctx.node, pser),
                (self.kids[idx], display),
                self.cols,
                (
                    usize::from(cell.col_start),
                    usize::from(cell.col_end),
                    row_auto,
                ),
                (cid, child_run),
            );
        }
        list.replace(
            arena,
            idx,
            PlacedChild {
                offset,
                fragment: cid,
            },
        );
        arena.release(cid);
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
            key: self.ctx.key.unwrap_or_default(),
            size,
            children,
            baselines,
            padding: self.geom.padding,
            border: self.s.border,
            overflow: border_box(size),
            scroll: None,
            proof,
            provisional: self.ctx.provisional,
            ..Default::default()
        };
        let id = insert_grid_fragment(self.ctx, self.sp, self.info, frag);
        if let Some(pser) = self.prev_serial {
            cold.set_last_serial(pser);
        }
        id
    }
}
