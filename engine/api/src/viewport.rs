//! Canonical `#![no_std]` `#[repr(C)]` layout environment, foldable posture, viewport sample and
//! content owner records at the host-engine boundary (LLP 1245.000 S1 and S3).

use super::{Engine, SafeAreaInsets, Verdict, Viewport};
pub use exact_core::layout_seam::{LayoutRegions, SegmentRect, ViewportFold};

/// A mounted route root. A reused node number alone cannot identify an owner.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentOwnerId {
    pub node: u32,
    pub generation: u32,
}

/// The route controller's allocation and remaining safe area, in points.
/// Exclude clearance already applied by the host from both measurements.
/// Cover (1) leaves the band available for observations without insetting the
/// root. Contain (0) lays the root inside all four edges.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnerSample {
    pub width: f32,
    pub height: f32,
    pub safe_area: SafeAreaInsets,
    pub cover: u32,
}

/// Physical controller minimums and the opening gap of a headerless grouped list, in points.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControllerMargins {
    pub left: f32,
    pub right: f32,
    pub first_section_top: f32,
}

impl From<[f32; 2]> for ControllerMargins {
    fn from([left, right]: [f32; 2]) -> Self {
        Self {
            left,
            right,
            first_section_top: 0.,
        }
    }
}

/// One observation of a mounted scroll port, in native points.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMeasurement {
    pub adjusted: SafeAreaInsets,
    pub frame: SegmentRect,
    pub content: SegmentRect,
}

/// A scroll port's reach to the controller edges, remaining unsafe overlap,
/// and keyboard occlusion measured from the extended port.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollTerms {
    pub reach: SafeAreaInsets,
    pub overlap: SafeAreaInsets,
    pub keyboard: SafeAreaInsets,
}

/// Padding moves the rows. Only its matching inset share reduces host clearance.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollClearance {
    pub padding: SafeAreaInsets,
    pub credit: SafeAreaInsets,
}

/// Matching inset reads in physical top, right, bottom, left bit order.
/// A zero measurement still identifies the source of the padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NavigationClearance {
    pub padding: SafeAreaInsets,
    pub credit: SafeAreaInsets,
    pub edges: u8,
}

/// Session-owned document layout environment in CSS points (`LLP 1245.000` S1).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutEnv {
    pub safe_area: [f32; 4],
    pub viewport: [f32; 2],
    pub regions: LayoutRegions,
    pub fold: ViewportFold,
    pub keyboard_height: f32,
}

/// Complete atomic host viewport sample (`LLP 1245.000` S1).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewportSample {
    pub width: f32,
    pub height: f32,
    pub font: f32,
    pub safe_area: SafeAreaInsets,
    pub regions: LayoutRegions,
    pub keyboard_height: f32,
    pub fold: ViewportFold,
    /// System preferences in plan order. Bit 30 requests compact automatic splits.
    /// Bit 31 marks a linked, available pane controller.
    pub preferences: u32,
}

impl Default for ViewportSample {
    fn default() -> Self {
        Self::from_viewport(super::DEFAULT_VIEWPORT)
    }
}

impl ViewportSample {
    pub const fn from_viewport(viewport: Viewport) -> Self {
        Self {
            width: viewport.width,
            height: viewport.height,
            font: viewport.font,
            safe_area: SafeAreaInsets {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: 0.0,
            },
            regions: LayoutRegions::none(),
            keyboard_height: 0.0,
            fold: ViewportFold::continuous(),
            preferences: 0,
        }
    }

    pub const fn viewport(&self) -> Viewport {
        Viewport {
            width: self.width,
            height: self.height,
            font: self.font,
        }
    }

    /// Derive the canonical document [`LayoutEnv`] carried by this sample.
    pub const fn layout_env(&self) -> LayoutEnv {
        LayoutEnv {
            safe_area: [
                self.safe_area.top,
                self.safe_area.right,
                self.safe_area.bottom,
                self.safe_area.left,
            ],
            viewport: [self.width, self.height],
            regions: self.regions,
            fold: self.fold,
            keyboard_height: self.keyboard_height,
        }
    }

    /// Validate all fields before mutating any engine state (`P13`).
    pub fn validate(&self) -> Result<(), &'static str> {
        if !self.width.is_finite()
            || !self.height.is_finite()
            || !self.font.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
            || self.font <= 0.0
        {
            return Err("viewport width, height, and font must be finite and positive");
        }
        for edge in [
            self.safe_area.top,
            self.safe_area.right,
            self.safe_area.bottom,
            self.safe_area.left,
        ] {
            if !edge.is_finite() || edge < 0.0 {
                return Err("safe area insets must be finite and non-negative");
            }
        }
        if !self.keyboard_height.is_finite() || self.keyboard_height < 0.0 {
            return Err("keyboard_height must be finite and non-negative");
        }
        self.regions.validate()?;
        self.fold.validate()
    }
}

/// Optional atomic viewport/environment receiver (`LLP 1245.000` S1).
///
/// Applies `(width, height, font, safe_area, regions, keyboard_height, fold, preferences)` in one staged turn
/// with full rollback on refusal, keeping `exactViewport()`, `env(...)`, and split column rects
/// consistent without breaking existing `InsetViewport` implementors.
pub trait EnvViewport: Engine {
    fn resize_with_sample(&mut self, sample: ViewportSample) -> Verdict;
}
