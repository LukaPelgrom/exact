use super::dynamic_images;
use exact_core_plan::{native_tables::NativeTables, Links, StyleColumn};

/// [`dynamic_images`] for a desktop host that also reports each image's failure and
/// whose scroller reads scroll margins and padding.
pub const fn dynamic_desktop(column: StyleColumn) -> Links {
    const NATIVE: &NativeTables = &NativeTables::DYNAMIC
        .with_scroll_spacing()
        .with_text_export()
        .with_web_links();
    let links = dynamic_images(column);
    Links {
        native: Some(NATIVE),
        property_mask: links.property_mask | exact_core_plan::IMAGE_ERRORS,
        ..links
    }
}
