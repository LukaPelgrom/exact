//! A seeded product: the state plan's emitted links with a row of the admission table
//! with no unit selected, which its plan does not declare. The link-map check must
//! refuse it.
mod fixture;

fixture::product!(
    "body",
    property_mask = BASE.property_mask | exact_core_plan::UNREAD_ROWS
);
