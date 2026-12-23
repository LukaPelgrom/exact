//! Hello with unused theme, border, named-style, computed-style, block, offset and paint-table entries.
mod adapter;

adapter::product!(
    "hello",
    "links",
    property_mask = 128,
    theme = Some(exact_core_plan::FULL_THEME),
    styles = Some(&exact_core_plan::StyleUnit {
        borders: Some(exact_core_plan::read_border),
        block: Some(exact_core_plan::unsupported_blocks::<false>),
        grid: None,
        offsets: Some(&exact_core_plan::OFFSET_BASES),
        typography: None,
        insets: None,
        named: Some(exact_core_plan::NAMED_STYLES),
        bind: Some(exact_core_plan::bind_style),
        paint: Some(&exact_core_plan::paint::FIXED),
        ..exact_core_plan::SCALAR_STYLES
    }),
);
