#[path = "world_audit.rs"]
mod world_audit;
use super::*;
use exact_diag::{ids, Diagnostic, Range};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::Command;
use world_audit::WorldRendererPolicy;

pub(super) fn header() -> &'static str {
    include_str!("../../../world/include/exact_world.h")
}

fn contact_range(app_dir: &Path, index: usize) -> Option<Range> {
    use serde_json::value::RawValue;
    let file = if app_dir.join(".shells/app.json").is_file()
        && !contract::Manifest::generated_stale(app_dir)
    {
        ".shells/app.json"
    } else {
        "app.json"
    };
    let text = std::fs::read_to_string(app_dir.join(file)).ok()?;
    let root: BTreeMap<String, &RawValue> = serde_json::from_str(&text).ok()?;
    let apple: BTreeMap<String, &RawValue> = serde_json::from_str(root.get("apple")?.get()).ok()?;
    let names: Vec<&RawValue> = serde_json::from_str(apple.get("twoFingerWorlds")?.get()).ok()?;
    let span = text.substr_range(names.get(index)?.get())?;
    Some(Range::in_text(file, &text, span.start, span.end))
}

fn contact_finding(app_dir: &Path, (index, message): (usize, String)) -> Diagnostic {
    let mut finding = Diagnostic::new(ids::CHECK_FINDING, message).actual("apple.twoFingerWorlds");
    finding.range = contact_range(app_dir, index);
    finding
}

/// Resolve the world packages and the subset that receive two contacts on iOS.
pub fn check_worlds(
    app_dir: &Path,
    manifest: &serde_json::Value,
) -> std::result::Result<(BTreeMap<String, String>, Vec<String>), Diagnostic> {
    let worlds = worlds(manifest)
        .map_err(|why| Diagnostic::new(ids::CHECK_FINDING, why.to_string()).actual("worlds"))?;
    let contacts =
        contact_surfaces(manifest, &worlds).map_err(|error| contact_finding(app_dir, error))?;
    Ok((worlds, contacts))
}

fn contact_surfaces(
    manifest: &serde_json::Value,
    worlds: &BTreeMap<String, String>,
) -> std::result::Result<Vec<String>, (usize, String)> {
    let_or_return!(Some(value) = manifest.pointer("/apple/twoFingerWorlds") => Ok(vec![]));
    let names = value.as_array().ok_or_else(|| {
        (
            0,
            "apple.twoFingerWorlds requires an array of world surface names".into(),
        )
    })?;
    let mut surfaces = BTreeSet::new();
    for (index, name) in names.iter().enumerate() {
        let Some(surface) = name.as_str().filter(|name| worlds.contains_key(*name)) else {
            return Err((
                index,
                format!("Declare {name} in worlds or remove it from apple.twoFingerWorlds."),
            ));
        };
        reject_if!(!surfaces.insert(surface.to_owned()) => (
            index,
            format!("Declare {name} only once in apple.twoFingerWorlds."),
        ));
    }
    Ok(surfaces.into_iter().collect())
}

fn contact_header() -> &'static str {
    include_str!("../../../world/include/exact_world_contacts.h")
}

pub(super) fn attach(
    root: &Path,
    worlds: &BTreeMap<String, String>,
    captured: bool,
    two_contacts: bool,
    bridge: &mut String,
    sources: &mut Vec<PathBuf>,
) {
    return_if!(worlds.is_empty());
    *bridge += header();
    if !captured {
        *bridge += "bool exact_session_set_surface_record(void *, const uint8_t *, size_t, const uint8_t *, size_t);\n     bool exact_session_take_surface_message(void *, const uint8_t **, size_t *, const uint8_t **, size_t *);\n";
    }
    if two_contacts {
        *bridge += contact_header();
        sources.push(root.join("apple/world/swift/TwoContactWorldView.swift"));
    }
    for name in ["WorldView", "WorldAudio", "WorldGamepads"] {
        sources.push(root.join(format!("apple/world/swift/{name}.swift")));
    }
}

