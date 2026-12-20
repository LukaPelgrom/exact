//! Kernel schema vocabulary and numeric helpers.

pub use exact_schema::{
    material,
    metrics::{column_index, Column},
    NodeType, Overflow, PropId, ScrollEdgeEffect, StyleId, WhiteSpace, MATERIALS,
};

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
