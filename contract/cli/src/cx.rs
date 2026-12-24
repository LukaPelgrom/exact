//! Explicit per-compilation runtime context for `contract/cli` (`LLP 1243.003` D1, `P12`).
//!
//! Replaces the former `workspace_policy::ACTIVE_POLICY`, `retained::PROGRAM`, and
//! `sources/overlays::{DESIGN_TEXT, CONTRACT_TEXT}` thread-locals with explicit borrowed state
//! threaded through source loading, resolution, and lowering.

use crate::cache::{FileLoad, SessionCache};
use crate::retained::RetentionState;
use crate::workspace_policy::ActivePolicy;
use contract_syntax::File;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

/// Explicit per-compile context carrying overlays, workspace containment policy,
/// Layer 1 incremental cache, and optional design-server retention state.
#[derive(Default)]
pub(crate) struct CompileCx<'a> {
    pub(crate) contract_overlays: BTreeMap<PathBuf, Arc<str>>,
    pub(crate) design_overlay: Option<(PathBuf, Arc<str>)>,
    pub(crate) policy: Option<ActivePolicy>,
    pub(crate) cache: Option<&'a mut SessionCache>,
    pub(crate) retention: Option<RetentionState>,
    pub(crate) authored_test: bool,
    pub(crate) page_target: Option<String>,
    pub(crate) verification_entry: Option<PathBuf>,
    pub(crate) observed_paths: Option<&'a mut Vec<PathBuf>>,
    pub(crate) diagnostic_sources: Option<BTreeMap<PathBuf, Arc<str>>>,
}

impl<'a> CompileCx<'a> {
    /// Empty context with no overlays, policy, cache, or retention state.
    pub(crate) fn empty() -> Self {
        Self::default()
    }

    /// Look up an overlaid Contract source text by canonical or raw key.
    pub(crate) fn held_contract_text(&self, key: &Path) -> Option<String> {
        self.contract_overlays.get(key).map(|s| s.to_string())
    }

    /// Look up an overlaid Contract source text by path (canonicalizing if needed).
    pub(crate) fn contract_text(&self, path: &Path) -> Option<String> {
        let key = contract_key(path);
        self.held_contract_text(&key)
            .or_else(|| self.held_contract_text(path))
    }

    /// Whether `path` has an active design overlay.
    pub(crate) fn has_design_overlay(&self, path: &Path) -> bool {
        let key = design_key(path);
        self.design_overlay.as_ref().is_some_and(|(p, _)| *p == key)
    }

    /// Look up the overlaid `.forma` design text for `path`.
    pub(crate) fn design_text(&self, path: &Path) -> Option<String> {
        let key = design_key(path);
        let (held, text) = self.design_overlay.as_ref()?;
        (*held == key).then(|| text.to_string())
    }

    /// Update the active design overlay text for `path` during replay.
    pub(crate) fn advance_design_text(&mut self, path: &Path, text: impl Into<Arc<str>>) {
        let key = design_key(path);
        let (_, previous) = self
            .design_overlay
            .as_mut()
            .filter(|(p, _)| *p == key)
            .expect("replay holds the current design text");
        *previous = text.into();
    }

    /// Whether `app` is currently inside a verification-capture design edit.
    pub(crate) fn is_verification_edit(&self, app: &Path) -> bool {
        self.verification_entry.as_deref() == Some(app)
    }

    /// Try to parse `src` through the session's content-addressed Layer 1 cache.
    pub(crate) fn try_parse_cached(
        &mut self,
        load: &mut FileLoad,
        path: &Path,
        src: &str,
        source_id: u32,
    ) -> Option<Result<(File, Arc<contract_syntax::scope::FileRefSummary>), contract_syntax::Partial>>
    {
        let cache = self.cache.as_deref_mut()?;
        Some(cache.parse_unit(load, path, src, source_id))
    }

    /// Intern static data file bytes through the session's Layer 1 cache if present.
    pub(crate) fn intern_cached_data_bytes(
        &mut self,
        canonical_path: &Path,
        bytes: Vec<u8>,
    ) -> Result<Arc<str>, std::string::FromUtf8Error> {
        if let Some(cache) = self.cache.as_deref_mut() {
            cache.intern_data_bytes(&canonical_path.to_path_buf(), bytes)
        } else {
            String::from_utf8(bytes).map(Arc::from)
        }
    }

    /// Returns the active [`WorkspacePolicy`] root, if any.
    pub(crate) fn policy_root(&self) -> Option<&Path> {
        self.policy.as_ref().map(|p| p.root.as_path())
    }
}

pub(crate) fn contract_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            if let Some(key) = missing_file_key(path) {
                return key;
            }
        }
        path.to_path_buf()
    })
}

/// An unsaved file can have a canonical identity when its parent exists.
/// A dangling symlink is still a named filesystem entry.
pub(crate) fn missing_file_key(path: &Path) -> Option<PathBuf> {
    if fs::symlink_metadata(path).err()?.kind() != io::ErrorKind::NotFound {
        return None;
    }
    let name = path.file_name()?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .ok()?;
    parent.is_dir().then(|| parent.join(name))
}

pub(crate) fn design_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| {
        path.parent()
            .zip(path.file_name())
            .and_then(|(dir, name)| dir.canonicalize().ok().map(|dir| dir.join(name)))
            .unwrap_or_else(|| path.to_owned())
    })
}
