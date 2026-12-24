//! Standalone products link the selected source into a private development archive.
use super::{app_bytecode, BuildAction, Failure, Options};
use exact_apple_stamp::SdkTarget;
use exact_op::{Outcome, Request};
use serde_json::json;

pub fn check(plan: &exact_plan::Plan, map: &contract::SourceMap) -> Result<(), String> {
    app_bytecode::resolve(map.compiled_app_root(), plan, map, true, false).map(drop)
}

pub fn link(request: &Request) -> super::Result<Outcome> {
    let (sdk, mut outcome) =
        exact_apple_stamp::classify::standalone_plan(request).map_err(Failure::check)?;
    return_if!(request.flag("plan") => Ok(outcome));
    let simulator = sdk == SdkTarget::Simulator;
    let out = request
        .string("out")
        .map(|p| request.cwd.join(p))
        .unwrap_or_else(|| request.cwd.join(".exact/build/ios").join(sdk.as_str()));
    let options = Options::development(simulator);
    let product = options.link_standalone(
        "actor",
        &request.cwd.join("app.contract"),
        BuildAction::LinkPath {
            core: true,
            out: Some(&out),
        },
    )?;
    if !simulator {
        super::publication::signing_artifacts(&mut outcome, &product)?;
    }
    outcome.result["bundle"] = json!(product.bundle);
    outcome.result["signed"] = json!(simulator);
    outcome.text = format!("Linked {}", product.bundle.display());
    Ok(outcome)
}