pub(super) fn link_if_selected(
    root: &Path,
    app_dir: &Path,
    worlds: &BTreeMap<String, String>,
    simulator: bool,
    out: &Path,
    args: &mut Vec<String>,
) -> Result<()> {
    return_if!(worlds.is_empty() => Ok(()));
    let rust_target = catalogue::target(simulator);
    let world_archive =
        build_archive_with_options(root, app_dir, worlds, rust_target, out, false, false)?;
    args.push(world_archive.display().to_string());
    args.extend(swift_args(
        "-framework",
        [
            "Metal",
            "MetalPerformanceShaders",
            "GameController",
            "AVFoundation",
            "CoreText",
            "CoreGraphics",
            "CoreFoundation",
        ],
    ));
    Ok(())
}

/// Scene nodes can be repeated or renumbered. Each keeps its canvas declaration's site.
pub fn world_surface_selector(plan: &exact_plan::Plan, default: &str) -> String {
    let mut out = String::from(
        "func worldSurface(_ row: ExactSceneSite?) -> String? {\n  switch row?.site {\n",
    );
    for (site, node) in plan.nodes.iter().enumerate() {
        if node.node_type != exact_schema::NodeType::Canvas as u8 {
            continue;
        }
        let name = node
            .surface
            .map_or(default, |id| plan.str(plan.surface(id).name));
        let _ = writeln!(out, "  case {site}: return {name:?}");
    }
    out.push_str("  default: return nil\n  }\n}\n");
    out
}

pub(super) fn emit_view_hooks(out: &mut String, selection: &super::swift_hooks::SwiftHooks) {
    let canvas_type = if !selection.contact_surfaces.is_empty() {
        "TwoContactWorldView.self"
    } else if selection.worlds {
        "WorldView.self"
    } else if selection.canvas {
        "SceneCanvas.self"
    } else {
        "nil"
    };
    let _ = writeln!(
        out,
        "  @inline(__always) func canvasViewType() -> UIView.Type? {{ {canvas_type} }}"
    );
    emit_swift_hooks(
        out,
        selection.worlds,
        &selection.world_selector,
        &selection.contact_surfaces,
    );
}

/// Generated `Links.swift` methods connecting `WorldView` to `SessionView` (P9: zero cost when unused).
pub(super) fn emit_swift_hooks(
    out: &mut String,
    worlds: bool,
    selector: &str,
    contacts: &[String],
) {
    if !worlds {
        out.push_str("  @inline(__always) func worldFace(_ id: UInt32) {}\n");
        out.push_str("  @inline(__always) func drainWorldCommands() {}\n");
        return;
    }
    out.push_str(selector);
    out.push_str(
        r#"  func worldFace(_ id: UInt32) {
    guard let world = views[id] as? WorldView else { return }
    if world.onRecord == nil {
      guard let surface = worldSurface(snapshot?.row(id, .site)) else {
        NSLog("Exact world refusal: missing canvas surface for node %u", id)
        return
      }
      world.surfaceName = surface
"#,
    );
    if !contacts.is_empty() {
        out.push_str("      (world as? TwoContactWorldView)?.twoContactInput = [");
        for (i, name) in contacts.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let _ = write!(
                out,
                "String(decoding: {:?}, as: UTF8.self)",
                name.as_bytes()
            );
        }
        out.push_str("].contains(surface)\n");
    }
    out.push_str(
        r#"
      world.onRecord = { [weak self] json in
        guard let self, let s = self.session else { return }
        let nb = Array(surface.utf8), jb = Array(json.utf8)
        let ok = nb.withUnsafeBufferPointer { np in
          jb.withUnsafeBufferPointer { jp in
            exact_session_set_surface_record(s, np.baseAddress, np.count, jp.baseAddress, jp.count)
          }
        }
        if ok { self.take() }
      }
      world.onRefusal = { reason in NSLog("Exact world refusal: %@", reason) }
    }
    if world.window != nil { world.mountIfNeeded() }
  }
  func drainWorldCommands() {
    guard let s = session else { return }
    while true {
      var tPtr: UnsafePointer<UInt8>?
      var mPtr: UnsafePointer<UInt8>?
      var tLen = 0, mLen = 0
      if !exact_session_take_surface_message(s, &tPtr, &tLen, &mPtr, &mLen) { break }
      guard let tPtr, let mPtr else { continue }
      let target = String(decoding: UnsafeBufferPointer(start: tPtr, count: tLen), as: UTF8.self)
      let text = String(decoding: UnsafeBufferPointer(start: mPtr, count: mLen), as: UTF8.self)
      for view in views.values {
        if let world = view as? WorldView, world.surfaceName == target {
          _ = world.postMessage(text)
        }
      }
    }
  }
