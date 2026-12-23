//! Ordinary app calls are owned by one per-session worker (LLP 1252).
use crate::links::{bindings, hooks};
use crate::select::SelectedPlan;
use crate::MacosAppConfig;
use exact_apple_tool::{build::mac_store::Package, reject_if, swift_sources};
use exact_js_ts_build::calls;
pub use exact_js_ts_build::calls::watch_inputs;
use exact_plan::Plan;
use std::{fmt::Write, path::Path};

pub(super) fn store_package(
    dir: &Path,
    config: &MacosAppConfig,
    use_pack: bool,
) -> Result<Option<Package>, String> {
    let Some(package) = &config.rust_package else {
        return Ok(None);
    };
    reject_if!(use_pack =>
        "Build this app locally without a host pack. The pack does not track the store's Cargo dependencies.");
    Ok(Some(Package::resolve(dir, package)?))
}

/// Resolve the providers for this plan and compile any TypeScript provider to Ibex bytecode.
/// Admission and the native build check the same source graph and Contract signatures.
pub fn compile(
    plan: &Plan,
    dir: &Path,
    config: &MacosAppConfig,
    origin: bool,
    release: bool,
) -> Result<Option<Vec<u8>>, String> {
    compile_mapped(plan, dir, None, config, origin, release)
}

pub(crate) fn compile_mapped(
    plan: &Plan,
    dir: &Path,
    map: Option<&contract::SourceMap>,
    config: &MacosAppConfig,
    origin: bool,
    release: bool,
) -> Result<Option<Vec<u8>>, String> {
    let has_ts = dir.join("app.ts").is_file();
    reject_if!(origin && exact_apple_tool::build::native_views::local::has_calls(plan) =>
        "macOS Origin collections cannot run app-owned Swift calls yet");
    reject_if!(origin && (has_ts || config.store) =>
        "macOS Origin collections cannot run an app.ts or store.rs worker. Use an ordinary plan for app calls.");
    let mut sources = exact_core_plan::app_sources(plan);
    if config.store {
        reject_if!(sources.is_empty() || !dir.join("store.rs").is_file() =>
            "host.macos.store requires store.rs and a declared app source.");
        if config.store_sources.is_empty() {
            reject_if!(has_ts =>
                "List the calls handled by store.rs in host.macos.storeSources when app.ts is present.");
            return Ok(None);
        }
        sources = calls::partition(sources, &config.store_sources)
            .map_err(|e| format!("host.macos.storeSources {e}"))?;
    }
    if !has_ts {
        if sources.is_empty() {
            return Ok(None);
        }
        if let Some(package) = &config.rust_package {
            return Err(format!("Use host.macos.store with store.rs to call {package} on the Mac, or supply app.ts."));
        }
        return Err(format!(
            "Missing app.ts for {}. Provide an exported function for each app source.",
            sources.join(", ")
        ));
    }
    let types = contract::typescript_exporting(plan, None, &config.store_sources)?;
    let env = match map {
        Some(map) => exact_js_ts_build::PublicEnv::for_app(
            map.app_settings()?,
            map.api_bases().keys().cloned(),
        ),
        None => Default::default(),
    };
    let manifest = contract::Manifest::read(dir)?;
    let bytes = calls::compile_app(dir, &types, &sources, release, &env, manifest.data_actor())?;
    Ok((!sources.is_empty()).then_some(bytes))
}

