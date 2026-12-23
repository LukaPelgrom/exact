use super::*;
use crate::build::native_views::calls::WORKER as LOCAL_WORKER_C_HEADER;
use crate::build::swift_hooks::row_raster::IBEX_CARRIER_C_HEADER;
use crate::build::swift_hooks::SwiftHooks;
use crate::root;
use std::fs;

fn sample_plan() -> exact_plan::Plan {
    contract::compile(
        r#"type Done = { ok: bool }
component App:
  resource r1 = refreshVehicle() as shape bool else empty()
  resource r2 = refreshWeather() as shape string else empty()
  resource r3 = drainOutbox() as shape bool else empty()
  resource r4 = withParam(1) as shape bool else empty()
  resource r5 = returnsRecord() as shape Done else empty()
  view:
    column:
      text (r1 ? "a" : "b")
      text r2
      text (r3 ? "c" : "d")
      text (r4 ? "e" : "f")
      text (r5.ok ? "g" : "h")
"#,
    )
    .unwrap()
}

fn sample_ibc(js: &str) -> Vec<u8> {
    exact_js_ibex_compile::compile_module("app.bundle.mjs", js)
        .expect("compile sample .ibc")
        .bytes
}

fn valid_sample_ibc() -> Vec<u8> {
    sample_ibc(
        "export function refreshVehicle() { return true; }\n\
         export function refreshWeather() { return 'done'; }\n\
         export function drainOutbox() { return true; }\n",
    )
}

#[test]
fn plain_apps_emit_no_background_delegate_hooks() {
    let mut out = String::new();
    SwiftHooks::default().emit(&mut out);
    assert!(!out.contains("import BackgroundTasks"));
    assert!(!out.contains("import ExactBackgroundAdapter"));
    assert!(!out.contains("didFinishLaunchingWithOptions"));
    assert!(!out.contains("exactDeclaredBackgroundTasks"));
    assert!(!out.contains("exactStartBackgroundHost"));
}

#[test]
fn declared_tasks_deduplicate_physical_slots_and_emit_pre_scene_hook() {
    let plan = sample_plan();
    let mut manifest = contract::Manifest::default();
    manifest.json = serde_json::json!({
        "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" },
            { "id": "weather", "kind": "refresh", "handler": "refreshWeather" },
            {
                "id": "net",
                "kind": "processing",
                "handler": "drainOutbox",
                "constraints": { "network": "connected" }
            },
            {
                "id": "power",
                "kind": "processing",
                "handler": "drainOutbox",
                "constraints": { "network": "any", "ios": { "requiresExternalPower": true } }
            },
            {
                "id": "outbox",
                "kind": "processing",
                "handler": "drainOutbox",
                "constraints": { "network": "connected", "ios": { "requiresExternalPower": true } }
            }
        ]
    });
    let ibc = valid_sample_ibc();
    let tasks = prepare("com.example.dash", &manifest, &plan, Some(&ibc), false).unwrap();
    let tasks_other = prepare("com.example.other", &manifest, &plan, Some(&ibc), false).unwrap();
    let mut out = String::new();
    SwiftHooks {
        ibex_carrier: true,
        background_tasks: tasks,
        ..SwiftHooks::default()
    }
    .emit(&mut out);
    let mut out_other = String::new();
    SwiftHooks {
        ibex_carrier: true,
        background_tasks: tasks_other,
        ..SwiftHooks::default()
    }
    .emit(&mut out_other);
    assert_eq!(
        out, out_other,
        "emitted hooks must not depend on build-time bundle id"
    );
    assert!(out.contains("import BackgroundTasks"));
    assert!(out.contains("import ExactBackgroundAdapter"));
    assert!(out.contains("exactStartBackgroundHost("));
    assert!(out.contains(
        "exactRunBundledCarrier(handlerName, plan: plan, ibc: ibc, invoke: exact_ibex_carrier_call)"
    ));
    assert!(out.contains("invokeHandler: { name, _ in exactInvokeBundledBackgroundHandler(name) }"));
    assert!(!out.contains("exactInvokeBackgroundHandlerWithModules("));
    assert!(out.contains("extension AppDelegate {"));
    assert!(out.contains("didFinishLaunchingWithOptions"));
    assert!(out.contains("(id: \"vehicle\", handler: \"refreshVehicle\", slotSuffix: \"refresh\", processing: false, requiresNetwork: true, requiresExternalPower: false)"));
    assert!(out.contains("(id: \"weather\", handler: \"refreshWeather\", slotSuffix: \"refresh\", processing: false, requiresNetwork: true, requiresExternalPower: false)"));
    assert!(out.contains("(id: \"net\", handler: \"drainOutbox\", slotSuffix: \"processing.network\", processing: true, requiresNetwork: true, requiresExternalPower: false)"));
    assert!(out.contains("(id: \"power\", handler: \"drainOutbox\", slotSuffix: \"processing.power\", processing: true, requiresNetwork: false, requiresExternalPower: true)"));
    assert!(out.contains("(id: \"outbox\", handler: \"drainOutbox\", slotSuffix: \"processing.network-power\", processing: true, requiresNetwork: true, requiresExternalPower: true)"));
    assert!(!out.contains("com.example.dash"));

    let mut out_stream_only = String::new();
    SwiftHooks {
        ibex_carrier: true,
        app_modules: true,
        background_calls: false,
        background_tasks: prepare("com.example.dash", &manifest, &plan, Some(&ibc), false).unwrap(),
        ..SwiftHooks::default()
    }
    .emit(&mut out_stream_only);
    assert!(out_stream_only.contains("worker.pump(session)"));
    assert!(out_stream_only.contains("view.pumpAppModules()"));
    assert!(!out_stream_only.contains("pumpSession("));
    assert!(out_stream_only.contains("invoke: exact_ibex_carrier_call"));
    assert!(!out_stream_only.contains("exactInvokeBackgroundHandlerWithModules("));

    let mut out_mod = String::new();
    SwiftHooks {
        ibex_carrier: true,
        app_modules: true,
        background_calls: true,
        background_tasks: prepare("com.example.dash", &manifest, &plan, Some(&ibc), false).unwrap(),
        ..SwiftHooks::default()
    }
    .emit(&mut out_mod);
    assert!(out_mod.contains(
        "exactInvokeBackgroundHandlerWithModules(handlerName, context, plan: plan, ibc: ibc)"
    ));
    assert!(out_mod.contains(
        "invokeHandler: { name, context in exactInvokeBundledBackgroundHandler(name, context) }"
    ));
    assert!(!out_mod.contains("invoke: exact_ibex_carrier_call"));
}