"#,
    );
}

/// The function each package a `worlds` row names exports: an
/// `exact_apple_world::WorldMake`, which builds the world for its surface.
pub(super) const ENTRY: &str = "apple_world";

const TABLE_PACKAGE: &str = "exact-apple-world-table";

/// A package name as the crate name Rust code calls it by.
fn crate_name(package: &str) -> Option<String> {
    let name = package.replace('-', "_");
    let mut chars = name.chars();
    let starts = chars.next()?;
    (starts.is_ascii_alphabetic() || starts == '_')
        .then_some(())
        .filter(|()| chars.all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(|()| name)
}

/// The world table's source: one row a `worlds` entry, its surface and the
/// named package's [`ENTRY`], which `exact_apple_world::world_table!` makes
/// into the archive's `exact_world_mount`.
fn table_source(worlds: &BTreeMap<String, String>) -> Result<String> {
    table_source_with_shaders(worlds, &BTreeMap::new(), &BTreeMap::new())
}

fn table_source_with_shaders(
    worlds: &BTreeMap<String, String>,
    shaders: &BTreeMap<String, String>,
    assets: &BTreeMap<String, String>,
) -> Result<String> {
    let mut out = String::with_capacity(128 + worlds.len() * 96);
    out.push_str("//! The app's world table, written by the Apple build from its `worlds`.\nexact_apple_world::world_table! {\n");
    for (surface, package) in worlds {
        let krate = crate_name(package).ok_or_else(|| {
            format!("worlds.{surface} names {package}, which is no Rust package name; fix: name the world's Cargo package")
        })?;
        write!(out, "    {surface:?} => {krate}::{ENTRY}").unwrap();
        if let Some(shader) = shaders.get(surface) {
            write!(out, " => include_bytes!({shader:?})").unwrap();
            if let Some(asset) = assets.get(surface) {
                write!(out, " => include_bytes!({asset:?})").unwrap();
            }
        }
        out.push_str(",\n");
    }
    out.push_str("}\n");
    Ok(out)
}

/// Phase 1 (LLP 1225.002 D1/D2, LLP 1226.001 D3): bakes and verifies optional
/// multi-family asset bundles (`assets = true`) and Metal shader bundles for
/// every declared world whose policy is `WorldRendererPolicy::Baked`.
fn bake_and_verify_world_shaders(
    root: &Path,
    worlds: &BTreeMap<String, String>,
    world_dirs: &BTreeMap<String, PathBuf>,
    target: &str,
    crate_dir: &Path,
) -> Result<(
    BTreeMap<String, String>,
    BTreeMap<String, String>,
    Vec<Vec<u8>>,
)> {
    let bake_target = world_audit::bake_target_name(target)?;
    let mut baked = BTreeMap::new();
    let mut baked_assets = BTreeMap::new();
    let mut bundles = Vec::new();
    let game_manifest = root.join("game/Cargo.toml");

    for (index, (surface, package)) in worlds.iter().enumerate() {
        let dir = world_dirs.get(surface).ok_or_else(|| {
            format!("missing resolved directory for world {package} (surface {surface:?})")
        })?;
        match world_audit::resolve_renderer_policy(dir, package)? {
            WorldRendererPolicy::None => continue,
            WorldRendererPolicy::Baked => {}
        }

        let file = world_audit::shader_bundle_filename(index);
        let dest = crate_dir.join(&file);
        let meta = crate_dir.join(format!("world-{index}.meta.json"));
        let manifest_for_bake = if dir.starts_with(root.join("game")) {
            game_manifest.clone()
        } else {
            dir.join("Cargo.toml")
        };
        let bake_command = |mode: &str| {
            let mut cmd = Command::new("cargo");
            cmd.args(["run", "--locked", "--manifest-path"])
                .arg(&manifest_for_bake)
                .args(["-p", package, "--example", "bake_shaders", "--", mode])
                .env_remove("CARGO_ENCODED_RUSTFLAGS");
            cmd
        };
        let run = |cmd: &mut Command| -> Result<bool> {
            cmd.status()
                .map(|status| status.success())
                .map_err(|e| format!("failed to run {cmd:?}: {e}").into())
        };

        let mut bake = bake_command("--contract");
        bake.arg(bake_target).arg(&dest).arg("--meta").arg(&meta);
        let mut verify = bake_command("--verify");
        verify.arg(bake_target).arg(&dest);

        if world_audit::world_requires_assets(dir, package)? {
            let asset_file = world_audit::asset_bundle_filename(index);
            let path = crate_dir.join(&asset_file);
            reject_if!(!run(bake_command("--bake-assets").arg(&path))? =>
                "baking multi-family assets for {package} failed");
            let bytes = fs::read(&path)
                .map_err(|e| format!("cannot read asset bundle {}: {e}", path.display()))?;
            world_audit::verify_asset_bundle_magic(&bytes, package, &path)?;
            bundles.push(bytes);
            baked_assets.insert(surface.clone(), asset_file);
            for cmd in [&mut bake, &mut verify] {
                cmd.arg("--assets").arg(&path);
            }
        }

        reject_if!(!run(&mut bake)? => "baking Metal shaders for {package} ({bake_target}) failed");
        world_audit::require_verifier_success(run(&mut verify)?, package, bake_target, &dest)?;

        let bytes = fs::read(&dest)
            .map_err(|e| format!("cannot read verified shader bundle {}: {e}", dest.display()))?;
        bundles.push(bytes);
        baked.insert(surface.clone(), file);
    }
    Ok((baked, baked_assets, bundles))
}

/// A path dependency's directory, read from a Cargo manifest's table, with a
/// relative path taken from `base`.
fn path_of(entry: &toml::Value, base: &Path) -> Option<PathBuf> {
    let path = Path::new(entry.get("path")?.as_str()?);
    Some(base.join(path))
}

fn dependency(table: &toml::Value, base: &Path, name: &str) -> Option<PathBuf> {
    path_of(table.get("dependencies")?.get(name)?, base)
}

fn package_name(manifest: &toml::Value) -> Option<&str> {
    manifest.get("package")?.get("name")?.as_str()
}

/// Writes the crate an app's world archive is built from under `out`: the
/// world table, linking `exact-apple-world` and the packages the app's
/// `worlds` names and nothing else (A8). Each package is found among the
/// app's own path dependencies, whose `[patch]` tables the crate keeps; one
/// the app does not list is refused by name. Answers the crate's manifest.
#[cfg(test)]
pub(super) fn table_crate(
    root: &Path,
    app_dir: &Path,
    worlds: &BTreeMap<String, String>,
    out: &Path,
) -> Result<PathBuf> {
    table_crate_with_dirs(root, app_dir, worlds, out).map(|(manifest, _)| manifest)
}

fn table_crate_with_dirs(
    root: &Path,
    app_dir: &Path,
    worlds: &BTreeMap<String, String>,
    out: &Path,
) -> Result<(PathBuf, BTreeMap<String, PathBuf>)> {
    let app_manifest = app_dir.join("Cargo.toml");
    let app: toml::Value = if app_manifest.is_file() {
        let text = fs::read_to_string(&app_manifest)
            .map_err(|e| format!("cannot read {}: {e}", app_manifest.display()))?;
        toml::from_str(&text)
            .map_err(|e| format!("cannot parse {}: {e}", app_manifest.display()))?
    } else {
        toml::Value::Table(toml::map::Map::new())
    };
    let game_dir = root.join("game");
    let game_ws: toml::Value = fs::read_to_string(game_dir.join("Cargo.toml"))
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_else(|| toml::Value::Table(toml::map::Map::new()));
    let mut world_dirs = BTreeMap::new();
    // Cargo distinguishes paths through a game's engine link from the real
    // checkout. Keep the game's spelling only when it names this SDK's crate.
    let sdk_world = root.join("apple/world");
    let targets = app.get("target").and_then(toml::Value::as_table);
    let own = package_name(&app);
    let linked = worlds.values().any(|name| Some(name.as_str()) == own);
    let host = std::iter::once(&app)
        .chain(targets.into_iter().flat_map(|t| t.values()))
        .filter(|_| linked)
        .filter_map(|t| dependency(t, app_dir, "exact-apple-world"))
        .find(|path| matches!((path.canonicalize(), sdk_world.canonicalize()), (Ok(a), Ok(b)) if a == b))
        .unwrap_or(sdk_world);
    let mut dependencies = toml::toml! {
        [exact-apple-world]
        path = (host.display().to_string())
    };
    let game_member_dir = |package: &str| -> Option<PathBuf> {
        let members = game_ws.get("workspace")?.get("members")?.as_array()?;
        for rel in members.iter().filter_map(|v| v.as_str()) {
            let candidate = game_dir.join(rel);
            let text = fs::read_to_string(candidate.join("Cargo.toml")).ok()?;
            let doc: toml::Value = toml::from_str(&text).ok()?;
            return_if!(package_name(&doc) == Some(package) => Some(candidate));
        }
        None
    };
    for (surface, package) in worlds {
        reject_if!(package == TABLE_PACKAGE || package == "exact-apple-world" =>
            "worlds.{surface} names {package}, which is reserved for the generated world table; fix: name the world's own Cargo package");
        let dir = if own == Some(package.as_str()) {
            app_dir.to_path_buf()
        } else {
            dependency(&app, app_dir, package)
                .or_else(|| dependency(game_ws.get("workspace")?, &game_dir, package))
                .or_else(|| game_member_dir(package))
                .ok_or_else(|| {
                    format!(
                        "worlds.{surface} names {package}, which neither {} nor game/Cargo.toml lists as a path dependency; fix: add {package} with its path to the app's [dependencies] or game/Cargo.toml",
                        app_manifest.display()
                    )
                })?
        };
        world_dirs.insert(surface.clone(), dir.clone());
        let mut dep = toml::map::Map::new();
        dep.insert("path".into(), dir.display().to_string().into());
        dep.insert("default-features".into(), toml::Value::Boolean(false));
        dependencies.insert(package.clone(), toml::Value::Table(dep));
    }
    let mut patches = toml::map::Map::new();
    for (registry, table) in app
        .get("patch")
        .and_then(|p| p.as_table())
        .into_iter()
        .flatten()
    {
        let mut rebased = toml::map::Map::new();
        for (name, patch) in table.as_table().into_iter().flatten() {
            let mut patch = patch.clone();
            if let (Some(dir), Some(fields)) = (path_of(&patch, app_dir), patch.as_table_mut()) {
                fields.insert("path".into(), dir.display().to_string().into());
            }
            rebased.insert(name.clone(), patch);
        }
        patches.insert(registry.clone(), toml::Value::Table(rebased));
    }
    let manifest = toml::toml! {
        [workspace]

        [package]
        name = TABLE_PACKAGE
        version = "0.1.0"
        edition = "2021"
        publish = false

        [lib]
        path = "lib.rs"
        crate-type = ["staticlib"]

        [profile.release]
        overflow-checks = true
        panic = "unwind"
        codegen-units = 1
    };
    let mut manifest = toml::Value::Table(manifest);
    let fields = manifest.as_table_mut().expect("a table");
    fields.insert("dependencies".into(), toml::Value::Table(dependencies));
    if !patches.is_empty() {
        fields.insert("patch".into(), toml::Value::Table(patches));
    }
    let dir = out.join("world-table");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let written = toml::to_string(&manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("Cargo.toml"), written)?;
    fs::write(dir.join("lib.rs"), table_source(worlds)?)?;
    // Start resolution from the app's own lockfile when present so its world
    // packages resolve offline; fall back to the game workspace's lockfile (LLP 1221.000 D1.2, D3.3).
    let lock = [app_dir.join("Cargo.lock"), root.join("game/Cargo.lock")]
        .into_iter()
        .find(|p| p.is_file());
    if let Some(lock) = lock {
        if !dir.join("Cargo.lock").exists() {
            fs::copy(&lock, dir.join("Cargo.lock"))?;
        }
    }
    Ok((dir.join("Cargo.toml"), world_dirs))
}

/// Darwin `ld -r` platform tuple for an Apple Rust target triple:
/// `(arch, ld_platform, min_version, sdk_name)`.
#[cfg(any(target_os = "macos", test))]
fn darwin_platform(
    target: &str,
) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    match target {
        "aarch64-apple-ios" => Some(("arm64", "ios", "16.0", "iphoneos")),
        "aarch64-apple-ios-sim" => Some(("arm64", "ios-simulator", "16.0", "iphonesimulator")),
        "aarch64-apple-darwin" => Some(("arm64", "macos", "13.0", "macosx")),
        "x86_64-apple-darwin" => Some(("x86_64", "macos", "13.0", "macosx")),
        _ => None,
    }
}

