//! The kept measurements of a leaf: what one records, and which later question it answers.
use super::*;

#[inline]
pub(super) fn baseline_safe(baseline: i32, cap: i32, req_h: Option<U>) -> bool {
    cap == NO_LEAF_UNIT
        || req_h.is_some_and(|h| h.raw() == cap)
        || baseline == NO_LEAF_UNIT
        || baseline < cap
}

#[inline]
pub(super) fn memo_baseline(baseline: i32) -> Option<U> {
    (baseline != NO_LEAF_UNIT).then(|| U::from_raw(baseline))
}

#[inline]
pub(super) fn lookup_memo(
    memo: &LeafMemo,
    source: Option<&dyn MeasureLeaf>,
    known: [Option<U>; 2],
    allow_definite_reuse: bool,
) -> Option<LeafMetrics> {
    let metrics = |w, nat_h, baseline| {
        let h = known[1].unwrap_or(nat_h);
        let mut out = LeafMetrics::fixed([w, h]);
        out.baseline = memo_baseline(baseline);
        if out.baseline > Some(h) && source.is_none_or(|s| s.baseline_stays_in_box()) {
            out.baseline = Some(h);
        }
        out.contributions[1] = MinMaxSizes::fixed(nat_h);
        out
    };
    if let Some(w) = known[0] {
        if memo.last_w == w.raw()
            && baseline_safe(memo.last_baseline, memo.last_block_cap, known[1])
        {
            return Some(metrics(w, U::from_raw(memo.last_h), memo.last_baseline));
        }
    }
    if !baseline_safe(memo.nat_baseline, memo.nat_block_cap, known[1]) {
        return None;
    }
    let nat_h = U::from_raw(memo.nat_h);
    if let Some(w) = known[0] {
        if (memo.max_w != NO_LEAF_UNIT && w.raw() >= memo.max_w)
            || (memo.invariant_from != NO_LEAF_UNIT && w.raw() >= memo.invariant_from)
        {
            return Some(metrics(w, nat_h, memo.nat_baseline));
        }
        if allow_definite_reuse && memo.max_w != NO_LEAF_UNIT {
            return Some(metrics(w, known[1]?, memo.nat_baseline));
        }
        return None;
    }
    if memo.min_w == NO_LEAF_UNIT || memo.max_w == NO_LEAF_UNIT {
        return None;
    }
    let mut out = metrics(U::from_raw(memo.max_w), nat_h, memo.nat_baseline);
    out.contributions[0].min_content = U::from_raw(memo.min_w);
    Some(out)
}

#[inline]
pub(super) fn record_memo(
    memo: &mut LeafMemo,
    known: [Option<U>; 2],
    m: &LeafMetrics,
    inv: Option<U>,
) {
    let baseline = m.baseline.map_or(NO_LEAF_UNIT, U::raw);
    let cap = known[1].map_or(NO_LEAF_UNIT, U::raw);
    let nat_h = m.contributions[1].max_content.raw();
    if let Some(w) = known[0] {
        memo.last_w = w.raw();
        memo.last_h = nat_h;
        memo.last_baseline = baseline;
        memo.last_block_cap = cap;
        let Some(floor) = inv.filter(|&f| f <= w && cap == NO_LEAF_UNIT) else {
            return;
        };
        if memo.invariant_from == NO_LEAF_UNIT || floor.raw() < memo.invariant_from {
            memo.invariant_from = floor.raw();
        }
        if memo.max_w != NO_LEAF_UNIT && memo.nat_block_cap == NO_LEAF_UNIT {
            return;
        }
    } else {
        if memo.min_w != NO_LEAF_UNIT && cap != NO_LEAF_UNIT {
            return;
        }
        // A capped intrinsic probe can fill in the widths without replacing a known baseline.
        let has_natural = memo.max_w != NO_LEAF_UNIT || memo.invariant_from != NO_LEAF_UNIT;
        memo.min_w = m.contributions[0].min_content.raw();
        memo.max_w = m.contributions[0].max_content.raw();
        if has_natural && memo.nat_block_cap == NO_LEAF_UNIT && cap != NO_LEAF_UNIT {
            return;
        }
    }
    memo.nat_h = nat_h;
    memo.nat_baseline = baseline;
    memo.nat_block_cap = cap;
}

impl Pages<LeafMemo> {
    pub(super) fn current(
        &mut self,
        node: NodeKey,
        epoch: Epoch,
        env: EnvRevision,
    ) -> &mut LeafMemo {
        let entry = self.get_or_insert_with(node, || LeafMemo::empty(epoch, env));
        if entry.epoch != epoch || entry.env != env {
            core::hint::cold_path();
            *entry = LeafMemo::empty(epoch, env);
        }
        entry
    }
}
