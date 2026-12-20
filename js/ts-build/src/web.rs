//! Trusted browser sources use the same staged inputs for TypeScript and esbuild.
use crate::{
    bundle_error, check, snapshot, BuildError, BuildMode, BuildRequest, Tools,
    TARGET_ECMASCRIPT_EDITION,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn check_snapshot(
    tools: &Tools,
    req: &BuildRequest<'_>,
    snapshot: &mut snapshot::Snapshot,
    roots: Option<&snapshot::PackageRoots>,
) -> Result<PathBuf, BuildError> {
    snapshot.work.allow_ts_extensions = true;
    let stage = snapshot.path().canonicalize()?;
    let source = fs::read_to_string(snapshot::input(&stage, req.entry_file)?)?;
    fs::write(stage.join("app.contract.d.ts"), req.contract_dts)?;
    check::types(
        tools.checker(),
        &stage,
        req,
        &source,
        &|c| c.output(),
        roots,
        &snapshot.work,
    )?;
    Ok(stage)
}

type Files = BTreeMap<String, Vec<u8>>;

/// One checked bundle per development session. One-off builds pass no cache.
#[derive(Default)]
pub struct AppBundleCache {
    last: Option<Box<(BundleKey, Files)>>,
    builds: usize,
}

impl AppBundleCache {
    pub fn builds(&self) -> usize {
        self.builds
    }
}

#[derive(PartialEq)]
struct BundleKey {
    app: PathBuf,
    app_id: String,
    tools: Tools,
    sources: BTreeMap<PathBuf, [u8; 32]>,
    settings: BTreeMap<String, Option<String>>,
    contract_reads: BTreeMap<String, String>,
    types: String,
    exports: Vec<String>,
    pick_files: bool,
    save_file: bool,
}

// A save can race staging. Hash the private copies that both tools will read.
fn staged_sources(root: &Path) -> std::io::Result<BTreeMap<PathBuf, [u8; 32]>> {
    let mut sources = BTreeMap::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            let path = dir.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                pending.push(path);
            } else {
                let mut digest = Sha256::new();
                std::io::copy(&mut fs::File::open(entry.path())?, &mut digest)?;
                sources.insert(path, digest.finalize().into());
            }
        }
    }
    Ok(sources)
}

/// Bundle the source methods the web host calls, with a separate chunk for lazy imports.
pub fn bundle_app_sources(
    app: &Path,
    app_id: &str,
    settings: &BTreeMap<String, Option<String>>,
    contract_reads: &BTreeMap<String, String>,
    contract_dts: &str,
    expected_sources: &[String],
    pick_files: bool,
    save_file: bool,
    cache: Option<&mut AppBundleCache>,
    mut observe: impl FnMut(&Path),
) -> Result<Files, BuildError> {
    let tools = Tools::resolve()?;
    let mut types = contract_dts.to_owned();
    crate::define::declare_settings(&mut types, settings);
    types.push_str(include_str!("web-storage.d.ts"));
    let req = BuildRequest {
        app_dir: app,
        entry_file: "app.ts",
        contract_dts: &types,
        expected_sources,
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let mut probes = BTreeSet::new();
    let mut roots = snapshot::PackageRoots::default();
    let staged = snapshot::stage(
        app,
        req.entry_file,
        None,
        Some(&mut roots),
        Some(&mut probes),
    );
    for path in probes {
        observe(&path);
    }
    let mut snapshot = staged?;
    let pending = if let Some(cache) = cache {
        let key = BundleKey {
            app: app.to_owned(),
            app_id: app_id.to_owned(),
            tools: tools.clone(),
            sources: staged_sources(snapshot.path())?,
            settings: settings.clone(),
            contract_reads: contract_reads.clone(),
            types: types.clone(),
            exports: expected_sources.to_vec(),
            pick_files,
            save_file,
        };
        if let Some((previous, files)) = cache.last.as_deref() {
            if *previous == key {
                return Ok(files.clone());
            }
        }
        Some((cache, key))
    } else {
        None
    };
    crate::define::check_settings(settings, &snapshot.work.env_reads, |key| {
        contract_reads.contains_key(key)
    })?;
    let stage = check_snapshot(&tools, &req, &mut snapshot, Some(&roots))?;
    if crate::local::enabled(&stage) {
        return Err(bundle_error(
            "Use the plain app.ts path for local package calls",
        ));
    }
    // An entry point retains all its exports. Re-export just the selected methods.
    let exports = expected_sources
        .iter()
        .map(String::as_str)
        .chain(pick_files.then_some("pickFiles"))
        .chain(save_file.then_some("saveFile"))
        .map(|key| serde_json::json!(key).to_string())
        .collect::<Vec<_>>()
        .join(",");
    fs::write(
        stage.join("__exact_entry.mjs"),
        format!("export {{ {exports} }} from './app.ts'"),
    )?;
    let mut bundler = Command::new(tools.bundler());
    if snapshot.work.storage {
        if app_id.is_empty() {
            return Err(bundle_error("Set app.id before using import.meta.storage"));
        }
        let database = serde_json::json!(format!("exact:app-files:{app_id}")).to_string();
        let source = include_str!("web-storage.mjs").replace("__EXACT_DATABASE_NAME__", &database);
        fs::write(stage.join("__exact_storage.mjs"), source)?;
        bundler.arg("--inject:./__exact_storage.mjs");
    }
    let out = bundler
        .current_dir(&stage)
        .args([
            "./__exact_entry.mjs",
            "--bundle",
            "--splitting",
            "--format=esm",
            "--minify",
            "--platform=browser",
            "--tsconfig-raw={}",
            "--entry-names=index",
            "--chunk-names=chunk-[hash]",
            "--out-extension:.js=.mjs",
            "--log-level=error",
            "--metafile=meta.json",
            "--outdir=__exact_web",
        ])
        .args(crate::define::setting_args(settings))
        .arg(format!("--target={TARGET_ECMASCRIPT_EDITION}"))
        .env_remove("NODE_PATH")
        .output()?;
    if !out.status.success() {
        return Err(bundle_error(String::from_utf8_lossy(&out.stderr).trim()));
    }
    let meta = crate::checked_metafile(&stage)?;
    let mut files = BTreeMap::new();
    for path in meta.outputs.keys() {
        let name = path
            .strip_prefix("__exact_web/")
            .filter(|s| s.ends_with(".mjs"))
            .ok_or_else(|| bundle_error(format!("Unexpected web output {path}")))?;
        files.insert(name.to_owned(), fs::read(snapshot::input(&stage, path)?)?);
    }
    if let Some((cache, key)) = pending {
        cache.last = Some(Box::new((key, files.clone())));
        cache.builds += 1;
    }
    Ok(files)
}
