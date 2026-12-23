//! What a flex container records of each item it read, for a later edit to ask again.
use super::support::SimpleItem;
use crate::geometry::*;
use exact_layout::*;

/// Out of line: a first layout records nothing.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn record_flex_child_obs(
    node: NodeKey,
    my_serial: u64,
    keeps_run: bool,
    a: usize,
    b: usize,
    single_line: bool,
    c_inner: [Option<U>; 2],
    c_definite: [bool; 2],
    it: &SimpleItem,
    child_id: FragmentId,
    ctx: &StepContext<'_>,
    cold: &mut ColdContext<'_>,
) {
    let (child_space_id, given) = ctx.arena.with_space(child_id, |f, space| {
        (f.key.0, space.fixed.map(|size| size.is_some()))
    });
    let mut main_ok = !given[a]
        || (!it.obs_content_main()
            && !it.has_ratio()
            && (!it.needs_auto_min()
                || (it.size[a].is_some()
                    && (it.target + it.edges[a]) >= it.size[a].unwrap_or(ZERO))));
    let mut measure_unconstrained_block = false;
    if a == 1
        && !c_definite[1]
        && it.is_leaf()
        && !main_ok
        && given[1]
        && it.target == it.nat_h
        && !it.size[1].is_some()
        && it.min[1] == it.edges[1]
        && !it.max[1].is_some()
    {
        measure_unconstrained_block = true;
        main_ok = true;
    }
    // Laid out at its natural width, an item's layout alone does not show its minimum.
    let reads_minimum = it.shrinks() && ctx.tree.style(it.node).automatic_content_minimum(0);
    main_ok &= given[0] || !reads_minimum;
    // Its limits hide the flex base size the line weighed.
    let base_hidden = || {
        let natural = it.nat_w + it.edges[0];
        (it.shrinks() && it.max[0].get().is_some_and(|max| natural >= max))
            || (it.grow > 0. && natural <= it.min[0])
    };
    let intrinsic_main = a == 0
        && it.is_leaf()
        && !main_ok
        && (given[0] || reads_minimum)
        && it.measured_unconstrained()
        && !it.has_ratio()
        && !it.nat_block_cap.is_some()
        && !it.size[0].is_some()
        && !base_hidden();
    // A column can fix the final width to a fit-content measurement. Replaying
    // that fixed width alone cannot detect a change in the intrinsic widths.
    let fitted_cross = a == 1 && it.measured_unconstrained() && it.cross_known.is_some();
    let intrinsic_sizes = (intrinsic_main || fitted_cross).then(|| MinMaxSizes {
        min_content: it.clamp(0, it.nat_min_w + it.edges[0]),
        max_content: it.clamp(0, it.nat_w + it.edges[0]),
    });
    main_ok |= intrinsic_main;
    // A container's fitted width comes from intrinsic widths this record cannot recheck.
    let fitted_container =
        a == 1 && it.is_container() && !(it.stretch() && single_line) && !it.size[0].is_some();
    let cross_ok = !given[b]
        || (!fitted_container
            && (it.cross_known.is_some() || (single_line && c_inner[b].is_some())));
    let obs = ColdObs {
        parent: node,
        parent_solver: Solver::Flex,
        parent_run: my_serial,
        child: it.node,
        child_solver: it.child_display.child_solver(),
        child_run: (it.obs_serial != 0).then_some(it.obs_serial),
        fragment: child_id,
        space: child_space_id,
        ineligible: !(main_ok && cross_ok),
        measure_unconstrained_block,
        intrinsic_sizes,
        max_content_only: it.min_deferred(),
    };
    if !keeps_run || !it.obs_reused_prev() || !cold.observed(&obs) {
        cold.record_obs(obs);
    }
}
