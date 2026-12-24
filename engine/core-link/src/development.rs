use crate::dynamic;
use exact_core_plan::{
    tabs, Links, SourceLinks, StyleColumn, DYNAMIC_SOURCES, FULL_THEME, IMAGES, IMAGE_ERRORS, TABS,
};
use exact_plan::Plan;

pub(super) const DATA: SourceLinks = DYNAMIC_SOURCES
    .with_viewport()
    .with_geometry()
    .with_host_facts()
    .with_page();

pub(super) fn layout_readers(
    selectors: &mut String,
    plan: &Plan,
    admission: &exact_core_plan::Admission,
) {
    if plan.reads_split() {
        selectors.push_str(".with_split_reads()");
    } else if admission.used.contains_key("resource.exactViewport") {
        selectors.push_str(".with_viewport()");
    }
    if admission.used.contains_key("resource.exactGeometry")
        || admission.used.contains_key("resource.exactNativeChain")
    {
        selectors.push_str(".with_geometry()");
    }
}

pub(super) const fn dynamic_theme(
    mut theme: exact_core_plan::ThemeLink,
) -> exact_core_plan::ThemeLink {
    theme.batch = Some(crate::style::theme_batch::run);
    theme
}

/// Dynamic windows on Apple, Linux and Windows present split routes.
pub const fn dynamic_window(column: StyleColumn, images: bool) -> Links {
    let links = if images {
        crate::dynamic_images(column)
    } else {
        dynamic(column)
    };
    split_readers(links, false)
}

/// A window can load a different plan on the next launch. Only per-app
/// products select the reader from the current plan.
pub const fn split_readers(mut links: Links, accounts: bool) -> Links {
    links.data = Some(if accounts {
        &const { DATA.with_accounts().with_split_reads() }
    } else {
        &const { DATA.with_split_reads() }
    });
    links
}

/// Use the same links for preview admission and session startup (LLP 1258.003).
pub fn development(plan: &Plan, column: StyleColumn, accounts: bool) -> Links {
    let base = split_readers(dynamic(column), accounts);
    Links {
        theme: Some(dynamic_theme(FULL_THEME)),
        property_mask: (base.property_mask & !TABS) | tabs(plan) | IMAGES | IMAGE_ERRORS,
        ..base
    }
}

#[cfg(test)]
#[path = "development_tests.rs"]
mod tests;
