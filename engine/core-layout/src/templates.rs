//! Typed column recipes supplied only by a plan that declares a grid template.
use alloc::collections::BTreeMap;
use alloc::{boxed::Box, string::String, vec::Vec};
use exact_core::layout_seam::LayoutDriver;
use exact_layout::{AuthoredPercentage, GridAutoRepeat, GridTrackSize, LengthValue};

pub(crate) type Columns =
    Box<dyn Fn(u32, f32) -> Option<(Vec<GridTrackSize>, Option<GridAutoRepeat>)>>;

#[derive(Clone, Copy, Debug)]
pub enum Breadth {
    Auto,
    MinContent,
    MaxContent,
    Px(f32),
    Rem(f32),
    Percent(i32),
    Fr(f32),
    FitPx(f32),
    FitRem(f32),
    FitPercent(i32),
    /// `min(a, b)` of two lengths, such as `min(100%, 180px)` in a responsive repeat.
    Min(Length, Length),
}

/// A length inside a track function. Generated links name the variants beside
/// `Breadth`'s, so they carry their own names.
#[derive(Clone, Copy, Debug)]
pub enum Length {
    LengthPx(f32),
    LengthRem(f32),
    LengthPercent(i32),
}

#[derive(Clone, Copy, Debug)]
pub enum Track {
    Size(Breadth),
    MinMax(Breadth, Breadth),
    AutoFill(Breadth, Option<Breadth>),
    AutoFit(Breadth, Option<Breadth>),
}

fn breadth(value: Breadth, rem: f32) -> GridTrackSize {
    let percent = |n| LengthValue::AuthoredPercent(AuthoredPercentage::from_basis_points(n));
    let length = |l| match l {
        Length::LengthPx(n) => LengthValue::Px(n),
        Length::LengthRem(n) => LengthValue::Px(n * rem),
        Length::LengthPercent(n) => percent(n),
    };
    match value {
        Breadth::Auto => GridTrackSize::Auto,
        Breadth::MinContent => GridTrackSize::MinContent,
        Breadth::MaxContent => GridTrackSize::MaxContent,
        Breadth::Px(n) => GridTrackSize::Length(LengthValue::Px(n)),
        Breadth::Rem(n) => GridTrackSize::Length(LengthValue::Px(n * rem)),
        Breadth::Percent(n) => GridTrackSize::Length(percent(n)),
        Breadth::Fr(n) => GridTrackSize::Fr(n),
        Breadth::FitPx(n) => GridTrackSize::FitContent(LengthValue::Px(n)),
        Breadth::FitRem(n) => GridTrackSize::FitContent(LengthValue::Px(n * rem)),
        Breadth::FitPercent(n) => GridTrackSize::FitContent(percent(n)),
        Breadth::Min(a, b) => GridTrackSize::MinLength([length(a), length(b)]),
    }
}

fn resolve_tracks(tracks: &[Track], rem: f32) -> (Vec<GridTrackSize>, Option<GridAutoRepeat>) {
    let mut fixed = Vec::with_capacity(tracks.len());
    let mut auto_repeat: Option<GridAutoRepeat> = None;
    for &track in tracks {
        match track {
            Track::Size(size) => fixed.push(breadth(size, rem)),
            Track::MinMax(min, max) => {
                fixed.push(GridTrackSize::MinMax(Box::new((
                    breadth(min, rem),
                    breadth(max, rem),
                ))));
            }
            Track::AutoFill(min, max) | Track::AutoFit(min, max) => {
                let fit = matches!(track, Track::AutoFit(..));
                let item = match max {
                    Some(max) => {
                        GridTrackSize::MinMax(Box::new((breadth(min, rem), breadth(max, rem))))
                    }
                    None => breadth(min, rem),
                };
                let slot = auto_repeat.get_or_insert_with(|| GridAutoRepeat {
                    at: fixed.len(),
                    tracks: Vec::new(),
                    fit,
                });
                slot.tracks.push(item);
            }
        }
    }
    (fixed, auto_repeat)
}

impl super::CoreLayoutDriver {
    /// This driver with a plan's column recipes, by template ID.
    pub fn with_columns(mut self, rows: BTreeMap<u32, Vec<Track>>) -> Self {
        self.columns = Some(Box::new(move |id, rem| {
            rows.get(&id).map(|tracks| resolve_tracks(tracks, rem))
        }));
        self
    }
}

pub fn install(
    driver: Box<dyn LayoutDriver>,
    rows: BTreeMap<u32, Vec<Track>>,
) -> Result<Box<dyn LayoutDriver>, String> {
    let driver = (driver as Box<dyn core::any::Any>)
        .downcast::<super::CoreLayoutDriver>()
        .map_err(|_| "grid templates require the core layout driver")?;
    Ok(Box::new(driver.with_columns(rows)))
}
