//! Check app.ts against this publication's Contract source signatures (LLP 1172.011).
use super::{esm::Inputs, source_names};
use crate::diagnostic::{input_error, refusal, IO};
use exact_diag::{Class, Diagnostic, Id, Range, Severity};
use exact_js_ts_build::{check_collected, Tools};
use std::path::Path;

// Only a release without a pin may use the contributor's tools or skip a check.
fn pinned(_app: &Path) -> Result<Option<Tools>, String> {
    #[cfg(feature = "packed-toolchain")]
    if let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT") {
        use exact_toolchain::{install_core_parts, manifest, Use};
        let root = Path::new(&root);
        let core = manifest(root).map_err(|e| e.to_string())?;
        if core.parts.contains_key("typescript") {
            let parts = install_core_parts(root, &core, Use::WebTypescript, _app)
                .map_err(|e| format!("Cannot install the pinned TypeScript tools. {e}"))?;
            return Tools::resolve_in(&parts["typescript"].directory)
                .map(Some)
                .map_err(|e| e.to_string());
        }
    }
    Ok(None)
}

pub(crate) fn required(app: &Path) -> Result<Tools, String> {
    match pinned(app)? {
        Some(tools) => Ok(tools),
        None => Tools::resolve().map_err(|e| e.to_string()),
    }
}

pub(crate) const SKIPPED: Id = Id {
    name: "web.ts-check-skipped",
    title: "TypeScript signature checks were skipped",
    class: Class::Finding,
    severity: Severity::Warning,
};

pub(crate) fn signatures(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
) -> Result<(String, Vec<String>), String> {
    let declarations = map
        .publication_declarations(plan, true, false)?
        .ok_or("Missing app.ts source declarations")?;
    let plan = declarations.widget_sources.as_ref().unwrap_or(plan);
    Ok((declarations.text, source_names(plan)))
}

pub(crate) fn check(
    app: &Path,
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    inputs: &Inputs,
) -> Result<Option<Diagnostic>, Box<Diagnostic>> {
    let installed =
        pinned(app).map_err(|e| refusal(IO, e, "Restore the pinned TypeScript tools and retry"))?;
    let tools = match installed.map(Ok).unwrap_or_else(Tools::resolve) {
        Ok(tools) => tools,
        Err(error) => {
            return Ok(Some(Diagnostic::new(SKIPPED, format!(
                "TypeScript checking of app.ts and its Contract source signatures was skipped. {error}"
            ))))
        }
    };
    let (text, names) = signatures(plan, map).map_err(input_error("Check the Contract sources"))?;
    check_collected(&tools, inputs, &text, &names).map_err(|error| {
        let mut diagnostic = Diagnostic::new(
            Id {
                name: error.code,
                title: "The app.ts module failed TypeScript checking",
                class: Class::Finding,
                severity: Severity::Error,
            },
            error.message,
        );
        if let Some(at) = error.location {
            let name = at.file.to_string_lossy().replace('\\', "/");
            if let Some(text) = inputs
                .get(&name)
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
            {
                let start = text
                    .split_inclusive('\n')
                    .take(at.line.saturating_sub(1) as usize)
                    .map(str::len)
                    .sum::<usize>()
                    + at.col.saturating_sub(1) as usize;
                diagnostic.range = Some(Range::in_text(name, text, start, start));
            }
        }
        Box::new(diagnostic)
    })?;
    Ok(None)
}
