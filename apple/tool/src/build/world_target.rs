//! Shared Apple Metal world archive builder for non-iOS Apple targets (`aarch64-apple-darwin`,
//! `LLP 1252` Slice 3, `P11`).

use crate::{root, Result};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Build and return the `exact_apple_world` staticlib archive for `target` (`aarch64-apple-darwin`
/// on macOS) with optional macOS release DWARF line tables (`LLP 1258.002` D3) and dev-only
/// `--cfg exact_world_snapshot` readback (`LLP 1258.000` D3), reusing `world_audit` and world
/// manifest resolution identically to iOS (`P11`).
pub fn build_target_world_archive_with_options(
    app_dir: &Path,
    target: &str,
    out: &Path,
    debug_info: bool,
    snapshot_capture: bool,
) -> Result<Option<(PathBuf, BTreeMap<String, String>)>> {
    let manifest_path = app_dir.join("app.json");
    return_if!(!manifest_path.is_file() => Ok(None));
    let text = fs::read_to_string(&manifest_path)?;
    let val: serde_json::Value = serde_json::from_str(&text)?;
    let_or_return!(Some(obj) = val.get("worlds").and_then(|w| w.as_object()) => Ok(None));
    let mut worlds = BTreeMap::new();
    for (k, v) in obj {
        if let Some(crate_name) = v.as_str() {
            worlds.insert(k.clone(), crate_name.to_owned());
        }
    }
    return_if!(worlds.is_empty() => Ok(None));
    let archive = super::world::build_archive_with_options(
        &root(),
        app_dir,
        &worlds,
        target,
        out,
        debug_info,
        snapshot_capture,
    )?;
    Ok(Some((archive, worlds)))
}
