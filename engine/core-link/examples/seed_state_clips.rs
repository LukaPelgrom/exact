//! A seeded product: the state plan's emitted links with the scroll view's clip
//! lowering added, which its plan does not use. The link-map check must refuse it.
mod fixture;

fixture::product!("body", clips = Some(exact_core_plan::CLIPS));
