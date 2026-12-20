use super::Checked;
use crate::control_emission::pick;
use crate::plan::Plan;

pub(crate) fn finite_helper(plan: &Plan) -> &'static str {
    pick(plan.facts.expr_finite.get(), include_str!("finite.js"))
}

pub(crate) const SCRIPT_START: &str = "<script>(()=>{";

pub(crate) fn script(
    plan: &Plan,
    mut script: String,
    has_equality: bool,
    encodes: bool,
    census: &crate::census::Census,
) -> Checked<String> {
    let mut definitions = crate::head::helper(plan, census);
    definitions.push_str(
        &plan
            .facts
            .expr_helpers
            .get()
            .definitions(plan.facts.development, has_equality)?,
    );
    definitions.push_str(crate::routes::encoder(plan, encodes));
    script.insert_str(SCRIPT_START.len(), &definitions);
    Ok(script)
}
