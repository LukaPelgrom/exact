//! App-owned Apple Swift native module/view discovery (`modules/apple/*.swift`, `LLP 1024`).
//! Confines every discovered source file inside `app_dir/modules/apple/` and never leaks
//! native-view symbols into apps that declare no `NativeView` nodes (`P9`, `P12`).
pub mod calls;
mod frameworks;
pub use frameworks::sign_frameworks;
pub mod local;
pub mod reuse;
mod routes;
mod sdk;
mod views;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Loaded providers can decorate a title with or without an app-owned view.
pub const NAVIGATION_ITEM_HOOK: &str = "@MainActor func projectNativeNavigationItem(_ host: SessionView, _ controller: UIViewController) {\n\
  AppModuleHost.attached(to: host)?.forEachModule { module in\n\
    (module as? ExactNavigationItemObserver)?.updateNavigationItem(for: controller)\n\
  }\n\
}\n";

/// Generated `Links.swift` hooks bridging `SessionView` call sites to `NativeViewHost.swift`.
pub const NATIVE_VIEW_HOOKS: &str = "\
@MainActor @inline(__always) func nativeViewType(_ view: SessionView) -> UIView.Type? { SceneNativeViewContainer.self }\n\
@MainActor func frameNewNativeView(_ host: SessionView, _ view: UIView, _ frame: CGRect) -> Bool {\n\
  guard let box = view as? SceneNativeViewContainer, box.superview == nil else { return false }\n\
  host.frameView(box, frame)\n\
  box.fitChild()\n\
  return true\n\
}\n\
@MainActor @inline(__always) func nativeViewFace(_ view: SessionView, _ id: UInt32) {\n\
  do { try view.syncNativeViewFace(id) }\n\
  catch { view.refuse(String(describing: error)) }\n\
}\n\
@MainActor @inline(__always) func clipNativeViewCornersHook(_ view: SessionView, _ id: UInt32, _ layer: CALayer?) { view.clipNativeViewCorners(id, layer) }\n\
@MainActor @inline(__always) func isNativeViewHook(_ view: SessionView, _ child: UIView) -> Bool { child is SceneNativeViewContainer }\n\
@MainActor @inline(__always) func retireNativeView(_ view: SessionView, _ child: UIView) { view.retireNativeViewChild(child) }\n\
@MainActor @inline(__always) func disposeNativeViews(_ view: SessionView) { view.disposeAllNativeViews() }\n\
@MainActor @inline(__always) func resetRecycledNativeView(_ view: SessionView, _ child: UIView) { view.resetRecycledNativeViewChild(child) }\n\
@MainActor @inline(__always) func syncNativeAccessoryMaskHook(_: SessionView, _ view: UIView, _ adopted: Bool) -> Bool { guard let box = view as? SceneNativeViewContainer else { return false }; box.setAccessoryAdopted(adopted); return true }\n";