/// Builds the `xcrun ld -r` arguments that prelink the generated world staticlib
/// into a single relocatable Mach-O object exporting only `_exact_world_*`
/// (LLP 1221.000 D3.3), hiding its internal `std`, allocator, and
/// `panic_unwind`/`rust_eh_personality` symbols from root UI archives.
#[cfg(any(target_os = "macos", test))]
fn ld_r_args(
    archive: &Path,
    isolated: &Path,
    arch: &str,
    platform: &str,
    min_version: &str,
    sdk_version: &str,
) -> Vec<String> {
    strings(&[
        "ld",
        "-r",
        "-arch",
        arch,
        "-platform_version",
        platform,
        min_version,
        sdk_version,
        "-exported_symbol",
        "_exact_world_*",
        "-force_load",
        &archive.display().to_string(),
        "-o",
        &isolated.display().to_string(),
    ])
}

fn xcrun(args: &[impl AsRef<std::ffi::OsStr>], paths: &[&Path]) -> Result<String> {
    let tool = args[0].as_ref();
    let output = crate::tool_command("xcrun")
        .args(args)
        .args(paths)
        .output()
        .map_err(|e| Failure::environment(format!("cannot run xcrun {tool:?}: {e}")))?;
    reject_if!(!output.status.success() =>
        "xcrun {tool:?} failed for the world build ({}) on {paths:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim());
    String::from_utf8(output.stdout)
        .map_err(|e| format!("invalid xcrun {tool:?} output: {e}").into())
}

#[cfg(target_os = "macos")]
fn prelink(archive: &Path, target: &str, out_dir: &Path) -> Result<(PathBuf, BTreeSet<String>)> {
    let_or_return!(Some((arch, platform, min_version, sdk_name)) = darwin_platform(target) =>
        Err(format!("unsupported Darwin platform target: {target}").into()));
    let sdk_version = xcrun(&["--sdk", sdk_name, "--show-sdk-version"], &[])
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| min_version.into());
    let isolated = out_dir.join("world-table-isolated.o");
    let args = ld_r_args(
        archive,
        &isolated,
        arch,
        platform,
        min_version,
        sdk_version.trim(),
    );
    xcrun(&args, &[])?;
    let symbols = xcrun(&["nm", "-gU", "-j", "--no-llvm-bc"], &[&isolated])?;
    Ok((isolated, symbols.lines().map(str::to_owned).collect()))
}

