import BackgroundTasks
import ExactBackgroundAdapter
import ExactModules
import Foundation
import ObjectiveC
import UIKit

@MainActor private let backgroundHostKey = unsafeBitCast(
  ExactBackgroundAppHost.self, to: UnsafeRawPointer.self)

typealias ExactBackgroundInvoke =
  @Sendable (String, ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome

/// App-owned background task host attached to `AppDelegate` (`LLP 1266.003`, `P12`).
/// Never owned by a UI scene; zero process-wide mutable state.
final class ExactBackgroundAppHost: Sendable {
  let coordinator: ExactBackgroundCoordinator
  private let declarations: [String: ExactBackgroundTaskDeclaration]
  private let invokeHandler: ExactBackgroundInvoke

  init(
    coordinator: ExactBackgroundCoordinator,
    declarations: [ExactBackgroundTaskDeclaration],
    invokeHandler: @escaping ExactBackgroundInvoke
  ) {
    self.coordinator = coordinator
    self.declarations = Dictionary(uniqueKeysWithValues: declarations.map { ($0.id, $0) })
    self.invokeHandler = invokeHandler
  }

  func handler(for taskId: String) -> (any ExactBackgroundTaskHandler)? {
    declarations[taskId].map {
      ExactBundledBackgroundHandler(handlerName: $0.handler, invokeHandler: invokeHandler)
    }
  }
}

private struct ExactBundledBackgroundHandler: ExactBackgroundTaskHandler {
  let handlerName: String
  let invokeHandler: ExactBackgroundInvoke

  func run(context: ExactBackgroundWakeContext) -> ExactBackgroundHandlerOutcome {
    context.isAuthorized ? invokeHandler(handlerName, context) : .retry
  }
}

private func exactRegisterBGTaskSlot(_ slotId: String, launch: @escaping @Sendable (BGTask) -> Void)
  -> Bool
{
  let accepted = BGTaskScheduler.shared.register(
    forTaskWithIdentifier: slotId, using: nil, launchHandler: launch)
  if !accepted {
    NSLog(
      "Exact background slot %@ was refused. Rebuild the app so Info.plist lists it under BGTaskSchedulerPermittedIdentifiers.",
      slotId)
  }
  return accepted
}

@MainActor
func exactBackgroundHost(for app: AppDelegate) -> ExactBackgroundAppHost? {
  objc_getAssociatedObject(app, backgroundHostKey) as? ExactBackgroundAppHost
}

/// Selects the bundle-identifier prefix for declared physical `BGTaskScheduler` slots,
/// preferring `liveBundleId` and accepting an alternate prefix only when it uniquely
/// reproduces the `permitted` entries ending in a declared dot-delimited suffix.
func exactResolveBackgroundSlotPrefix(
  suffixes: [String], permitted: Set<String>?, liveBundleId: String?
) -> String {
  let live = liveBundleId.flatMap { $0.isEmpty ? nil : $0 }
  let unique = Set(suffixes)
  if let live, permitted.map({ p in unique.allSatisfy { p.contains("\(live).\($0)") } }) ?? true {
    return live
  }
  if let permitted, !unique.isEmpty {
    var (relevant, candidates): (Set<String>, Set<String>) = ([], [])
    for entry in permitted {
      for s in unique where entry.hasSuffix(".\(s)") {
        relevant.insert(entry)
        let prefix = String(entry.dropLast(s.count + 1))
        if !prefix.isEmpty { candidates.insert(prefix) }
      }
    }
    let matches = candidates.filter { p in Set(unique.map { "\(p).\($0)" }) == relevant }
    if matches.count == 1, let matched = matches.first { return matched }
  }
  return live ?? "exact.app"
}

/// Attaches the single app-owned `ExactBackgroundCoordinator` to `app`, registers every
/// declared physical `BGTaskScheduler` slot synchronously before scenes connect, and
/// dispatches pending-slot reconciliation off `@MainActor` (`LLP 1266.003` D2/D4).
@MainActor
@discardableResult
func exactStartBackgroundHost(
  _ app: AppDelegate,
  tasks: [(
    id: String, handler: String, slotSuffix: String, processing: Bool, requiresNetwork: Bool,
    requiresExternalPower: Bool
  )],
  invokeHandler: @escaping ExactBackgroundInvoke
) -> ExactBackgroundAppHost {
  if let existing = exactBackgroundHost(for: app) { return existing }
  let permitted =
    (Bundle.main.object(forInfoDictionaryKey: "BGTaskSchedulerPermittedIdentifiers") as? [String])
    .map(Set.init)
  let bundleId = exactResolveBackgroundSlotPrefix(
    suffixes: tasks.map(\.slotSuffix), permitted: permitted,
    liveBundleId: Bundle.main.bundleIdentifier
  )
  let declarations = tasks.map { task in
    ExactBackgroundTaskDeclaration(
      id: task.id,
      kind: task.processing ? .processing : .refresh,
      handler: task.handler,
      constraints: ExactBackgroundConstraints(
        network: task.requiresNetwork ? .connected : .any,
        charging: task.requiresExternalPower,
        requiresProcessing: task.processing
      ),
      slotIdentifier: "\(bundleId).\(task.slotSuffix)"
    )
  }
  let coordinator = ExactBackgroundCoordinator(
    store: ExactBackgroundFileRegistrationStore.canonicalApplicationSupport(),
    scheduler: BGTaskScheduler.shared,
    bundleId: bundleId,
    declarations: declarations,
    strictDeclarations: true
  )
  let host = ExactBackgroundAppHost(
    coordinator: coordinator, declarations: declarations, invokeHandler: invokeHandler)
  objc_setAssociatedObject(app, backgroundHostKey, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  _ = coordinator.registerDeclaredSlots(using: exactRegisterBGTaskSlot, reconcile: false) {
    host.handler(for: $0)
  }
  DispatchQueue.global(qos: .utility).async { coordinator.reconcilePendingSlots() }
  return host
}

/// Strictly decodes a canonical `exact_plan::Value` reply (`unit`, `bool`, or `string`)
/// returned by a bundled JS background handler. Fails closed to `.retry` for empty,
/// truncated, trailing-byte, unknown-tag, or non-matching replies.
func exactDecodeBackgroundReply(_ data: Data) -> ExactBackgroundHandlerOutcome {
  let bytes = [UInt8](data)
  guard !bytes.isEmpty else { return .retry }
  switch bytes[0] {
  case 3:
    return bytes.count == 1 ? .done : .retry
  case 1:
    guard bytes.count == 2 else { return .retry }
    return bytes[1] == 1 ? .done : .retry
  case 2:
    guard bytes.count >= 5 else { return .retry }
    let len =
      Int(bytes[1])
      | (Int(bytes[2]) << 8)
      | (Int(bytes[3]) << 16)
      | (Int(bytes[4]) << 24)
    guard len >= 0, bytes.count == 5 + len else { return .retry }
    guard let text = String(bytes: bytes[5..<(5 + len)], encoding: .utf8) else { return .retry }
    return text == "done" ? .done : .retry
  default:
    return .retry
  }
}

/// Runs a bundled JS background handler on a fresh Ibex carrier, logging errors and
/// decoding canonical `exact_plan::Value` replies fail-closed to `.retry`.
func exactRunBundledCarrier(
  _ handlerName: String,
  plan: Data,
  ibc: Data,
  invoke: (
    UnsafeMutableRawPointer, UnsafePointer<UInt8>?, Int, UnsafePointer<UInt8>?, Int,
    UnsafeMutablePointer<UnsafePointer<UInt8>?>, UnsafeMutablePointer<Int>
  ) -> Bool,
  stillAuthorized: () -> Bool = { true }
) -> ExactBackgroundHandlerOutcome {
  let handle = plan.withUnsafeBytes { p in
    ibc.withUnsafeBytes { b in
      exact_ibex_carrier_create(
        p.bindMemory(to: UInt8.self).baseAddress, p.count,
        b.bindMemory(to: UInt8.self).baseAddress, b.count
      )
    }
  }
  guard let handle else { return .retry }
  defer { exact_ibex_carrier_free(handle) }
  let emptyArgs = Data([6, 0, 0, 0, 0])
  var outPtr: UnsafePointer<UInt8>?
  var outLen = 0
  var nameCopy = handlerName
  let ok = nameCopy.withUTF8 { src in
    emptyArgs.withUnsafeBytes { argBuf in
      invoke(
        handle,
        src.baseAddress,
        src.count,
        argBuf.bindMemory(to: UInt8.self).baseAddress,
        argBuf.count,
        &outPtr,
        &outLen
      )
    }
  }
  guard ok, stillAuthorized() else {
    var errLen = 0
    if let errPtr = exact_ibex_carrier_error(handle, &errLen), errLen > 0 {
      let msg = String(decoding: UnsafeBufferPointer(start: errPtr, count: errLen), as: UTF8.self)
      NSLog("Exact background handler %@ failed: %@", handlerName, msg)
    }
    return .retry
  }
  let reply = (outPtr != nil && outLen > 0) ? Data(bytes: outPtr!, count: outLen) : Data()
  return exactDecodeBackgroundReply(reply)
}
