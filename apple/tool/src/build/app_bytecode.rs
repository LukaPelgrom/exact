use contract::SourceMap;
use exact_diag::{Applicability, Diagnostic, Fix, Range};
use exact_js_ts_build::{calls, PublicEnv};
use exact_plan::Plan;
use std::{fs, path::Path};

/// Refuse unbound app calls and loose sidecars on collection builds.
pub(super) fn admit_origin(plan: &Plan, map: &SourceMap) -> super::Result<()> {
    let refusal = |reason: String, remedy: &str, range: Option<Range>| {
        let mut finding =
            Diagnostic::new(crate::failure::CHECK_FAILED, format!("{reason} {remedy}"))
                .lost("No Apple app was built.")
                .fix(Fix::command(
                    remedy,
                    Applicability::None,
                    ["exact", "check", "ios"],
                ));
        finding.range = range.or_else(|| super::origin::collection_declaration_range(map));
        finding
    };
    let mut findings = Vec::new();
    for name in exact_core_plan::app_source_names(plan) {
        let range = map.collection_call(name).map(|(file, text, range)| {
            Range::in_text(file.to_string_lossy(), text, range.start, range.end)
        });
        findings.push(refusal(
            format!("The app source `{name}` needs `app.ibc`."),
            &format!("For an iOS account collection, export `{name}` from `app.ts` beside `app.contract`. For a local collection, remove the call."),
            range,
        ));
    }
    if map.compiled_app_root().join("app.ibc").is_file() {
        findings.push(refusal(
            "An iOS collection cannot use a loose `app.ibc`.".into(),
            "Remove `app.ibc` or build without an origin collection.",
            None,
        ));
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(super::Failure::Findings(findings))
    }
}

/// Select one byte stream for both the delivery manifest and the installed carrier.
pub(super) fn resolve(
    dir: &Path,
    plan: &Plan,
    map: &SourceMap,
    development: bool,
    resident: bool,
) -> Result<Option<Vec<u8>>, String> {
    let sidecar = dir.join("app.ibc");
    let sources = exact_core_plan::app_sources(plan);
    let authored = !resident && dir.join("app.ts").is_file();
    if authored && !sources.is_empty() {
        let declarations = map
            .publication_declarations(plan, true, false)?
            .ok_or("missing TypeScript declarations for app.ts")?;
        let expected =
            exact_core_plan::app_sources(declarations.widget_sources.as_ref().unwrap_or(plan));
        let env = PublicEnv::for_app(map.app_settings()?, map.api_bases().keys().cloned());
        let actor = map.admitted_manifest().and_then(|(m, _)| m.data_actor());
        return calls::compile_app(
            dir,
            &declarations.text,
            &expected,
            !development,
            &env,
            actor,
        )
        .map(Some);
    }
    if !authored && sidecar.is_file() {
        return fs::read(&sidecar)
            .map(Some)
            .map_err(|e| format!("read {}: {e}", sidecar.display()));
    }
    if !sources.is_empty() && !(development && resident) {
        let flavor = if development {
            "standalone development"
        } else {
            "release"
        };
        return Err(format!("iOS {flavor} cannot answer app-source calls from {}. Supply app.ts or precompiled app.ibc beside app.contract.", sources.join(", ")));
    }
    Ok(None)
}

#[cfg(test)]
#[path = "app_bytecode_tests.rs"]
mod tests;