#[cfg(target_os = "macos")]
#[test]
fn emitted_background_hook_typechecks_against_ios_simulator_sdk_embedded_and_separate() {
    let sdk_out = std::process::Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .expect("invoke xcrun --show-sdk-path");
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
    let plan = sample_plan();
    let mut manifest = contract::Manifest::default();
    manifest.json = serde_json::json!({
        "background_tasks": [
            { "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" },
            { "id": "outbox", "kind": "processing", "handler": "drainOutbox" }
        ]
    });
    let ibc = valid_sample_ibc();
    let tasks = prepare("com.example.dash", &manifest, &plan, Some(&ibc), false).unwrap();

    std::thread::scope(|scope| {
        let handles: Vec<_> = [false, true]
            .into_iter()
            .map(|separate| {
                let sdk = &sdk;
                let tasks = &tasks;
                scope.spawn(move || {
                    let dir = std::env::temp_dir().join(format!(
                        "exact-bg-hook-tc-{}-{}",
                        std::process::id(),
                        separate
                    ));
                    let _ = fs::remove_dir_all(&dir);
                    fs::create_dir_all(&dir).unwrap();

                    let mut args = Vec::new();
                    let mut link = Vec::new();
                    crate::build::clipboard::Adapter::Background { has_exact_modules: false }.attach(
                        &dir,
                        sdk,
                        "arm64-apple-ios17.0-simulator",
                        &dir,
                        &mut args,
                        separate.then_some(&mut link),
                    )
                    .expect("build ExactModules and ExactBackgroundAdapter");
                    if separate {
                        assert!(link.iter().any(|s| s == "-lExactBackgroundAdapter"));
                        assert!(dir
                            .join("HostSDK/ExactBackgroundAdapter/ExactBackgroundAdapter.swiftmodule")
                            .is_file());
                        assert!(dir.join("ExactModules.swiftinterface").is_file());
                        let _ = fs::remove_file(dir.join("ExactModules.swiftmodule"));
                    }

                    for app_modules in [false, true] {
                        let bridge = dir.join(format!("Bridge_{app_modules}.h"));
                        let extra_c = if app_modules {
                            LOCAL_WORKER_C_HEADER
                        } else {
                            ""
                        };
                        fs::write(
                            &bridge,
                            format!(
                                "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n{IBEX_CARRIER_C_HEADER}{extra_c}"
                            ),
                        )
                        .unwrap();
                        let mut swift = String::from(
                            "import Foundation\nimport UIKit\n\
                             final class AppDelegate: UIResponder, UIApplicationDelegate {}\n\
                             func loadBundledPlan() throws -> Data { Data() }\n",
                        );
                        if app_modules {
                            swift.push_str(
                                "import ExactModules\n\
                                 extension ExactSDKHost: ModuleServiceLifetime {}\n\
                                 @MainActor func invokeAppModule(_ host: AppModuleHost, _ target: String, _ context: CallContext, _ bytes: Data, _ publish: @MainActor (Data) -> Bool = { _ in false }) async throws -> Data { Data() }\n",
                            );
                        }
                        emit_hooks(&mut swift, tasks, app_modules);
                        let file = dir.join(format!("Links_{app_modules}.swift"));
                        fs::write(&file, &swift).unwrap();
                        let mut cmd = std::process::Command::new("xcrun");
                        cmd.args([
                            "--sdk",
                            "iphonesimulator",
                            "swiftc",
                            "-sdk",
                            sdk,
                            "-target",
                            "arm64-apple-ios17.0-simulator",
                            "-swift-version",
                            "5",
                            "-warnings-as-errors",
                            "-typecheck",
                            "-I",
                        ])
                        .arg(&dir);
                        if separate {
                            cmd.arg("-I")
                                .arg(dir.join("HostSDK/ExactBackgroundAdapter"));
                        }
                        cmd.arg("-import-objc-header")
                            .arg(&bridge)
                            .arg(root().join("apple/background/BackgroundHost.swift"));
                        if app_modules {
                            cmd.arg(root().join("modules/apple-runtime/ExactAppModules.swift"))
                                .arg(root().join("modules/apple-runtime/ExactSDK.swift"))
                                .arg(root().join("apple/native-views/NativeProviders.swift"))
                                .arg(root().join("apple/background/BackgroundModules.swift"));
                        }
                        let out = cmd.arg(&file).output().expect("invoke xcrun swiftc");
                        let stderr = String::from_utf8_lossy(&out.stderr);
                        assert!(
                            out.status.success() && !stderr.contains("warning:"),
                            "emitted background hook (separate={separate}, app_modules={app_modules}) failed iOS Simulator Swift typecheck:\n{stderr}"
                        );
                    }
                    let _ = fs::remove_dir_all(&dir);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    });
}

#[cfg(target_os = "macos")]
#[test]
fn background_host_decoder_and_host_idempotence_refuse_fail_open_seed() {
    let dir = std::env::temp_dir().join(format!("exact-bg-host-probe-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut full_manifest = contract::Manifest::default();
    full_manifest.json = serde_json::json!({
        "background_tasks": [
            { "id": "refresh.a", "kind": "refresh", "handler": "refreshVehicle" },
            { "id": "refresh.b", "kind": "refresh", "handler": "refreshWeather", "constraints": { "network": "any" } },
            { "id": "proc.plain", "kind": "processing", "handler": "drainOutbox", "constraints": { "network": "any" } },
            { "id": "proc.net", "kind": "processing", "handler": "drainOutbox", "constraints": { "network": "connected" } },
            { "id": "proc.unmetered", "kind": "processing", "handler": "drainOutbox", "constraints": { "network": "unmetered" } },
            { "id": "proc.power", "kind": "processing", "handler": "drainOutbox", "constraints": { "network": "any", "ios": { "requiresExternalPower": true } } },
            { "id": "proc.both", "kind": "processing", "handler": "drainOutbox", "constraints": { "network": "connected", "ios": { "requiresExternalPower": true } } }
        ]
    });
    let stamped_a = background_tasks_from_manifest("com.example.a", &full_manifest).unwrap();
    let stamped_b = background_tasks_from_manifest("com.example.b", &full_manifest).unwrap();
    let slots_a: Vec<String> = exact_apple_stamp::plist::ios_background_slots(&stamped_a)
        .into_iter()
        .map(|s| s.identifier)
        .collect();
    let slots_b: Vec<String> = exact_apple_stamp::plist::ios_background_slots(&stamped_b)
        .into_iter()
        .map(|s| s.identifier)
        .collect();
    let swift_tasks = format_task_entries(&stamped_a);
    let expected_a_pairs = stamped_a
        .iter()
        .map(|t| format!("({:?}, {:?})", t.id, t.slot_identifier))
        .collect::<Vec<_>>()
        .join(", ");
    let expected_slots_a = slots_a
        .iter()
        .map(|s| format!("{s:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let expected_slots_b = slots_b
        .iter()
        .map(|s| format!("{s:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let expected_suffixes = stamped_a
        .iter()
        .map(|t| {
            format!(
                "{:?}",
                physical_slot_suffix(t.processing, t.requires_network, t.requires_external_power)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let plist_items = slots_a
        .iter()
        .chain(std::iter::once(&"com.vendor.sdk.sync".to_string()))
        .map(|s| format!("    <string>{s}</string>"))
        .collect::<Vec<_>>()
        .join("\n");
    let info_plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n\
           <key>CFBundleIdentifier</key><string>com.example.b</string>\n\
           <key>BGTaskSchedulerPermittedIdentifiers</key><array>\n\
         {plist_items}\n\
           </array>\n\
         </dict></plist>\n"
    );
    let info_plist_path = dir.join("Info.plist");
    fs::write(&info_plist_path, &info_plist).unwrap();

    let host_src = fs::read_to_string(root().join("apple/background/BackgroundHost.swift"))
        .expect("read BackgroundHost.swift");
    let store_src = fs::read_to_string(
        root().join("modules/packages/background/swift/ExactBackgroundStore.swift"),
    )
    .expect("read ExactBackgroundStore.swift")
    .replace("import BackgroundTasks\n", "")
    .replace("import ExactModules\n", "");
    let support = r#"
import Foundation
public final class BGTask: @unchecked Sendable { public var expirationHandler: (() -> Void)?; public func setTaskCompleted(success: Bool) {} }
public class BGTaskRequest: @unchecked Sendable { public let identifier: String; public var earliestBeginDate: Date?; public init(identifier: String) { self.identifier = identifier } }
public final class BGAppRefreshTaskRequest: BGTaskRequest, @unchecked Sendable {}
public final class BGProcessingTaskRequest: BGTaskRequest, @unchecked Sendable { public var requiresNetworkConnectivity = false; public var requiresExternalPower = false }
public final class BGTaskScheduler: @unchecked Sendable {
  public static let shared = BGTaskScheduler()
  public var registered: [String] = []
  public var refused: [String] = []
  public func submit(_ taskRequest: BGTaskRequest) throws {}
  public func cancel(taskRequestWithIdentifier identifier: String) {}
  public func register(forTaskWithIdentifier id: String, using _: DispatchQueue?, launchHandler _: @escaping (BGTask) -> Void) -> Bool {
    let permitted = Set((Bundle.main.object(forInfoDictionaryKey: "BGTaskSchedulerPermittedIdentifiers") as? [String]) ?? [])
    guard permitted.contains(id) else { refused.append(id); return false }
    registered.append(id); return true
  }
}
public enum ModuleCallError: Error { case invalidArgument(field: String, detail: String) }
public final class ExactBackgroundWakeAuthority: Sendable {
  public let taskId = "refresh.a", accountId = "acct", accountPartitionEpoch: UInt64 = 1, registrationToken = "tok"
  private let ok: Bool
  public init(ok: Bool) { self.ok = ok }
  public func isCurrent() -> Bool { ok }
  public func claim<T>(_ work: () throws -> T) rethrows -> T? { ok ? try work() : nil }
}
public final class ExactBackgroundCoordinator: @unchecked Sendable {
  public let bundleId: String
  public let declarations: [ExactBackgroundTaskDeclaration]
  let catalog: ExactBackgroundSlotCatalog
  public init(store: ExactBackgroundFileRegistrationStore, scheduler: BGTaskScheduler, bundleId: String, declarations: [ExactBackgroundTaskDeclaration], strictDeclarations: Bool? = nil) {
    self.bundleId = bundleId; self.declarations = declarations
    self.catalog = ExactBackgroundSlotCatalog(bundleId: bundleId, declarations: declarations, strictDeclarations: strictDeclarations)
  }
  public func registerDeclaredSlots(using register: (String, @escaping @Sendable (BGTask) -> Void) -> Bool, reconcile _: Bool = true, handler _: @escaping @Sendable (String) -> (any ExactBackgroundTaskHandler)?) -> Bool {
    catalog.allDeclaredSlots().allSatisfy { register($0, { _ in }) }
  }
  public func reconcilePendingSlots(onlySlots _: Set<String>? = nil) {}
}
public final class AppDelegate: NSObject {}
func exact_ibex_carrier_create(_: UnsafePointer<UInt8>?, _: Int, _: UnsafePointer<UInt8>?, _: Int) -> UnsafeMutableRawPointer? { nil }
func exact_ibex_carrier_free(_: UnsafeMutableRawPointer?) {}
func exact_ibex_carrier_error(_: UnsafeMutableRawPointer?, _ len: UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>? { len.pointee = 0; return nil }
"#;
    let probe = format!(
        r#"
import Foundation
@main struct Probe {{
  @MainActor static func main() {{
    func check(_ cond: Bool, _ msg: String) {{ if !cond {{ fputs("FAIL: \(msg)\n", stderr); exit(1) }} }}
    let cases: [([UInt8], ExactBackgroundHandlerOutcome, String)] = [
      ([3], .done, "unit"), ([1, 1], .done, "bool true"), ([1, 0], .retry, "bool false"),
      ([2, 4, 0, 0, 0] + Array("done".utf8), .done, "string done"),
      ([2, 5, 0, 0, 0] + Array("retry".utf8), .retry, "string retry"),
      ([2, 2, 0, 0, 0] + Array("ok".utf8), .retry, "unknown string"),
      ([], .retry, "empty"), ([3, 0], .retry, "unit trailing"), ([1, 1, 0], .retry, "bool trailing"),
      ([1, 2], .retry, "non-boolean"), ([1], .retry, "truncated bool"),
      ([2, 4, 0, 0, 0, 100], .retry, "truncated string"),
      ([2, 4, 0, 0, 0] + Array("done".utf8) + [0], .retry, "string trailing"),
      ([0, 0, 0, 0, 0, 0, 0, 0, 0], .retry, "number must be retry"),
      ([4], .retry, "none"), ([5, 1, 0], .retry, "some(false)"),
      ([6, 1, 0, 0, 0, 1, 0], .retry, "list"), ([7, 0, 0, 0, 0], .retry, "record"),
      ([9], .retry, "tag 9"), ([255], .retry, "tag 255"),
    ]
    for (bytes, want, msg) in cases {{ check(exactDecodeBackgroundReply(Data(bytes)) == want, msg) }}

    let suffixes = [{expected_suffixes}]
    let slotsA = [{expected_slots_a}]
    let slotsB = [{expected_slots_b}]
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: Set(slotsA), liveBundleId: "com.example.a") == "com.example.a", "matching live prefix")
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: Set(slotsB), liveBundleId: "com.example.b") == "com.example.b", "resigned both keys")
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: Set(slotsA), liveBundleId: "com.example.b") == "com.example.a", "bundle-id-only resign")
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: Set(slotsA + ["com.vendor.sdk.sync"]), liveBundleId: "com.example.a") == "com.example.a", "extra third-party sdk slot with live prefix")
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: Set(slotsA + ["com.vendor.sdk.sync"]), liveBundleId: "com.example.b") == "com.example.a", "resigned app with third-party sdk slot")
    check(exactResolveBackgroundSlotPrefix(suffixes: ["refresh", "processing"], permitted: Set(["com.example.b.refresh", "com.example.c.processing"]), liveBundleId: "com.example.b") == "com.example.b", "inconsistent list keeps live prefix")
    check(exactResolveBackgroundSlotPrefix(suffixes: ["refresh"], permitted: Set(["com.example.a.refresh", "com.example.c.refresh"]), liveBundleId: "com.example.b") == "com.example.b", "ambiguous alternate prefix refused")
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: Set(slotsA), liveBundleId: nil) == "com.example.a", "nil bundle id with unambiguous permitted list")
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: Set(slotsA), liveBundleId: "") == "com.example.a", "empty bundle id with unambiguous permitted list")
    check(exactResolveBackgroundSlotPrefix(suffixes: suffixes, permitted: nil, liveBundleId: nil) == "exact.app", "nil bundle id and nil permitted list")
    check(exactResolveBackgroundSlotPrefix(suffixes: ["refresh"], permitted: Set([".refresh"]), liveBundleId: "com.example.b") == "com.example.b", "empty candidate prefix refused")

    let app = AppDelegate()
    let tasks = [{swift_tasks}]
    let host1 = exactStartBackgroundHost(app, tasks: tasks, invokeHandler: {{ name, _ in name == "refreshVehicle" ? .done : .retry }})
    let host2 = exactStartBackgroundHost(app, tasks: tasks, invokeHandler: {{ _, _ in .retry }})
    check(Bundle.main.bundleIdentifier == "com.example.b", "embedded test plist must set live bundle id")
    check(host1 === host2, "host start was not idempotent")
    check(host1.coordinator.bundleId == "com.example.a", "host must resolve alternate prefix from embedded Info.plist")
    check(BGTaskScheduler.shared.refused.isEmpty && BGTaskScheduler.shared.registered == slotsA, "registered slots must match stamped A slots and exclude sdk entry")
    let expectedA: [(String, String)] = [{expected_a_pairs}]
    check(host1.coordinator.declarations.count == expectedA.count, "declaration count mismatch")
    for (decl, pair) in zip(host1.coordinator.declarations, expectedA) {{
      check(decl.id == pair.0, "declaration order mismatch")
      check(decl.slotIdentifier == pair.1, "explicit slot identifier mismatch for \(decl.id)")
      let derived = ExactBackgroundTaskDeclaration(id: decl.id, kind: decl.kind, handler: decl.handler, constraints: decl.constraints).physicalSlotIdentifier(bundleId: "com.example.a")
      check(derived == pair.1, "rust-swift suffix parity mismatch for \(decl.id): \(derived) != \(pair.1)")
    }}
    let h = host1.handler(for: "refresh.a")!
    check(h.run(context: ExactBackgroundWakeContext(authority: ExactBackgroundWakeAuthority(ok: false))) == .retry, "unauthorized context ran handler")
    check(h.run(context: ExactBackgroundWakeContext(authority: ExactBackgroundWakeAuthority(ok: true))) == .done, "authorized context did not return done")
    print("HOST_PROBE_OK")
  }}
}}
"#
    );
    let store_path = dir.join("ExactBackgroundStore.swift");
    fs::write(&store_path, &store_src).unwrap();
    let run_variant = |tag: &str, body: &str| -> std::result::Result<(), String> {
        let adapted = body
            .replace("import BackgroundTasks\n", "")
            .replace("import ExactBackgroundAdapter\n", "")
            .replace("import ExactModules\n", "")
            .replace("import UIKit\n", "");
        let host_path = dir.join(format!("Host_{tag}.swift"));
        let support_path = dir.join(format!("Support_{tag}.swift"));
        let probe_path = dir.join(format!("Probe_{tag}.swift"));
        let bin = dir.join(format!("bin_{tag}"));
        fs::write(&host_path, adapted).unwrap();
        fs::write(&support_path, support).unwrap();
        fs::write(&probe_path, &probe).unwrap();
        let comp = std::process::Command::new("swiftc")
            .args([
                "-swift-version",
                "5",
                "-warnings-as-errors",
                "-Xlinker",
                "-sectcreate",
                "-Xlinker",
                "__TEXT",
                "-Xlinker",
                "__info_plist",
                "-Xlinker",
            ])
            .arg(&info_plist_path)
            .arg("-o")
            .arg(&bin)
            .arg(&support_path)
            .arg(&store_path)
            .arg(&host_path)
            .arg(&probe_path)
            .output()
            .unwrap();
        if !comp.status.success() {
            return Err(format!(
                "compile {tag} failed:\n{}",
                String::from_utf8_lossy(&comp.stderr)
            ));
        }
        let run = std::process::Command::new(&bin).output().unwrap();
        if run.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&run.stderr).to_string())
        }
    };
    let seeded_fail_open = host_src.replacen(
        "default:\n    return .retry",
        "default:\n    return .done",
        1,
    );
    let seeded_plist_key = host_src.replacen(
        "\"BGTaskSchedulerPermittedIdentifiers\"",
        "\"BGTaskSchedulerPermittedId\"",
        1,
    );
    let seeded_ignore_resign = host_src.replacen(
        "if matches.count == 1, let matched = matches.first { return matched }",
        "if matches.count == 99, let matched = matches.first { return matched }",
        1,
    );
    assert_ne!(seeded_fail_open, host_src);
    assert_ne!(seeded_plist_key, host_src);
    assert_ne!(seeded_ignore_resign, host_src);
    let (baseline_res, fail_open_res, plist_key_res, resign_res) = std::thread::scope(|scope| {
        let base = scope.spawn(|| run_variant("baseline", &host_src));
        let seed1 = scope.spawn(|| run_variant("seed_fail_open", &seeded_fail_open));
        let seed2 = scope.spawn(|| run_variant("seed_plist_key", &seeded_plist_key));
        let seed3 = scope.spawn(|| run_variant("seed_ignore_resign", &seeded_ignore_resign));
        (
            base.join().unwrap(),
            seed1.join().unwrap(),
            seed2.join().unwrap(),
            seed3.join().unwrap(),
        )
    });
    baseline_res.expect("BackgroundHost baseline probe must pass");
    let fail_open_err = fail_open_res.expect_err("fail-open decoder seed must be refused");
    assert!(
        fail_open_err.contains("number must be retry"),
        "{fail_open_err}"
    );
    let plist_key_err = plist_key_res.expect_err("misspelled plist key seed must be refused");
    assert!(
        plist_key_err.contains("embedded Info.plist"),
        "{plist_key_err}"
    );
    let resign_err = resign_res.expect_err("ignored-resign seed must be refused");
    assert!(resign_err.contains("bundle-id-only resign"), "{resign_err}");
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(target_os = "macos")]
#[test]
fn background_modules_bridge_verifies_context_expiration_and_main_thread_guard() {
    let dir = std::env::temp_dir().join(format!("exact-bg-mod-probe-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let strip_imports = |path: &str| {
        fs::read_to_string(root().join(path))
            .unwrap()
            .replace("import BackgroundTasks\n", "")
            .replace("import ExactBackgroundAdapter\n", "")
            .replace("import UIKit\n", "")
    };
    let host_src = strip_imports("apple/background/BackgroundHost.swift");
    let mod_src = strip_imports("apple/background/BackgroundModules.swift");
    let sdk_src = strip_imports("modules/apple-runtime/ExactSDK.swift");
    let app_mod_src = strip_imports("modules/apple-runtime/ExactAppModules.swift");

    let support = r#"
import ExactModules
import Foundation

extension ExactSDKHost: ModuleServiceLifetime {}

public enum ExactBackgroundHandlerOutcome: Equatable, Sendable { case done, retry }
public enum ExactBackgroundTaskKind: Equatable, Sendable { case refresh, processing }
public enum ExactBackgroundNetworkConstraint: Equatable, Sendable { case any, connected }
public struct ExactBackgroundConstraints: Equatable, Sendable {
  public init(network: ExactBackgroundNetworkConstraint = .connected, charging: Bool = false, requiresProcessing: Bool = false) {}
}
public struct ExactBackgroundTaskDeclaration: Equatable, Sendable {
  public let id: String
  public let handler: String
  public init(id: String, kind: ExactBackgroundTaskKind, handler: String, constraints: ExactBackgroundConstraints, slotIdentifier: String?) {
    self.id = id; self.handler = handler
  }
}
public final class ExactBackgroundFileRegistrationStore: Sendable {
  public init(file: URL) {}
  public static func canonicalApplicationSupport() -> ExactBackgroundFileRegistrationStore {
    ExactBackgroundFileRegistrationStore(file: FileManager.default.temporaryDirectory)
  }
}
public protocol ExactBackgroundTaskHandler: Sendable {
  func run(context: ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome
}
public final class BGTask: @unchecked Sendable {}
public final class BGTaskScheduler: @unchecked Sendable {
  public static let shared = BGTaskScheduler()
  public func register(forTaskWithIdentifier _: String, using _: DispatchQueue?, launchHandler _: @escaping (BGTask) -> Void) -> Bool { true }
}
public final class ExactBackgroundCoordinator: @unchecked Sendable {
  public init(store: ExactBackgroundFileRegistrationStore, scheduler: BGTaskScheduler, bundleId: String, declarations: [ExactBackgroundTaskDeclaration], strictDeclarations: Bool? = nil) {}
  public func registerDeclaredSlots(using _: (String, @escaping @Sendable (BGTask) -> Void) -> Bool, reconcile _: Bool = true, handler _: @escaping @Sendable (String) -> (any ExactBackgroundTaskHandler)?) -> Bool { true }
  public func reconcilePendingSlots(onlySlots _: Set<String>? = nil) {}
}
public final class AppDelegate: NSObject {}

public final class ExactBackgroundWakeContext: @unchecked Sendable {
  private let lock = NSLock()
  private var expired = false
  private var hooks: [@Sendable () -> Void] = []

  public var isExpired: Bool { lock.withLock { expired } }
  public var isAuthorized: Bool { lock.withLock { !expired } }

  public func onExpire(_ fn: @escaping @Sendable () -> Void) {
    let fire = lock.withLock { () -> Bool in
      if expired { return true }
      hooks.append(fn)
      return false
    }
    if fire { fn() }
  }

  /// Flips `isExpired` without firing `onExpire` hooks yet, simulating the sign-out revocation window.
  public func revokeWithoutHooks() {
    lock.withLock { expired = true }
  }

  public func triggerExpire() {
    let list = lock.withLock { () -> [@Sendable () -> Void] in
      expired = true
      let pending = hooks
      hooks = []
      return pending
    }
    for fn in list { fn() }
  }
}

final class FakeCarrier: @unchecked Sendable {
  let replyStorage: UnsafeMutableBufferPointer<UInt8>
  init() {
    replyStorage = UnsafeMutableBufferPointer<UInt8>.allocate(capacity: 2)
    replyStorage[0] = 1
    replyStorage[1] = 1
  }
  deinit { replyStorage.deallocate() }
}

final class FakeBridge: @unchecked Sendable {
  let cond = NSCondition()
  var cancelled = false
  var done: (UInt64, Bool, Data)?
}

func exact_ibex_carrier_create(
  _: UnsafePointer<UInt8>?, _: Int, _: UnsafePointer<UInt8>?, _: Int
) -> UnsafeMutableRawPointer? {
  Unmanaged.passRetained(FakeCarrier()).toOpaque()
}

func exact_ibex_carrier_free(_ raw: UnsafeMutableRawPointer?) {
  if let raw { Unmanaged<FakeCarrier>.fromOpaque(raw).release() }
}

func exact_ibex_carrier_error(
  _: UnsafeMutableRawPointer?, _ len: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? {
  len.pointee = 0
  return nil
}

func exact_ibex_local_bridge_create() -> UnsafeMutableRawPointer? {
  Unmanaged.passRetained(FakeBridge()).toOpaque()
}

func exact_ibex_local_bridge_free(_ raw: UnsafeMutableRawPointer?) {
  if let raw { Unmanaged<FakeBridge>.fromOpaque(raw).release() }
}

func exact_ibex_local_bridge_cancel(_ raw: UnsafeMutableRawPointer?) {
  guard let raw else { return }
  let b = Unmanaged<FakeBridge>.fromOpaque(raw).takeUnretainedValue()
  b.cond.lock()
  b.cancelled = true
  b.cond.broadcast()
  b.cond.unlock()
}

func exact_ibex_local_bridge_complete(
  _ raw: UnsafeMutableRawPointer?, _ id: UInt64, _ ok: Bool, _ ptr: UnsafePointer<UInt8>?, _ len: Int
) {
  guard let raw else { return }
  let b = Unmanaged<FakeBridge>.fromOpaque(raw).takeUnretainedValue()
  let data = (ptr != nil && len > 0) ? Data(bytes: ptr!, count: len) : Data()
  b.cond.lock()
  b.done = (id, ok, data)
  b.cond.broadcast()
  b.cond.unlock()
}

final class Box<T>: @unchecked Sendable {
  private let lock = NSLock()
  private var storage: T
  init(_ value: T) { storage = value }
  var value: T {
    get { lock.withLock { storage } }
    set { lock.withLock { storage = newValue } }
  }
}

let lastReply = Box<(UInt64, Bool, String)?>(nil)
let recordedContexts = Box<[CallContext]>([])
let providerStarts = Box<Int>(0)
let initRevokeMethodEntries = Box<Int>(0)
let initRevokeDestroys = Box<Int>(0)
let initRevokeDestroyedSem = DispatchSemaphore(value: 0)
let initRevokeWake = Box<ExactBackgroundWakeContext?>(nil)
let destroyedCount = Box<Int>(0)
let liveTimerFired = Box<Int>(0)
let revokedTimerFired = Box<Int>(0)
let revokedLiveChecks = Box<Int>(0)
let hangStarted = DispatchSemaphore(value: 0)
let hangCancelEntered = DispatchSemaphore(value: 0)
let hangCancelRelease = DispatchSemaphore(value: 0)
let siblingStarted = DispatchSemaphore(value: 0)
let siblingCancelEntered = DispatchSemaphore(value: 0)
let siblingCancelRelease = DispatchSemaphore(value: 0)
let revokeGate = DispatchSemaphore(value: 0)

func exact_ibex_carrier_call_local(
  _ carrierRaw: UnsafeMutableRawPointer?, _ bridgeRaw: UnsafeMutableRawPointer?,
  _ src: UnsafePointer<UInt8>?, _ srcLen: Int, _: UnsafePointer<UInt8>?, _: Int,
  _ swiftCtx: UnsafeMutableRawPointer?,
  _ startCb: @convention(c) (UnsafeMutableRawPointer?, UInt64, UnsafePointer<UInt8>?, Int, UnsafePointer<UInt8>?, Int) -> Void,
  _ outPtr: UnsafeMutablePointer<UnsafePointer<UInt8>?>, _ outLen: UnsafeMutablePointer<Int>
) -> Bool {
  guard let carrierRaw, let bridgeRaw, let src else { return false }
  let carrier = Unmanaged<FakeCarrier>.fromOpaque(carrierRaw).takeUnretainedValue()
  let name = String(decoding: UnsafeBufferPointer(start: src, count: srcLen), as: UTF8.self)
  let b = Unmanaged<FakeBridge>.fromOpaque(bridgeRaw).takeUnretainedValue()
  let body = Data("{}".utf8)
  if name == "sibling" {
    var t2 = "local/probe.sibling_hang"
    t2.withUTF8 { t in
      body.withUnsafeBytes { a in
        startCb(swiftCtx, 2, t.baseAddress, t.count, a.bindMemory(to: UInt8.self).baseAddress, a.count)
      }
    }
    guard siblingStarted.wait(timeout: .now() + 5) == .success else { return false }
    var t1 = "local/probe.ok"
    t1.withUTF8 { t in
      body.withUnsafeBytes { a in
        startCb(swiftCtx, 1, t.baseAddress, t.count, a.bindMemory(to: UInt8.self).baseAddress, a.count)
      }
    }
  } else {
    var target = "local/probe.\(name)"
    target.withUTF8 { t in
      body.withUnsafeBytes { a in
        startCb(swiftCtx, 1, t.baseAddress, t.count, a.bindMemory(to: UInt8.self).baseAddress, a.count)
      }
    }
  }
  let deadline = Date().addingTimeInterval(5)
  b.cond.lock()
  while !b.cancelled && b.done == nil {
    if !b.cond.wait(until: deadline) {
      b.cond.unlock()
      fputs("FAIL: bridge wait timed out for \(name)\n", stderr)
      exit(1)
    }
  }
  let done = b.done
  let ok = !b.cancelled && (done?.1 ?? false)
  b.cond.unlock()
  if let done {
    lastReply.value = (done.0, done.1, String(decoding: done.2, as: UTF8.self))
  } else {
    lastReply.value = nil
  }
  guard ok else { return false }
  outPtr.pointee = UnsafePointer(carrier.replyStorage.baseAddress)
  outLen.pointee = carrier.replyStorage.count
  return true
}

final class ProbeModule: ExactModule {
  private var timerTicket: ExactTicket?
  func armTimer(_ ms: Double = 50, onFire: @escaping @MainActor @Sendable () -> Void) {
    timerTicket = context.after(ms, onFire)
  }
  override func destroy() {
    destroyedCount.value += 1
  }
}

final class RevokingInitModule: ExactModule {
  required init(context: ExactModuleContext) {
    super.init(context: context)
    initRevokeWake.value?.revokeWithoutHooks()
  }
  override func destroy() {
    initRevokeDestroys.value += 1
    initRevokeDestroyedSem.signal()
  }
}

@MainActor func invokeAppModule(
  _ host: AppModuleHost, _ target: String, _ context: CallContext, _ bytes: Data,
  _ publish: @MainActor (Data) -> Bool = { _ in false }
) async throws -> Data {
  if target == "local/probe.revoke_init" {
    guard host.module(RevokingInitModule.self) != nil else {
      throw ModuleCallError.cancelled(requestId: context.requestId)
    }
    initRevokeMethodEntries.value += 1
    return Data("true".utf8)
  }
  providerStarts.value += 1
  recordedContexts.value = recordedContexts.value + [context]
  guard let provider = host.module(ProbeModule.self) as? ProbeModule else {
    throw ModuleCallError.declaredRefusal(reason: "closed")
  }
  (host.services as? ExactSDKHost)?.bind(provider.context, context, grants: ["net.sync"])
  switch target {
  case "local/probe.ok":
    let text: String = try await provider.context.withSDKResult(context, facility: "sdk") { reply in
      Task { @MainActor in _ = reply.send("sdk-ok") }
      return {}
    }
    return Data("\"\(text)\"".utf8)
  case "local/probe.present":
    let _: String = try await provider.context.present(context) { _, reply in
      reply.send("bad")
      return {}
    }
    return Data("true".utf8)
  case "local/probe.grant":
    _ = try provider.context.sdk(context, grant: "media.camera")
    return Data("true".utf8)
  case "local/probe.busy":
    throw ModuleCallError.busy(resource: "/private/WAKE_PATH/db")
  case "local/probe.invalid":
    throw ModuleCallError.invalidArgument(field: "WAKE_FIELD", detail: "SELECT WAKE_SQL")
  case "local/probe.custom":
    throw ModuleCallError.custom(code: "busy", message: "/private/WAKE_PATH/db SELECT WAKE_SQL")
  case "local/probe.unknown":
    throw NSError(domain: "probe", code: 1, userInfo: [NSLocalizedDescriptionKey: "SELECT WAKE_SQL"])
  case "local/probe.selfcancel_throw":
    withUnsafeCurrentTask { $0?.cancel() }
    try Task.checkCancellation()
    return Data("true".utf8)
  case "local/probe.selfcancel_return":
    withUnsafeCurrentTask { $0?.cancel() }
    return Data("true".utf8)
  case "local/probe.sibling_hang":
    siblingStarted.signal()
    return try await withTaskCancellationHandler {
      try await Task.sleep(nanoseconds: 5_000_000_000)
      return Data("true".utf8)
    } onCancel: {
      siblingCancelEntered.signal()
      check(siblingCancelRelease.wait(timeout: .now() + 5) == .success, "sibling onCancel timed out")
    }
  case "local/probe.hang":
    hangStarted.signal()
    return try await withTaskCancellationHandler {
      try await Task.sleep(nanoseconds: 5_000_000_000)
      return Data("true".utf8)
    } onCancel: {
      hangCancelEntered.signal()
      check(hangCancelRelease.wait(timeout: .now() + 5) == .success, "hang onCancel timed out")
    }
  default:
    return Data("true".utf8)
  }
}
"#;
    let probe = r#"
import ExactModules
import Foundation

func check(_ cond: Bool, _ msg: String) {
  if !cond {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
}

func runOffMain(_ name: String, _ ctx: ExactBackgroundWakeContext) async -> ExactBackgroundHandlerOutcome {
  await withCheckedContinuation { cont in
    DispatchQueue.global(qos: .utility).async {
      cont.resume(returning: exactInvokeBackgroundHandlerWithModules(name, ctx, plan: Data([1]), ibc: Data([1])))
    }
  }
}

@main struct Probe {
  static func main() async {
    // 1. Main thread invocation must fail closed without deadlocking or starting providers.
    let mainOut = await MainActor.run {
      exactInvokeBackgroundHandlerWithModules("ok", ExactBackgroundWakeContext(), plan: Data([1]), ibc: Data([1]))
    }
    check(mainOut == .retry && providerStarts.value == 0, "main thread call must fail closed")

    // 2. Headless ExactSDKHost works, destroy() completes before return, timer stays inert, and wakes get distinct sessionIds.
    let ok1 = await runOffMain("ok", ExactBackgroundWakeContext())
    check(ok1 == .done, "headless withSDKResult call failed")
    check(lastReply.value?.2 == "\"sdk-ok\"", "unexpected SDK reply: \(String(describing: lastReply.value))")
    check(destroyedCount.value == 1, "destroy() must run before normal completion returns")
    let ok2 = await runOffMain("ok", ExactBackgroundWakeContext())
    check(ok2 == .done && destroyedCount.value == 2, "second wake failed")
    let ctxs = recordedContexts.value
    check(ctxs.count == 2, "expected two contexts")
    check(ctxs[0].sessionId != 0 && ctxs[0].sessionId != ctxs[1].sessionId, "consecutive wakes must have distinct sessionIds")
    check(ctxs[0].origin == .app && !ctxs[0].userActivation && !ctxs[0].foreground, "background CallContext mismatch")

    // 3–4. Only a public category may cross the bridge, even for a custom error named "busy".
    for (name, code) in [
      ("busy", "busy"), ("invalid", "invalidArgument"), ("custom", ""), ("unknown", ""),
      ("present", ""), ("grant", ""), ("selfcancel_throw", ""), ("selfcancel_return", ""),
    ] {
      check(await runOffMain(name, ExactBackgroundWakeContext()) == .retry, "\(name) must fail")
      check(lastReply.value?.1 == false && lastReply.value?.2 == code,
            "unexpected refusal for \(name): \(String(describing: lastReply.value))")
    }

    // 5. Revocation (isExpired flipped before onExpire hooks run) prevents a queued MainActor call from starting.
    let startsBeforeRevoke = providerStarts.value
    let revCtx = ExactBackgroundWakeContext()
    let revBridge = ExactBackgroundLocalBridge(wake: revCtx)!
    let mainBlocked = DispatchSemaphore(value: 0)
    let revCancelled = await withCheckedContinuation { (cont: CheckedContinuation<Bool, Never>) in
      DispatchQueue.main.async {
        mainBlocked.signal()
        check(revokeGate.wait(timeout: .now() + 5) == .success, "revokeGate timeout")
      }
      DispatchQueue.global(qos: .utility).async {
        check(mainBlocked.wait(timeout: .now() + 5) == .success, "main actor did not block")
        revBridge.start(id: 77, target: "local/probe.ok", args: Data("{}".utf8))
        revCtx.revokeWithoutHooks()
        revokeGate.signal()
        let revFake = Unmanaged<FakeBridge>.fromOpaque(revBridge.raw).takeUnretainedValue()
        let deadline = Date().addingTimeInterval(5)
        revFake.cond.lock()
        while !revFake.cancelled {
          if !revFake.cond.wait(until: deadline) { break }
        }
        let saw = revFake.cancelled
        revFake.cond.unlock()
        cont.resume(returning: saw)
      }
    }
    check(revCancelled, "queued call on revoked wake must cancel Rust bridge")
    check(providerStarts.value == startsBeforeRevoke, "revoked wake started queued provider work")

    // 5b. Revocation during provider init prevents method entry and still destroys the constructed provider once.
    let initCtx = ExactBackgroundWakeContext()
    initRevokeWake.value = initCtx
    let initOut = await runOffMain("revoke_init", initCtx)
    initRevokeWake.value = nil
    check(initOut == .retry, "revoked init must fail closed to retry")
    check(initRevokeMethodEntries.value == 0, "revoked init entered operation method")
    await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
      DispatchQueue.global(qos: .utility).async {
        check(initRevokeDestroyedSem.wait(timeout: .now() + 5) == .success, "revoked init did not destroy provider")
        cont.resume()
      }
    }
    check(initRevokeDestroys.value == 1, "revoked init must destroy constructed provider once, got \(initRevokeDestroys.value)")

    // 5c. A pending sibling with a blocked onCancel handler must not block wake completion or host detach.
    let destroysBeforeSibling = destroyedCount.value
    let siblingOutcome = await runOffMain("sibling", ExactBackgroundWakeContext())
    check(siblingOutcome == .done, "sibling wake should complete before sibling onCancel finishes")
    check(destroyedCount.value == destroysBeforeSibling + 1, "sibling wake host did not detach")
    await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
      DispatchQueue.global(qos: .utility).async {
        check(siblingCancelEntered.wait(timeout: .now() + 5) == .success, "sibling onCancel did not run")
        siblingCancelRelease.signal()
        cont.resume()
      }
    }

    // 6. Expiration signals Rust BEFORE a blocked Task onCancel handler completes.
    let expCtx = ExactBackgroundWakeContext()
    let expResult = await withCheckedContinuation { (cont: CheckedContinuation<(ExactBackgroundHandlerOutcome, Bool), Never>) in
      let outcome = Box<ExactBackgroundHandlerOutcome>(.done)
      let workerDone = DispatchSemaphore(value: 0)
      DispatchQueue.global(qos: .utility).async {
        outcome.value = exactInvokeBackgroundHandlerWithModules("hang", expCtx, plan: Data([1]), ibc: Data([1]))
        workerDone.signal()
      }
      DispatchQueue.global(qos: .utility).async {
        check(hangStarted.wait(timeout: .now() + 5) == .success, "hang call did not start")
        DispatchQueue.global(qos: .userInitiated).async {
          expCtx.triggerExpire()
        }
        check(hangCancelEntered.wait(timeout: .now() + 5) == .success, "onCancel did not run")
        let wokeBeforeCancelDone = workerDone.wait(timeout: .now() + 5) == .success
        hangCancelRelease.signal()
        cont.resume(returning: (outcome.value, wokeBeforeCancelDone))
      }
    }
    check(expResult.0 == .retry && expResult.1, "expiration did not wake Rust before onCancel finished")

    // 7. Live timer fires (positive control), whereas revoked timer checks isLive and stays inert before detach.
    let liveCtx = ExactBackgroundWakeContext()
    let liveBridge = ExactBackgroundLocalBridge(wake: liveCtx)!
    let liveFiredSem = DispatchSemaphore(value: 0)
    await MainActor.run {
      let host = AppModuleHost.owned(by: liveBridge)
      host.contextLive = { [weak liveBridge] in !(liveBridge?.isRevoked ?? true) }
      let mod = host.module(ProbeModule.self) as! ProbeModule
      mod.armTimer(0) {
        liveTimerFired.value += 1
        liveFiredSem.signal()
      }
      let deadline = Date().addingTimeInterval(2)
      while liveTimerFired.value == 0 && Date() < deadline {
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
      }
    }
    await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
      DispatchQueue.global(qos: .utility).async {
        check(liveFiredSem.wait(timeout: .now() + 5) == .success, "live timer positive control did not fire")
        cont.resume()
      }
    }
    await MainActor.run { AppModuleHost.detach(from: liveBridge) }
    check(liveTimerFired.value == 1, "live timer positive control mismatch")

    let revTimerCtx = ExactBackgroundWakeContext()
    let revTimerBridge = ExactBackgroundLocalBridge(wake: revTimerCtx)!
    let revCheckedSem = DispatchSemaphore(value: 0)
    await MainActor.run {
      let host = AppModuleHost.owned(by: revTimerBridge)
      host.contextLive = { [weak revTimerBridge] in
        let ok = !(revTimerBridge?.isRevoked ?? true)
        if !ok {
          revokedLiveChecks.value += 1
          revCheckedSem.signal()
        }
        return ok
      }
      let mod = host.module(ProbeModule.self) as! ProbeModule
      mod.armTimer(0) { revokedTimerFired.value += 1 }
      revTimerCtx.revokeWithoutHooks()
      let deadline = Date().addingTimeInterval(2)
      while revokedLiveChecks.value == 0 && Date() < deadline {
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005))
      }
    }
    await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
      DispatchQueue.global(qos: .utility).async {
        check(revCheckedSem.wait(timeout: .now() + 5) == .success, "revoked timer did not consult isLive before detach")
        cont.resume()
      }
    }
    await MainActor.run { AppModuleHost.detach(from: revTimerBridge) }
    check(revokedTimerFired.value == 0 && revokedLiveChecks.value > 0, "revoked timer fired or never consulted isLive")
    print("BG_MOD_PROBE_OK")
  }
}
"#;
    let host_path = dir.join("BackgroundHost.swift");
    let mod_path = dir.join("BackgroundModules.swift");
    let sdk_path = dir.join("ExactSDK.swift");
    let app_mod_path = dir.join("ExactAppModules.swift");
    let sup_path = dir.join("Support.swift");
    let prb_path = dir.join("Probe.swift");
    let bin = dir.join("probe");
    fs::write(&host_path, &host_src).unwrap();
    fs::write(&mod_path, &mod_src).unwrap();
    fs::write(&sdk_path, &sdk_src).unwrap();
    fs::write(&app_mod_path, &app_mod_src).unwrap();
    fs::write(&sup_path, support).unwrap();
    fs::write(&prb_path, probe).unwrap();
    let em_lib = dir.join("libExactModules.a");
    let em_mod = dir.join("ExactModules.swiftmodule");
    let build_em = std::process::Command::new("swiftc")
        .args([
            "-parse-as-library",
            "-swift-version",
            "6",
            "-module-name",
            "ExactModules",
            "-emit-library",
            "-static",
            "-emit-module",
            "-emit-module-path",
        ])
        .arg(&em_mod)
        .arg(root().join("modules/apple-runtime/ExactModules.swift"))
        .arg("-o")
        .arg(&em_lib)
        .output()
        .unwrap();
    assert!(
        build_em.status.success(),
        "compile ExactModules failed:\n{}",
        String::from_utf8_lossy(&build_em.stderr)
    );
    let comp = std::process::Command::new("swiftc")
        .args(["-swift-version", "5", "-warnings-as-errors", "-I"])
        .arg(&dir)
        .arg("-L")
        .arg(&dir)
        .arg("-lExactModules")
        .arg("-o")
        .arg(&bin)
        .arg(&app_mod_path)
        .arg(&sdk_path)
        .arg(root().join("apple/native-views/NativeProviders.swift"))
        .arg(&host_path)
        .arg(&mod_path)
        .arg(&sup_path)
        .arg(&prb_path)
        .output()
        .unwrap();
    assert!(
        comp.status.success(),
        "compile BackgroundModules probe failed:\n{}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = std::process::Command::new(&bin).output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "BackgroundModules probe failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn background_tasks_select_on_per_app_standalone_products_and_refuse_shared_or_non_standalone() {
    use crate::build::core_product::{Own, Selected};
    use crate::build::BuildAction;

    let plain = contract::compile("component App:\n  view:\n    text \"Hi\"\n").unwrap();
    let manifest = serde_json::json!({
        "background_tasks": [{ "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" }]
    });
    for action in [
        BuildAction::Link,
        BuildAction::LinkOwn(Own::Core),
        BuildAction::LinkOwn(Own::Tier2),
    ] {
        let mut sel = Selected::of(&action);
        sel.select_app_providers(&plain, &manifest, true).unwrap();
        assert!(sel.background_tasks);
    }

    for (action, standalone) in [
        (BuildAction::LinkOwn(Own::Core), false),
        (BuildAction::LinkOwn(Own::DynamicCore), true),
        (BuildAction::LinkOwn(Own::Seed), true),
    ] {
        let mut sel = Selected::of(&action);
        let err = sel
            .select_app_providers(&plain, &manifest, standalone)
            .unwrap_err();
        assert!(err.contains("per-app standalone"), "{err}");
    }

    let mut plain_sel = Selected::of(&BuildAction::LinkOwn(Own::Core));
    plain_sel
        .select_app_providers(&plain, &serde_json::Value::Null, true)
        .unwrap();
    assert!(!plain_sel.background_tasks);
}

#[test]
fn invalid_duplicate_unsupported_or_unlinked_handlers_are_refused() {
    let plan = sample_plan();
    let valid_ibc = valid_sample_ibc();
    let make = |json: serde_json::Value| {
        let mut m = contract::Manifest::default();
        m.json = json;
        m
    };
    let check_err = |json: serde_json::Value, ibc: Option<&[u8]>, delivery: bool, needle: &str| {
        let err = prepare("com.example.dash", &make(json), &plan, ibc, delivery)
            .unwrap_err()
            .to_string();
        assert!(err.contains(needle), "expected {needle:?} in {err:?}");
    };

    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "bad id", "kind": "refresh", "handler": "refreshVehicle" }] }),
        Some(&valid_ibc),
        false,
        "ASCII labels",
    );
    check_err(
        serde_json::json!({
            "background_tasks": [
                { "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" },
                { "id": "vehicle", "kind": "refresh", "handler": "refreshWeather" }
            ]
        }),
        Some(&valid_ibc),
        false,
        "duplicate background task id",
    );
    check_err(
        serde_json::json!({
            "background_tasks": [{
                "id": "vehicle",
                "kind": "refresh",
                "handler": "refreshVehicle",
                "constraints": { "ios": { "requiresExternalPower": true } }
            }]
        }),
        Some(&valid_ibc),
        false,
        "requiresExternalPower",
    );

    let valid = serde_json::json!({
        "background_tasks": [{ "id": "vehicle", "kind": "refresh", "handler": "refreshVehicle" }]
    });
    check_err(valid.clone(), None, false, "bundled app bytecode");
    check_err(valid.clone(), Some(&[]), false, "export verification");
    check_err(
        valid.clone(),
        Some(b"not-valid-ibc"),
        false,
        "export verification",
    );
    let missing_export_ibc = sample_ibc("export function otherFn() { return true; }");
    check_err(
        valid.clone(),
        Some(&missing_export_ibc),
        false,
        "export verification",
    );
    check_err(valid, Some(&valid_ibc), true, "over-the-air delivery");
    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "v", "kind": "refresh", "handler": "notDeclared" }] }),
        Some(&valid_ibc),
        false,
        "not a declared Contract app source",
    );
    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "v", "kind": "refresh", "handler": "withParam" }] }),
        Some(&valid_ibc),
        false,
        "parameter",
    );
    check_err(
        serde_json::json!({ "background_tasks": [{ "id": "v", "kind": "refresh", "handler": "returnsRecord" }] }),
        Some(&valid_ibc),
        false,
        "Record",
    );
}

#[test]
fn adapter_preserves_missing_compiler_diagnostic() {
    use std::process::Command;

    const CHILD: &str = "EXACT_TEST_MISSING_COMPILER";
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path();
    if std::env::var_os(CHILD).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "adapter_preserves_missing_compiler_diagnostic",
                "--nocapture",
            ])
            .env("EXACT_APPLE_TOOLS", out)
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
        return;
    }
    let error = crate::build::clipboard::attach(
        out,
        "missing",
        "arm64-apple-ios17.0",
        out,
        &mut Vec::new(),
        None,
    )
    .unwrap_err();
    let crate::Failure::Environment(message) = error else {
        panic!("unexpected adapter failure: {error:?}");
    };
    let missing = Command::new(out.join("xcrun")).output().unwrap_err();
    assert_eq!(
        message,
        format!("cannot start xcrun: {missing}; install the pinned toolchain and the Xcode SDK")
    );
}