/// Check the original names, then the actual isolated artifact (LLP 1225.002 D2–D3).
fn isolate_symbols(
    archive: &Path,
    target: &str,
    out_dir: &Path,
    verified_bundles: &[Vec<u8>],
    world_dirs: &[PathBuf],
    snapshot_capture: bool,
    two_contacts: bool,
) -> Result<PathBuf> {
    let symbols = xcrun(
        &["llvm-nm", "--defined-only", "--demangle", "--no-llvm-bc"],
        &[archive],
    );
    #[cfg(target_os = "macos")]
    let symbols = symbols.or_else(|_| xcrun(&["nm", "-U", "--no-llvm-bc"], &[archive]));
    world_audit::audit_archive_symbols(&symbols?)?;
    #[cfg(target_os = "macos")]
    let (isolated, exports) = prelink(archive, target, out_dir)?;
    #[cfg(not(target_os = "macos"))]
    let (isolated, exports) = isolate_by_renaming(archive, target, out_dir)?;
    let mut declared = header().to_owned();
    if snapshot_capture {
        declared.push_str(include_str!(
            "../../../world/include/exact_world_snapshot.h"
        ));
    }
    if two_contacts {
        declared.push_str(contact_header());
    }
    let expected = world_audit::expected_world_exports(&declared)?;
    world_audit::verify_isolated_exports(&exports, &expected)?;

    let obj_bytes = fs::read(&isolated).map_err(|e| {
        format!(
            "cannot read isolated world object {}: {e}",
            isolated.display()
        )
    })?;
    let excluded = world_audit::find_embedded_ranges(&obj_bytes, verified_bundles);
    let owned_markers = world_audit::derive_world_dev_markers(world_dirs);
    let marker_refs: Vec<&str> = owned_markers.iter().map(String::as_str).collect();
    world_audit::audit_object_bytes(&obj_bytes, &excluded, &marker_refs)?;

    Ok(isolated)
}

