//! Check finite host answers before baking the default sample. A different display or
//! page state can select another answer after launch (LLP 1039 and 1069.000).
use super::BakeError;
use exact_plan::{Plan, TypeKind, TypesId};
use exact_plan_analysis::{midi, page, transport, viewport};

fn answers(source: &str, field: &str) -> &'static [&'static str] {
    match (source, field) {
        (viewport::SOURCE, "pointer") => &["fine", "coarse", "none"],
        (viewport::SOURCE, "hover") => &["hover", "none"],
        (viewport::SOURCE, "colorGamut") => &["srgb", "p3", "rec2020"],
        (viewport::SOURCE, "update") => &["fast", "slow", "none"],
        (viewport::SOURCE, "prefersContrast") => &["no-preference", "more", "less", "custom"],
        (viewport::SOURCE, "prefersColorScheme") => &["light", "dark"],
        (viewport::SOURCE, "dynamicRange") => &["standard", "high"],
        (viewport::SOURCE, "displayMode") => &[
            "browser",
            "standalone",
            "fullscreen",
            "minimal-ui",
            "window-controls-overlay",
            "picture-in-picture",
            "tabbed",
        ],
        (viewport::SOURCE, "devicePosture") => &["continuous", "folded"],
        (viewport::SOURCE, "gpuTier") => &page::GPU_TIERS,
        (page::SOURCE, "navigationType") => &page::NAVIGATION_TYPES,
        (page::SOURCE, "visibilityState") => &["visible", "hidden"],
        // These providers currently expose only their bake answers here.
        (midi::SOURCE, "state") => &["denied", "granted"],
        (transport::SOURCE, "state") => &["stopped"],
        (transport::SOURCE, "reason" | "clock") => &[""],
        _ => &[],
    }
}

pub(super) fn check(
    plan: &Plan,
    source: &str,
    field: &str,
    ty: TypesId,
    id: &'static str,
) -> Result<(), BakeError> {
    let ty = plan.type_(ty);
    // String enums carry their members in the field table. Plain strings have none.
    if ty.kind != TypeKind::String || ty.fields.len == 0 {
        return Ok(());
    }
    for &answer in answers(source, field) {
        if !ty
            .fields
            .iter()
            .any(|f| plan.str(plan.field(f).name) == answer)
        {
            return Err(BakeError::Lint {
                site: None,
                id,
                message: format!("`{source}().{field}` can return {answer:?}. Include it in the enum or declare the field as `string`."),
            });
        }
    }
    Ok(())
}
