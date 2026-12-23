//! Kernel schema vocabulary and numeric helpers.

pub use exact_schema::{
    material,
    metrics::{column_index, Column},
    outside_paint_order,
    paint_order::button_policy,
    NodeType, Overflow, PropId, ScrollEdgeEffect, StyleId, WhiteSpace, MATERIALS,
};

/// Apple presenters can use the web column for ordinary styles. Keep
/// their measured safeAreaPadding default in either case (LLP 1123 D11).
pub fn safe_area_padding(column: Column) -> f32 {
    use crate::AdmissionHost::{self, AppKit, UIKit};
    match (AdmissionHost::CURRENT, column) {
        (AppKit | UIKit, _) | (_, Column::Ios | Column::Mac) => 16.,
        _ => 0.,
    }
}

pub fn list_row_inset(column: Column) -> Option<f32> {
    exact_schema::metrics::length_in(exact_schema::metric::LIST_ROW_INSET, column, 0., 0.)
}

#[cfg(not(exact_core_no_std))]
pub(crate) use core::primitive::f64 as float;
#[cfg(exact_core_no_std)]
pub(crate) use libm as float;

#[inline]
pub fn f64_fract_is_zero(n: f64) -> bool {
    n.is_finite() && float::trunc(n) == n
}

#[inline]
pub(crate) fn f64_round(n: f64) -> f64 {
    float::round(n)
}