/// Generated `Links.swift` hooks bridging `SessionView` call sites to `HatchHost.swift` (`LLP 1075.003.000`).
pub const HATCH_HOOKS: &str = "\
@MainActor @inline(__always) func beginHatchBorrow(_ v: SessionView) { HatchHost.of(v).beginBorrow() }\n\
@MainActor @inline(__always) func endHatchBorrow(_ v: SessionView) { HatchHost.attached(to: v)?.endBorrow() }\n\
@MainActor @inline(__always) func withHatchApply<R>(_ v: SessionView, _ body: () throws -> R) rethrows -> R { try HatchHost.of(v).withApply(v, body) }\n\
@MainActor @inline(__always) func hatchSessionAlive(_ v: SessionView, _ s: UnsafeMutableRawPointer) -> Bool { v.session == s }\n\
@MainActor @inline(__always) func hatchObserverAlive(_ v: SessionView, _ s: UnsafeMutableRawPointer, _ snap: Snapshot, _ obs: CFRunLoopObserver?) -> Bool { v.session == s && v.snapshot === snap && v.acknowledgement === obs }\n\
@MainActor @inline(__always) func beginHatchDispose(_ v: SessionView) -> Bool { HatchHost.of(v).beginDispose() }\n\
@MainActor @inline(__always) func releaseHatchSession(_ v: SessionView, _ raw: UnsafeMutableRawPointer) { HatchHost.of(v).releaseSession(raw) }\n\
@MainActor @inline(__always) func finishHatchDispose(_ v: SessionView, _ tail: @escaping (SessionView) -> Void) { HatchHost.of(v).finishDispose(v, tail) }\n\
@MainActor @inline(__always) func hasActiveHatch(_ v: SessionView, _ child: UIView) -> Bool { HatchHost.attached(to: v)?.isActive(child) ?? false }\n\
@MainActor @inline(__always) func hatchBindingLost(_ v: SessionView, _ id: UInt32, _ child: UIView) -> Bool { HatchHost.attached(to: v)?.isLost(v, id, child) ?? false }\n\
@MainActor @inline(__always) func hatchFace(_ v: SessionView, _ id: UInt32, replacing: UIView? = nil) { HatchHost.of(v).face(v, id, replacing: replacing) }\n\
@MainActor @inline(__always) func invalidateHatchFace(_ v: SessionView, _ id: UInt32) { HatchHost.attached(to: v)?.invalidateFace(v, id) }\n\
@MainActor @inline(__always) func retireHatch(_ v: SessionView, _ child: UIView) { HatchHost.attached(to: v)?.retire(v, child) }\n\
@MainActor @inline(__always) func withHatchFrame(_ v: SessionView, _ id: UInt32, _ child: UIView, _ resolved: CGRect, _ body: @escaping () -> Void) { HatchHost.of(v).place(v, id, child, resolved, body) }\n\
@MainActor @inline(__always) func hatchFrameChanged(_ v: SessionView, _ child: UIView, _ resolved: CGRect) -> Bool { HatchHost.attached(to: v)?.frameDiffers(child, resolved) ?? false }\n\
@MainActor @inline(__always) func hatchesSelected(_: SessionView) -> Bool { true }\n\
@MainActor @inline(__always) func scheduleHatchAppearanceRefresh(_ v: SessionView) { HatchHost.of(v).armAppearance() }\n\
@MainActor @inline(__always) func flushHatchAppearanceRefresh(_ v: SessionView) { HatchHost.attached(to: v)?.flushAppearance(v) }\n\
@MainActor @inline(__always) func refreshScopedHatches(_ v: SessionView, _ roots: Set<UInt32>) { HatchHost.attached(to: v)?.refreshScoped(v, roots) }\n";
/// Return sorted canonical paths to `modules/apple/*.swift` confined inside `app_dir/modules/apple`.
pub fn discover_swift_sources(app_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mod_dir = app_dir.join("modules/apple");
    if !mod_dir.exists() {
        return Ok(Vec::new());
    }
    let app_canon = app_dir
        .canonicalize()
        .map_err(|e| format!("cannot canonicalize app dir {}: {e}", app_dir.display()))?;
    let base = mod_dir
        .canonicalize()
        .map_err(|e| format!("cannot open modules/apple: {e}"))?;
    if base == app_canon || !base.starts_with(&app_canon) {
        return Err("modules/apple escapes the app directory".into());
    }
    if !base.is_dir() {
        return Err("modules/apple must be a directory".into());
    }
    let mut out = Vec::new();
    walk_swift(&base, &base, &mut BTreeSet::new(), &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_swift(
    base: &Path,
    dir: &Path,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if !seen.insert(dir.to_path_buf()) {
        return Err(format!(
            "remove the cycle or duplicate directory in modules/apple at {}",
            dir.display()
        ));
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("cannot read directory entry: {e}"))?;
    for entry in entries {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let canon = path
            .canonicalize()
            .map_err(|e| format!("cannot resolve {}: {e}", path.display()))?;
        if !canon.starts_with(base) {
            return Err(format!(
                "modules/apple file {} escapes modules/apple",
                path.display()
            ));
        }
        if path.is_symlink() {
            if seen.contains(&canon) {
                return Err(format!(
                    "remove the directory cycle in modules/apple at {}",
                    path.display()
                ));
            }
            return Err(format!(
                "native Swift source {} may not be a symlink",
                path.display()
            ));
        }
        // The launch module named "apple" lives under the view source root.
        if canon.starts_with(base.join("apple/launch")) {
            continue;
        }
        if canon.is_dir() && !(dir == base && (name == "Frameworks" || name == "SDK")) {
            walk_swift(base, &canon, seen, out)?;
        } else if canon.is_file() && canon.extension().is_some_and(|e| e == "swift") {
            out.push(canon);
        }
    }
    Ok(())
}

pub(super) fn configure(
    packages: &mut local::Packages,
    canvas: bool,
    resident: bool,
) -> Result<(), String> {
    packages.resident = resident;
    if !packages.selected() {
        return Ok(());
    }
    if canvas {
        return Err(
            "plans combining Canvas and app-owned native views are not yet supported on Apple"
                .into(),
        );
    }
    if resident {
        return Err("resident iOS sessions cannot link app-owned Swift native views; build a standalone iOS app instead".into());
    }
    Ok(())
}

#[cfg(test)]
mod framework_tests;
