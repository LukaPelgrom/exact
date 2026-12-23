//! A seeded product: the row-only plan's emitted links with the flex driver whose frames
//! lay a column out again from the layout it kept, which its plan cannot have. The link-map
//! check must refuse it.
mod fixture;

fixture::product!(
    "products/flex",
    layout = Some(exact_core_layout::driver_flex_without_inline)
);