// macOS releases keep line tables for dsymutil. Run LTO before ld -r
// force-loads the archive so unused crate code never reaches the prelink.
fn world_release_cargo_configs(target: &str, debug_info: bool) -> &'static [&'static str] {
    const LINES: &str = "profile.release.debug=\"line-tables-only\"";
    const KEEP_SYMBOLS: &str = "profile.release.strip=false";
    if !debug_info {
        &[]
    } else if target.ends_with("-darwin") {
        &[LINES, KEEP_SYMBOLS, "profile.release.lto=\"fat\""]
    } else {
        &[LINES, KEEP_SYMBOLS]
    }
}

pub(super) fn build_archive_with_options(
    root: &Path,
    app_dir: &Path,
    worlds: &BTreeMap<String, String>,
    target: &str,
    out_dir: &Path,
    debug_info: bool,
    snapshot_capture: bool,
) -> Result<PathBuf> {
    let (manifest, world_dirs) = table_crate_with_dirs(root, app_dir, worlds, out_dir)?;
    let crate_dir = manifest.parent().unwrap();
    let (baked, baked_assets, verified_bundles) =
        bake_and_verify_world_shaders(root, worlds, &world_dirs, target, crate_dir)?;
    if !baked.is_empty() {
        fs::write(
            crate_dir.join("lib.rs"),
            table_source_with_shaders(worlds, &baked, &baked_assets)?,
        )?;
    }
    let manifest_path = app_dir.join("app.json");
    let two_contacts = if target.contains("apple-ios") && manifest_path.is_file() {
        let bytes = fs::read(&manifest_path)
            .map_err(|e| format!("cannot read {}: {e}", manifest_path.display()))?;
        let json = serde_json::from_slice(&bytes)
            .map_err(|e| format!("cannot parse {}: {e}", manifest_path.display()))?;
        !contact_surfaces(&json, worlds)
            .map_err(|error| Failure::Admission(vec![contact_finding(app_dir, error)]))?
            .is_empty()
    } else {
        false
    };
    let mut extra_flags = vec!["--cfg=exact_baked_shaders"];
    if snapshot_capture {
        extra_flags.push("--cfg=exact_world_snapshot");
    }
    if two_contacts {
        extra_flags.push("--cfg=exact_game_two_contacts");
    }
    let rustflags = world_audit::merged_encoded_rustflags(
        std::env::var("CARGO_ENCODED_RUSTFLAGS").ok().as_deref(),
        std::env::var("RUSTFLAGS").ok().as_deref(),
        &extra_flags,
    );
    let manifest_str = manifest.display().to_string();
    let mut cargo_args = strings(&[
        "build",
        "--manifest-path",
        &manifest_str,
        "--release",
        "--target",
        target,
        "--message-format=json-render-diagnostics",
    ]);
    for config in world_release_cargo_configs(target, debug_info) {
        cargo_args.extend(strings(&["--config", config]));
    }
    let target_sub = if snapshot_capture {
        "world-target-snap"
    } else if debug_info {
        "world-target-dbg"
    } else {
        "world-target"
    };
    let output = Command::new("cargo")
        .args(&cargo_args)
        .env("CARGO_TARGET_DIR", out_dir.join(target_sub))
        .env("CARGO_ENCODED_RUSTFLAGS", &rustflags)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("failed to spawn cargo for the world table: {e}"))?;
    reject_if!(!output.status.success() =>
        "the world table for {target} did not build (Cargo's output is above); fix: each package a worlds row names exports `pub fn {ENTRY}`, an `exact_apple_world::WorldMake`");
    // Cargo names the archive it wrote, so no path inside the target directory is assumed.
    let name = TABLE_PACKAGE.replace('-', "_");
    let archive = core_product::archives(&String::from_utf8_lossy(&output.stdout), &name)
        .next()
        .ok_or_else(|| "Cargo did not report the world archive")?;
    let dirs: Vec<_> = world_dirs.into_values().collect();
    isolate_symbols(
        &archive,
        target,
        out_dir,
        &verified_bundles,
        &dirs,
        snapshot_capture,
        two_contacts,
    )
}

