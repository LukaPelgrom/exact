//! A seeded product: the calls plan's emitted links with the `filter` step held, which no
//! body of its plan uses. The byte checks must refuse it by that step.
mod fixture;

fixture::product!("products/calls", keep = exact_core_eval::op::filter);
