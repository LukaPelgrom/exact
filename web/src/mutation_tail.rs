//! The end of a page's script: the URL helpers its links read and the edits a region split makes.
use crate::{census::Census, plan::Plan, projection::Page, regions::Edit};

/// Add the URL code that a cold region's links read and its script does not already carry.
pub(super) fn cold_links(plan: &Plan, census: &Census, head: &mut String) -> Result<(), String> {
    if let Some(cold) = &plan.facts.cold_region {
        if plan.facts.route_href.get() {
            if !cold.has_url {
                let split_active = crate::routes::split::active(plan, census);
                head.push_str(&crate::routes::prelude(plan, false, split_active));
            }
            head.push_str(&crate::routes::href_helper(plan)?);
        }
    }
    Ok(())
}

/// A launch script shares its encoder (`attach_launch`); a URL prelude has one where it reads.
pub(super) fn encodes(plan: &Plan, launch: bool, reads_url: bool) -> bool {
    launch
        || (reads_url
            || (plan.facts.cold_region.as_ref())
                .is_some_and(|cold| cold.has_url || plan.facts.route_href.get()))
            && crate::routes::prelude_encodes(plan)
}

/// Record the script removal and the adoption that a split page leaves to its regions.
/// `js` is the script's tail, which starts at `start` in the activation.
pub(super) fn split(
    page: &mut Page,
    start: usize,
    js: &str,
    adopt: usize,
    tail_remove: Option<usize>,
    remove: &str,
) {
    if let Some(offset) = tail_remove {
        page.region_edits
            .push(Edit::at(start + offset, remove, String::new()));
    }
    let body = &js[adopt..js.len() - "})();</script>".len()];
    page.region_edits
        .push(Edit::at(start + adopt, body, String::new()));
}
