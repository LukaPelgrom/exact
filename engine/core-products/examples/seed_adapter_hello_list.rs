//! A product that selects list support without a list.
mod adapter;

adapter::product!(
    "hello",
    "links",
    property_mask = BASE.property_mask | exact_core_plan::LISTS | exact_core_plan::WINDOWS,
);
