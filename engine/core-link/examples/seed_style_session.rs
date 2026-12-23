//! A static styled plan with the evaluator and stateful mount linked.
mod fixture;

fixture::product!("products/style", run = Some(exact_core_eval::run));
