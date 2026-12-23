use super::{narrow, LayoutUnit, UnitDiagnostic};
use alloc::{vec, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistributionRule {
    PerItemTrunc,
    CumulativeFloor,
}
const ONE: i128 = 1 << 43;
fn factor(v: f32) -> (u64, bool) {
    let clamped = if v > 0. {
        v.clamp(1. / 1048576., 1048576.)
    } else {
        0.
    };
    ((f64::from(clamped) * ONE as f64) as u64, clamped != v)
}

fn shares(n: i128, weights: &[i128], rule: DistributionRule) -> Vec<i128> {
    let sum = weights.iter().sum();
    if sum == 0 {
        return vec![0; weights.len()];
    }
    let mut prefix = 0;
    let mut assigned = 0;
    weights
        .iter()
        .map(|&w| match rule {
            DistributionRule::PerItemTrunc => n * w / sum,
            DistributionRule::CumulativeFloor => {
                prefix += w;
                let end = (n * prefix).div_euclid(sum);
                let share = end - assigned;
                assigned = end;
                share
            }
        })
        .collect()
}

pub fn distribute_phase(
    total: LayoutUnit,
    factors: &[f32],
    rule: DistributionRule,
) -> (Vec<LayoutUnit>, Option<UnitDiagnostic>) {
    let mut diagnostic = None;
    let weights = factors
        .iter()
        .map(|&f| {
            let (w, clamped) = factor(f);
            if clamped {
                diagnostic = Some(UnitDiagnostic::FactorClamped);
            }
            i128::from(w)
        })
        .collect::<Vec<_>>();
    let mut out = Vec::with_capacity(weights.len());
    for v in shares(total.raw().into(), &weights, rule) {
        let (unit, d) = narrow(v);
        if diagnostic.is_none() {
            diagnostic = d;
        }
        out.push(unit);
    }
    (out, diagnostic)
}

/// Sizes in one main axis after subtracting margins, gaps and box edges.
#[derive(Clone, Copy, Debug)]
pub struct FlexItem {
    pub base: LayoutUnit,
    pub min: LayoutUnit,
    pub max: LayoutUnit,
    pub grow: f32,
    pub shrink: f32,
}
