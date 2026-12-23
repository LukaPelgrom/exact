//! App-owned Swift launch parts, in manifest order (LLP 1252).
use exact_apple_tool::reject_if;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn validate(names: &[String]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    let valid = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    for name in names {
        reject_if!(!name.starts_with(|c: char| c.is_ascii_lowercase())
            || !name.bytes().all(valid) || !seen.insert(name) =>
            "launch must list distinct module names matching [a-z][a-z0-9]*");
    }
    Ok(())
}

pub(crate) fn sources(app: &Path, names: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut sources = Vec::new();
    for name in names {
        let relative = format!("modules/{name}/apple/launch");
        let mut dir = app.to_owned();
        for component in relative.split('/') {
            dir.push(component);
            reject_if!(!dir.symlink_metadata().is_ok_and(|m| m.is_dir()) =>
                "launch requires an app directory at {relative} with Swift sources");
        }
        let start = sources.len();
        for entry in fs::read_dir(&dir).map_err(|e| format!("read {relative}: {e}"))? {
            let entry = entry.map_err(|e| format!("read {relative}: {e}"))?;
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "swift") {
                reject_if!(!entry.file_type().is_ok_and(|kind| kind.is_file())
                    || path.to_str().is_none() =>
                    "launch requires regular Swift files with UTF-8 paths in {relative}");
                sources.push(path);
            }
        }
        reject_if!(sources.len() == start =>
            "launch requires Swift sources in {relative}/*.swift");
        sources[start..].sort();
    }
    Ok(sources)
}

pub(crate) fn emit(names: &[String], swift: &mut String) {
    const STUB: &str = r#"
struct MacLaunchParts {
  @inline(__always) func start() -> Bool { true }
  @inline(__always) func stop() {}
}
"#;
    if names.is_empty() {
        return swift.push_str(STUB);
    }
    swift.push_str(include_str!("../swift/Launch.swift"));
    swift.push_str("\nprivate let macLaunchParts: [ExactLaunchPart.Type] = [\n");
    for name in names {
        let mut ty = name.clone();
        ty[..1].make_ascii_uppercase();
        swift.push_str(&format!("  {ty}Launch.self,\n"));
    }
    swift.push_str("]\n");
}
