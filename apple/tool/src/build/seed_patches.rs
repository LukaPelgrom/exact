//! Out-of-band W1 fault-seed patches relative to `apple/swift` (LLP 1210.000 D4).
//!
//! Production Swift files stay free of runtime `seeded(...)` / `seed ==` / `var seed`
//! branches. Development and simulator test builds stage patched copies into their
//! build output directory from the single table at `apple/tests/seed_patches.json`.

use crate::Result;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const TABLE_JSON: &str = include_str!("../../../tests/seed_patches.json");

#[derive(Debug, Clone, Deserialize)]
pub struct SeedRegistry {
    pub schema_version: u32,
    pub retired_seeds: Vec<String>,
    pub patches: Vec<SeedPatch>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SeedPatch {
    pub file: String,
    pub seeds: Vec<String>,
    pub infrastructure: bool,
    pub find: String,
    pub replace: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedSelection<'a> {
    /// Apply every registered W1 seed patch plus seed plumbing (for multi-seed simulator suites).
    All,
    /// Apply only the patches belonging to one named W1 seed (plus required seed plumbing).
    Only(&'a str),
}

pub fn registry() -> SeedRegistry {
    serde_json::from_str(TABLE_JSON).expect("valid apple/tests/seed_patches.json")
}

impl SeedRegistry {
    pub fn contains_seed(&self, seed: &str) -> bool {
        self.retired_seeds.iter().any(|s| s == seed)
    }

    pub fn files(&self) -> BTreeSet<&str> {
        self.patches.iter().map(|p| p.file.as_str()).collect()
    }

    pub fn apply_to_source(
        &self,
        file_name: &str,
        source: &str,
        selection: SeedSelection<'_>,
    ) -> Result<String> {
        if let SeedSelection::Only(seed) = selection {
            reject_if!(!self.contains_seed(seed) => "unknown W1 Apple Swift seed {seed:?}");
        }
        let mut out = source.to_owned();
        for patch in self.patches.iter().filter(|patch| {
            patch.file == file_name
                && match selection {
                    SeedSelection::All => true,
                    SeedSelection::Only(seed) => {
                        patch.infrastructure || patch.seeds.iter().any(|s| s == seed)
                    }
                }
        }) {
            let count = out.matches(&patch.find).count();
            reject_if!(count != 1 =>
                "W1 seed patch for {file_name} (seeds {:?}) expected 1 anchor match, found {count}", patch.seeds);
            out = out.replacen(&patch.find, &patch.replace, 1);
        }
        Ok(out)
    }
}

pub fn apply_to_source(
    file_name: &str,
    source: &str,
    selection: SeedSelection<'_>,
) -> Result<String> {
    registry().apply_to_source(file_name, source, selection)
}

pub fn stage_file(source: &Path, out_dir: &Path, selection: SeedSelection<'_>) -> Result<PathBuf> {
    let reg = registry();
    stage_file_with(&reg, source, out_dir, selection)
}

fn stage_file_with(
    reg: &SeedRegistry,
    source: &Path,
    out_dir: &Path,
    selection: SeedSelection<'_>,
) -> Result<PathBuf> {
    let_or_return!(Some(file_name) = source.file_name().and_then(|n| n.to_str()) =>
        Ok(source.to_path_buf()));
    let key = if source
        .parent()
        .is_some_and(|dir| dir.ends_with("apple/tabs"))
    {
        format!("../tabs/{file_name}")
    } else {
        file_name.to_owned()
    };
    return_if!(!reg.patches.iter().any(|p| p.file == key) => Ok(source.to_path_buf()));
    let clean = fs::read_to_string(source)?;
    let patched = reg.apply_to_source(&key, &clean, selection)?;
    return_if!(patched == clean => Ok(source.to_path_buf()));
    fs::create_dir_all(out_dir)?;
    let staged = out_dir.join(file_name);
    fs::write(&staged, patched)?;
    Ok(staged)
}

pub fn stage_sources(
    sources: &mut [PathBuf],
    out_dir: &Path,
    selection: SeedSelection<'_>,
) -> Result<()> {
    let reg = registry();
    for path in sources.iter_mut() {
        if path
            .parent()
            .is_some_and(|dir| dir.ends_with("apple/swift") || dir.ends_with("apple/tabs"))
        {
            *path = stage_file_with(&reg, path, out_dir, selection)?;
        }
    }
    Ok(())
}

pub fn stage_development_sources(
    development: bool,
    sources: &mut [PathBuf],
    out: &Path,
) -> Result<()> {
    return_if!(!development => Ok(()));
    stage_sources(sources, &out.join("seeded_swift"), SeedSelection::All)
}

pub(super) fn emit_release_session_stubs(out: &mut String, emit: bool) {
    return_if!(!emit);
    out.push_str(
        "  @inline(__always) func seeded(_ name: String) -> Bool { false }\n\
         \x20 @inline(__always) var seed: String { \"\" }\n\
         \x20 @inline(__always) var seedOverride: String? { get { nil } set {} }\n",
    );
}

pub(super) fn emit_release_image_stub(out: &mut String, emit: bool) {
    return_if!(!emit);
    out.push_str(
        "  @inline(__always) func configure(source: String, kind: UInt32, fit: UInt32, tint: UIColor?, label: String, loader: ImageLoader, seed: String, initialSize: CGSize? = nil, onNatural: ((CGSize?) -> Void)? = nil) { configure(source: source, kind: kind, fit: fit, tint: tint, label: label, loader: loader, initialSize: initialSize, onNatural: onNatural) }\n",
    );
}

#[cfg(test)]
#[path = "seed_patches_tests.rs"]
mod tests;
