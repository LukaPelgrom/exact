//! The cross size and baseline of a leaf item once its main size is known.
use super::support::*;
use super::*;

/// Whether a leaf's baseline found at the height `cap` holds at `req`. In a box too short for
/// it, the source decides (`MeasureLeaf::baseline_stays_in_box`).
#[inline]
fn baseline_holds(baseline: Option<U>, cap: OptU, req: Option<U>) -> bool {
    let cap = cap.get();
    let holds = |b: U| cap.is_none_or(|cap| b < cap) && req.is_none_or(|h| b <= h);
    cap.is_some() && cap == req || baseline.is_none_or(holds)
}

/// Measure or reuse a `natural_block_is_final()` leaf item's cross size and baseline
/// after main-axis flex distribution.
#[inline]
pub(super) fn measure_leaf_cross(
    a: usize,
    col_max_content: bool,
    it: &mut SimpleItem,
    tree: &dyn LayoutTree,
    env: EnvRevision,
    leaf_memos: &mut Pages<LeafMemo>,
) -> Option<()> {
    let natural = it.baselines.first;
    let baseline = if a == 0 {
        let w_content = it.target;
        let h_fixed = it.cross_known.get().map(|v| (v - it.edges[1]).max(ZERO));
        let min_h_c = (it.min[1] - it.edges[1]).max(ZERO);
        let max_h_c = it.max[1]
            .get()
            .map_or(U::MAX, |v| (v - it.edges[1]).max(ZERO));
        let hit = it.measured_unconstrained()
            && w_content >= it.nat_w
            && baseline_holds(natural, it.nat_block_cap, h_fixed);
        let (nat_h, bl) = if hit {
            (it.nat_h, natural)
        } else {
            let src = tree.leaf_source(it.node).flatten()?;
            let (_, _, nh, b) = measure_leaf_cached(
                tree,
                it.node,
                src.as_ref(),
                env,
                [Some(w_content), h_fixed],
                leaf_memos,
            )?;
            (nh, b)
        };
        it.nat_h = nat_h;
        let h_c = h_fixed.unwrap_or(nat_h).min(max_h_c).max(min_h_c);
        it.cross_used = h_c + it.edges[1];
        if h_fixed.is_none() && bl.is_some_and(|bl| bl > h_c) {
            core::hint::cold_path();
            let src = tree.leaf_source(it.node).flatten()?;
            let known = [Some(w_content), Some(h_c)];
            measure_leaf_cached(tree, it.node, src.as_ref(), env, known, leaf_memos)?.3
        } else {
            bl
        }
    } else {
        let h_content = it.target;
        if let Some(w_border) = it.cross_known.get() {
            let w_content = (w_border - it.edges[0]).max(ZERO);
            let bl = if it.measured_constrained()
                && baseline_holds(natural, it.nat_block_cap, Some(h_content))
            {
                natural
            } else {
                let src = tree.leaf_source(it.node).flatten()?;
                let (_, _, _, bl) = measure_leaf_cached(
                    tree,
                    it.node,
                    src.as_ref(),
                    env,
                    [Some(w_content), Some(h_content)],
                    leaf_memos,
                )?;
                bl
            };
            it.cross_used = w_border;
            bl
        } else if col_max_content {
            let (w_c, bl) = if it.measured_unconstrained()
                && baseline_holds(natural, it.nat_block_cap, Some(h_content))
            {
                (it.nat_w, natural)
            } else {
                let src = tree.leaf_source(it.node).flatten()?;
                let (_, max_w, nat_h, bl) = measure_leaf_cached(
                    tree,
                    it.node,
                    src.as_ref(),
                    env,
                    [None, Some(h_content)],
                    leaf_memos,
                )?;
                it.set_measured_unconstrained(true);
                it.nat_w = max_w;
                it.nat_h = nat_h;
                it.nat_block_cap = OptU::some(h_content);
                (it.nat_w, bl)
            };
            it.cross_used = it.clamp(0, w_c + it.edges[0]);
            // A maximum narrower than the text wraps it.
            if it.cross_used < w_c + it.edges[0] {
                return None;
            }
            bl
        } else {
            return None;
        }
    };
    let height = if a == 0 {
        it.cross_used
    } else {
        it.target + it.edges[1]
    };
    it.baselines.first = baseline.map(|bl| {
        let bl = bl + it.padding.top + it.border.top;
        // A scroll container's stays in its border box (CSS Align 3 §9.1).
        if bl > height && tree.style(it.node).is_scroll_container() {
            height
        } else {
            bl
        }
    });
    Some(())
}