pub(crate) fn emit(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    let archive = &selected.archive_plan;
    let store = archive.mac_store.is_some();
    let calls = archive.ibex_carrier || store;
    let presses = selected.worker_engine && selected.test_identifiers;
    writeln!(swift, "let macOpensStore = {store}").unwrap();
    swift_sources! { header;
        selected.worker_engine => ["bool exact_worker_settled(void *, bool);\n"];
        presses => ["uint32_t exact_worker_take_dropped_presses(void *, bool);\n"];
        calls => [r#"bool exact_mac_calls_idle(void *);
void *exact_mac_calls_start(const uint8_t *, size_t, const uint8_t *, size_t, const char *, void *, void (*)(void *, bool), void (*)(void *));
void exact_mac_calls_close(void *);
"#];
    }
    hooks! { swift, selected.worker_engine;
        @MainActor "macEditsSettled(_ host: SessionView, includingModules: Bool = true) -> Bool" =>
            "host.session.map { session in exact_worker_settled(session, includingModules) } ?? false", "true";
    }
    hooks! { swift, presses;
        @MainActor "takeDroppedMacPresses(_ host: SessionView, posting: Bool) -> Int" =>
            "Int(host.session.map { exact_worker_take_dropped_presses($0, posting) } ?? 0)", "0";
    }
    swift_sources!(swift; calls => [r#"@MainActor func macLocalTurnsSettled(_ host: SessionView) -> Bool {
  guard let worker = host.callsStorage as? MacCalls else { return false }
  return macEditsSettled(host) && exact_mac_calls_idle(worker.raw)
}
"#] else "@MainActor @inline(__always) func macLocalTurnsSettled(_ host: SessionView) -> Bool { macEditsSettled(host) }\n");
    let sources = &archive.mac_store_sources;
    if sources.iter().any(|s| s == "discardDraft") {
        header.push_str("void exact_mac_calls_discard(void *, void *, void (*)(void *, bool), void (*)(void *));\n");
        swift.push_str(r#"private final class MacDiscardReply: @unchecked Sendable {
  let completion: @MainActor (Bool) -> Void
  var ok = false
  init(_ completion: @escaping @MainActor (Bool) -> Void) { self.completion = completion }
  deinit {
    // Release is guaranteed even on worker shutdown. A missing answer is a failure.
    DispatchQueue.main.async { [completion, ok] in completion(ok) }
  }
}
@MainActor func macDraftReady(_ host: SessionView) -> Bool {
  guard let worker = host.callsStorage as? MacCalls else { return false }
  return !worker.reviewing && !macWorkspaceComposing(host) && macLocalTurnsSettled(host)
}
@MainActor func pauseMacDraft(_ host: SessionView, _ paused: Bool) {
  (host.callsStorage as? MacCalls)?.reviewing = paused
  if !paused { host.take() }
}
@MainActor func discardMacDraft(_ host: SessionView, _ completion: @escaping @MainActor (Bool) -> Void) {
  guard let worker = host.callsStorage as? MacCalls else { completion(false); return }
  let reply = MacDiscardReply(completion)
  exact_mac_calls_discard(worker.raw, Unmanaged.passRetained(reply).toOpaque(),
    { context, failed in
      if let context { Unmanaged<MacDiscardReply>.fromOpaque(context).takeUnretainedValue().ok = !failed }
    },
    { context in
      if let context { Unmanaged<MacDiscardReply>.fromOpaque(context).release() }
    })
}
"#);
    } else {
        swift_sources!(swift; selected.workspace => ["@MainActor func macDraftReady(_ host: SessionView) -> Bool { macEditsSettled(host) && !macWorkspaceComposing(host) }\n"]);
        swift.push_str(r#"@inline(__always) func pauseMacDraft(_ host: SessionView, _ paused: Bool) {}
@MainActor func discardMacDraft(_ host: SessionView, _ completion: @escaping @MainActor (Bool) -> Void) { completion(true) }
"#);
    }
    if !calls {
        swift.push_str("@inline(__always) func startMacCalls(_ host: SessionView, _ plan: Data) -> Bool { true }\n");
        swift_sources!(swift; archive.app_modules => ["@MainActor func pumpMacCalls(_ host: SessionView) { host.pumpAppModules() }\n"]
            else "@inline(__always) func pumpMacCalls(_ host: SessionView) {}\n");
        return;
    }
    if archive.app_http {
        header.push_str(exact_apple_tool::build::APP_HTTP_HEADER);
    } else {
        swift.push_str(exact_apple_tool::build::APP_HTTP_STUB);
    }
    let worker = crate::links::optional(selected.worker_engine, "worker_");
    bindings! { header, swift, "exact_";
        true, "bool", format_args!("{worker}mac_calls_pump"), "void *, void *" => "let pumpMacSessionCalls";
    }
    swift_sources! { swift;
        true => [r#"func startMacCalls(_ host: SessionView, _ plan: Data) -> Bool {
  if host.callsStorage is MacCalls { return true }
"#];
        archive.ibex_carrier => [r#"  guard let bytes = (NSApp.delegate as? ExactMacAppDelegate)?.macDeliveryIbc else {
    host.presentRefusal("Missing app.ibc. Rebuild the app with app.ts.")
    return false
  }
"#] else "  let bytes = Data()\n";
        store => [r#"  guard let id = Bundle.main.bundleIdentifier,
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
  else { host.presentRefusal("Cannot locate the app's Application Support folder."); return false }
  let library = base.appendingPathComponent(id).appendingPathComponent("library").path
"#] else "  let library: String? = nil\n";
        true => [r#"  return MacCalls.start(host, plan: plan, bytes: bytes, library: library)
}
"#];
        archive.app_modules => [r#"@MainActor func pumpMacCalls(_ host: SessionView) {
  for _ in 0..<2 {
    host.pumpAppModules()
    (host.callsStorage as? MacCalls)?.pump(host)
  }
}
"#] else "func pumpMacCalls(_ host: SessionView) { (host.callsStorage as? MacCalls)?.pump(host) }\n";
    }
}
