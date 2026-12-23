//! Opt-in pre-scene `AppDelegate` background task host wiring (`LLP 1266.003`).
//!
//! Apps declaring `background_tasks` in `app.json` link `ExactBackgroundAdapter` +
//! `apple/background/BackgroundHost.swift` and get one typed `AppDelegate` launch hook
//! that attaches an app-owned `ExactBackgroundCoordinator`, registers every deduplicated
//! physical iOS `BGTaskScheduler` slot once before scenes connect, reconciles pending
//! slots, and dispatches wakes into the declared bundled JS handler. Plain apps emit
//! nothing and retain zero `BackgroundTasks` or `ExactBackgroundAdapter` symbols (`P9`).

use super::super::Result;
use super::{DeliveryHooks, SwiftHooks};
use exact_apple_stamp::plist::{
    background_tasks_from_manifest, physical_slot_suffix, BackgroundTaskSpec,
};
use exact_plan::TypeKind;
use std::collections::BTreeSet;
use std::fmt::Write;

impl SwiftHooks {
    pub(in crate::build) fn prepare_background(
        &mut self,
        bundle_id: &str,
        manifest: &contract::Manifest,
        plan: &exact_plan::Plan,
        ibex_bytes: Option<&[u8]>,
    ) -> Result<()> {
        self.background_tasks = prepare(
            bundle_id,
            manifest,
            plan,
            ibex_bytes,
            !matches!(self.delivery, DeliveryHooks::None),
        )?;
        Ok(())
    }
}

/// Validate `background_tasks` in `manifest` against `plan`, bundled bytecode (`ibex_bytes`),
/// and delivery state, returning the sorted logical task table.
pub(in crate::build) fn prepare(
    bundle_id: &str,
    manifest: &contract::Manifest,
    plan: &exact_plan::Plan,
    ibex_bytes: Option<&[u8]>,
    has_delivery: bool,
) -> Result<Vec<BackgroundTaskSpec>> {
    let tasks = background_tasks_from_manifest(bundle_id, manifest).map_err(|e| e.to_string())?;
    return_if!(tasks.is_empty() => Ok(tasks));
    reject_if!(has_delivery =>
        "background_tasks cannot be combined with over-the-air delivery; background handlers execute bundled bytecode only");
    let bytes = ibex_bytes.ok_or(
        "background_tasks require bundled app bytecode (`app.ts` exporting each declared handler as a zero-argument Contract app source)",
    )?;
    let app_sources: BTreeSet<&str> = exact_core_plan::app_source_names(plan).collect();
    for task in &tasks {
        reject_if!(!app_sources.contains(task.handler.as_str()) =>
            "background_tasks[{:?}] handler {:?} is not a declared Contract app source; declare a zero-argument app source returning unit, bool, or string",
            task.id, task.handler);
        let source = plan
            .sources
            .iter()
            .find(|s| plan.str(s.name) == task.handler)
            .expect("app_source_names yields only plan.sources entries");
        reject_if!(source.params.len != 0 =>
            "background_tasks[{:?}] handler {:?} takes {} parameter(s); background handlers must take 0 parameters",
            task.id, task.handler, source.params.len);
        let kind = plan.type_(source.ty).kind;
        reject_if!(!matches!(kind, TypeKind::Unit | TypeKind::Bool | TypeKind::String) =>
            "background_tasks[{:?}] handler {:?} returns {kind:?}; background handlers must return unit, bool, or string",
            task.id, task.handler);
    }
    let handler_names: BTreeSet<&str> = tasks.iter().map(|t| t.handler.as_str()).collect();
    let other_sources: Vec<String> = app_sources
        .iter()
        .filter(|name| !handler_names.contains(*name))
        .map(|name| (*name).to_owned())
        .collect();
    exact_js_ibex::IbexAppCarrier::verify_partition(plan, bytes, &other_sources).map_err(|e| {
        format!("background_tasks bundled `app.ibc` failed export verification: {e}")
    })?;
    Ok(tasks)
}

/// Format the Swift tuple entries for `exactDeclaredBackgroundTasks`.
pub(super) fn format_task_entries(tasks: &[BackgroundTaskSpec]) -> String {
    tasks
        .iter()
        .map(|t| {
            let suffix =
                physical_slot_suffix(t.processing, t.requires_network, t.requires_external_power);
            format!(
                "(id: {:?}, handler: {:?}, slotSuffix: {:?}, processing: {}, requiresNetwork: {}, requiresExternalPower: {})",
                t.id, t.handler, suffix, t.processing, t.requires_network, t.requires_external_power
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Emit an opt-in `AppDelegate` `didFinishLaunchingWithOptions` extension attaching the
/// app-owned `ExactBackgroundCoordinator`, registering every installed physical slot via
/// `BGTaskScheduler.shared.register`, and wiring bundled JS handler dispatch.
/// Emits nothing when `tasks` is empty (`P9`).
pub(super) fn emit_hooks(out: &mut String, tasks: &[BackgroundTaskSpec], app_modules: bool) {
    return_if!(tasks.is_empty());
    let task_entries = format_task_entries(tasks);
    let (params, invoke_args, body) = if app_modules {
        (
            "  _ handlerName: String,\n  _ context: ExactBackgroundWakeContext\n",
            "name, context in exactInvokeBundledBackgroundHandler(name, context)",
            "  return exactInvokeBackgroundHandlerWithModules(handlerName, context, plan: plan, ibc: ibc)\n",
        )
    } else {
        (
            "  _ handlerName: String\n",
            "name, _ in exactInvokeBundledBackgroundHandler(name)",
            "  return exactRunBundledCarrier(handlerName, plan: plan, ibc: ibc, invoke: exact_ibex_carrier_call)\n",
        )
    };
    let _ = write!(
        out,
        "import BackgroundTasks\n\
         import ExactBackgroundAdapter\n\
         let exactDeclaredBackgroundTasks: [(id: String, handler: String, slotSuffix: String, processing: Bool, requiresNetwork: Bool, requiresExternalPower: Bool)] = [{task_entries}]\n\
         private func exactInvokeBundledBackgroundHandler(\n\
         {params}\
         ) -> ExactBackgroundHandlerOutcome {{\n\
         \x20 guard let plan = try? loadBundledPlan(),\n\
         \x20   let ibcURL = Bundle.main.url(forResource: \"app\", withExtension: \"ibc\"),\n\
         \x20   let ibc = try? Data(contentsOf: ibcURL)\n\
         \x20 else {{ return .retry }}\n\
         {body}\
         }}\n\
         extension AppDelegate {{\n\
         \x20 func application(\n\
         \x20   _ application: UIApplication,\n\
         \x20   didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil\n\
         \x20 ) -> Bool {{\n\
         \x20   _ = exactStartBackgroundHost(\n\
         \x20     self,\n\
         \x20     tasks: exactDeclaredBackgroundTasks,\n\
         \x20     invokeHandler: {{ {invoke_args} }}\n\
         \x20   )\n\
         \x20   return true\n\
         \x20 }}\n\
         }}\n"
    );
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod tests;
