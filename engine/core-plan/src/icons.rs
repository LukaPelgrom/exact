//! @ref LLP 1121 D10 — read a live icon name as the compiler reads a literal.

use alloc::{format, string::String};
use exact_plan::{IconsRow, Plan, StrId};
use exact_schema::Icon;

fn text(plan: &Plan, id: StrId) -> &str {
    plan.strings.get(id.0 as usize).unwrap_or("")
}

/// @ref LLP 1121 stage 14 C2 — the one path reader. Every caller gets the
/// fill rule with the path, or None for a rule the SDK can't draw.
pub fn icon_of<'a>(plan: &'a Plan, row: &IconsRow) -> Option<Icon<'a>> {
    let s = |id| text(plan, id);
    Icon::of_row(
        s(row.sf),
        s(row.view_box),
        s(row.path.raw_for_icon()),
        s(row.svg),
    )
}

pub fn resolve_source(plan: &Plan, source: &str) -> Option<String> {
    let name = source.strip_prefix("symbol:")?;
    let mut icons = plan.icons.iter();
    let row = match name.strip_prefix("sf/") {
        Some("") => return None,
        Some(sf) => icons.find(|i| text(plan, i.sf) == sf),
        None => icons.find(|i| text(plan, i.name) == name),
    }?;
    Some(format!("symbol:{}", icon_of(plan, row)?.form()))
}
