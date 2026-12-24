use super::{flex, parity, Resolved};
use exact_layout::{BoxStyle, GridAlignment, LengthValue};

pub(super) fn alignment(value: &str) -> Result<GridAlignment, String> {
    let alignment =
        parity::grid_alignment(value).map_err(|reason| format!("style adapter {reason}"))?;
    // The edge variants store only a safe flag. Default alignment can
    // limit overflow where an explicit unsafe preference would not.
    if value.starts_with("unsafe ") && !matches!(alignment, GridAlignment::Unsafe(_)) {
        return Err("positioned alignment".into());
    }
    Ok(alignment)
}

impl Resolved {
    pub(super) fn apply_positioned_alignment(
        &self,
        child: &mut BoxStyle,
        parent: Option<&parity::Computed>,
    ) -> Result<(), String> {
        if let Some(align) = self.abspos_align_self {
            // A static flex position cannot encode safe overflow. With
            // orthogonal writing modes it can affect either physical axis.
            let [top, right, bottom, left] = child.inset;
            let auto = [LengthValue::Auto; 2];
            if matches!(
                align,
                GridAlignment::Safe(_)
                    | GridAlignment::SelfStart { safe: true }
                    | GridAlignment::SelfEnd { safe: true }
            ) && parent.is_some_and(|p| flex(p.style.display))
                && ([left, right] == auto || [top, bottom] == auto)
            {
                return Err("safe flex static position".into());
            }
            child.grid_item.align_self = align;
            if let GridAlignment::Standard(a) | GridAlignment::Safe(a) | GridAlignment::Unsafe(a) =
                align
            {
                child.align_self = a;
            }
        }
        if let Some(align) = self.abspos_justify_self {
            child.grid_item.justify_self = align;
        }
        Ok(())
    }
}