const PRIVATE_PREFIX: &str = "_xworld$";

/// Archive members must still resolve each other's definitions. Hide those names
/// at the final link and check the result before stripping or signing.
pub fn link_swift_product(
    args: &mut Vec<String>,
    out: &Path,
    executable: &Path,
    worlds: bool,
) -> Result<()> {
    return_if!(cfg!(target_os = "macos") || !worlds => run_swift(args, out).map(drop));
    args.extend(world_link_flags());
    run_swift(args, out)?;
    let globals = xcrun(&["llvm-nm", "-gU", "-j"], &[executable])?;
    verify_world_link(&globals)
}

fn world_link_flags() -> Vec<String> {
    swift_args(
        "-Xlinker",
        ["-unexported_symbol", &format!("{PRIVATE_PREFIX}*")],
    )
    .collect()
}

fn verify_world_link(globals: &str) -> Result<()> {
    if let Some(leak) = globals.lines().find(|s| s.starts_with(PRIVATE_PREFIX)) {
        return Err(format!("linked app exports private world symbol {leak}. Check that the linker honors -unexported_symbol.").into());
    }
    reject_if!(!globals.lines().any(|s| s == "_exact_world_mount") =>
        "linked app is missing _exact_world_mount. Check the world archive and link flags.");
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn archive_globals(archive: &Path) -> Result<BTreeSet<String>> {
    let nm = xcrun(
        &["llvm-nm", "-gU", "-j", "--no-llvm-bc", "--print-file-name"],
        &[archive],
    )?;
    parse_archive_globals(&format!("{}:", archive.display()), &nm)
}

/// Keep the member prefix separate so a colon at the end of a symbol survives.
#[cfg(any(not(target_os = "macos"), test))]
fn parse_archive_globals(archive: &str, defined: &str) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for line in defined.lines().filter(|line| !line.is_empty()) {
        let name = line
            .strip_prefix(archive)
            .and_then(|rest| rest.split_once(": "))
            .map(|(_, name)| name)
            .ok_or_else(|| format!("unexpected llvm-nm line for the world archive: {line:?}"))?;
        reject_if!(name.is_empty() || name.contains(char::is_whitespace) || name.contains('#') =>
            "world archive symbol {name:?} cannot be renamed for isolation");
        names.insert(name.to_owned());
    }
    Ok(names)
}

