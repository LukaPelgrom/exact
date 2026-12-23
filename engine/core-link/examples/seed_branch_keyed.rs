//! A seeded product: the conditional plan's emitted links with the keyed region link,
//! whose kept rows its plan does not use. The link-map check must refuse it.
mod fixture;

fixture::product!(
    "products/branch",
    regions = Some(exact_core_plan::KEYED_REGIONS)
);
