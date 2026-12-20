//! CSS viewport lengths. Native surfaces have no retractable browser chrome.
use super::{Dimension, Env};

/// The viewport dimension a CSS length uses (CSS Values 4 §6.1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ViewportUnit {
    /// Large viewport width (`vw`).
    Vw,
    /// Large viewport height (`vh`).
    Vh,
    /// The smaller large viewport dimension.
    Vmin,
    /// The larger large viewport dimension.
    Vmax,
    /// Small viewport width.
    Svw,
    /// Small viewport height.
    Svh,
    /// Large viewport width.
    Lvw,
    /// Large viewport height.
    Lvh,
    /// Dynamic viewport width.
    Dvw,
    /// Dynamic viewport height.
    Dvh,
}

impl ViewportUnit {
    /// Every supported unit, in wire order (kinds 14–23).
    pub const ALL: [Self; 10] = [
        Self::Vw,
        Self::Vh,
        Self::Vmin,
        Self::Vmax,
        Self::Svw,
        Self::Svh,
        Self::Lvw,
        Self::Lvh,
        Self::Dvw,
        Self::Dvh,
    ];

    /// The CSS suffix.
    pub fn name(self) -> &'static str {
        [
            "vw", "vh", "vmin", "vmax", "svw", "svh", "lvw", "lvh", "dvw", "dvh",
        ][self as usize]
    }

    /// The viewport's length in points. Native windows have no browser chrome.
    pub fn basis(self, env: &Env) -> f32 {
        // LLP 1075.003 §9.11: the window's, when the host lays the page out
        // in a sheet's smaller viewport.
        let (w, h) = env
            .screen
            .unwrap_or((env.viewport_width, env.viewport_height));
        match self {
            Self::Vw | Self::Svw | Self::Lvw | Self::Dvw => w,
            Self::Vh | Self::Svh | Self::Lvh | Self::Dvh => h,
            Self::Vmin => w.min(h),
            Self::Vmax => w.max(h),
        }
    }
}

pub(super) fn parse(text: &str) -> Option<Dimension> {
    let text = text.trim_matches(['\t', '\n', '\u{c}', '\r', ' ']);
    ViewportUnit::ALL.into_iter().find_map(|unit| {
        let split = text.len().checked_sub(unit.name().len())?;
        let (number, suffix) = text.split_at_checked(split)?;
        if !suffix.eq_ignore_ascii_case(unit.name()) {
            return None;
        }
        super::parse_css_f32(number).map(|value| Dimension::Viewport(unit, value))
    })
}