/// ld64.lld lacks ld -r. Rename definitions and references together, keeping
/// each full original name to distinguish symbols such as _foo and xfoo.
#[cfg(not(target_os = "macos"))]
fn isolate_by_renaming(
    archive: &Path,
    target: &str,
    out_dir: &Path,
) -> Result<(PathBuf, BTreeSet<String>)> {
    let names = archive_globals(archive)?;
    let map = out_dir.join("world-table-renames.txt");
    fs::write(&map, rename_map(&names)).map_err(|e| format!("write {}: {e}", map.display()))?;
    let isolated = out_dir.join("libworld-table-isolated.a");
    let redefine = format!("--redefine-syms={}", map.display());
    xcrun(&["llvm-objcopy", &redefine], &[archive, &isolated])?;
    let exports = public_exports(archive_globals(&isolated)?, &names)
        .map_err(|e| format!("isolating the world for {target}: {e}"))?;
    Ok((isolated, exports))
}

#[cfg(any(not(target_os = "macos"), test))]
fn rename_map(names: &BTreeSet<String>) -> String {
    let mut out = String::with_capacity(names.len() * 48);
    for from in names.iter().filter(|s| !s.starts_with("_exact_world_")) {
        let _ = writeln!(out, "{from} {PRIVATE_PREFIX}{from}");
    }
    out
}

/// Account for each planned rename exactly. An unknown prefixed name is a leak.
#[cfg(any(not(target_os = "macos"), test))]
fn public_exports(
    mut actual: BTreeSet<String>,
    names: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    let mut renamed = String::with_capacity(64);
    for name in names.iter().filter(|s| !s.starts_with("_exact_world_")) {
        renamed.clear();
        renamed.push_str(PRIVATE_PREFIX);
        renamed.push_str(name);
        reject_if!(!actual.remove(&renamed) =>
            "missing renamed world symbol {name}. Check llvm-objcopy output.");
    }
    Ok(actual)
}

#[cfg(test)]
#[path = "world_tests.rs"]
mod tests;
