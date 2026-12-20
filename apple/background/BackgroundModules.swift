import ExactBackgroundAdapter
import ExactModules
import Foundation

/// Bridges one background wake's parked `local/*` `async` calls onto `@MainActor`
/// `invokeAppModule` with a wake-scoped `AppModuleHost`, headless `ExactSDKHost`,
/// and immediate revocation/expiration cancellation (`LLP 1266.003`, `LLP 1172.008.003`, `P12`).
final class ExactBackgroundLocalBridge: @unchecked Sendable {
  let raw: UnsafeMutableRawPointer
  let sessionId: UInt64
  private weak var wake: ExactBackgroundWakeContext?
  private let lock = NSLock()
  private var cancelled = false
  private var hostCreated = false
  private var detachScheduled = false
  private enum TaskSlot {
    case starting
    case running(Task<Void, Never>)
  }

  private let detachDone = DispatchSemaphore(value: 0)
  private var tasks: [UInt64: TaskSlot] = [:]

  init?(wake: ExactBackgroundWakeContext) {
    guard let raw = exact_ibex_local_bridge_create() else { return nil }
    self.raw = raw
    self.wake = wake
    self.sessionId = UInt64.random(in: 1...UInt64.max)
  }

  deinit {
    exact_ibex_local_bridge_free(raw)
  }

  var isRevoked: Bool {
    lock.withLock { cancelled } || (wake?.isExpired ?? true)
  }

  func start(id: UInt64, target: String, args: Data) {
    let accepted = lock.withLock { () -> Bool in
      if cancelled || (wake?.isExpired ?? true) { return false }
      tasks[id] = .starting
      return true
    }
    guard accepted else {
      retire(waitForHost: false)
      return
    }
    let task = Task { @MainActor [self] in
      defer { removeTask(id) }
      guard !isRevoked, let host = activeHost() else {
        retire(waitForHost: false)
        return
      }
      let callContext = CallContext(
        sessionId: sessionId,
        generation: 0,
        owner: 0,
        requestId: id,
        origin: .app,
        userActivation: false,
        foreground: false
      )
      let services = host.services as? ExactSDKHost ?? ExactSDKHost()
      host.services = services
      let live: () -> Bool = { [weak self, weak host] in
        guard let self, let host, !self.isRevoked,
          AppModuleHost.attached(to: self) === host
        else { return false }
        return true
      }
      services.begin(callContext, live: live)
      defer { services.retire(id) }
      guard !isRevoked else {
        retire(waitForHost: false)
        return
      }
      do {
        let reply = try await invokeAppModule(host, target, callContext, args)
        guard !isRevoked else {
          retire(waitForHost: false)
          return
        }
        if Task.isCancelled {
          complete(id: id, ok: false, body: Data("operation cancelled".utf8))
        } else {
          complete(id: id, ok: true, body: reply)
        }
      } catch {
        guard !isRevoked else {
          retire(waitForHost: false)
          return
        }
        complete(id: id, ok: false, body: Data(exactModuleErrorMessage(error).utf8))
      }
    }
    let shouldCancel = lock.withLock { () -> Bool in
      if cancelled { return true }
      if tasks[id] != nil {
        tasks[id] = .running(task)
      }
      return false
    }
    if shouldCancel {
      DispatchQueue.global(qos: .utility).async { task.cancel() }
    }
  }

  func retire(waitForHost: Bool) {
    let (signalRust, running, needsDetach, hasHost): (Bool, [Task<Void, Never>], Bool, Bool) =
      lock.withLock {
        let firstCancel = !cancelled
        cancelled = true
        let pending: [Task<Void, Never>] = tasks.values.compactMap {
          if case .running(let task) = $0 { return task }
          return nil
        }
        tasks.removeAll()
        let schedule = hostCreated && !detachScheduled
        if schedule { detachScheduled = true }
        return (firstCancel, pending, schedule, hostCreated)
      }
    if signalRust {
      exact_ibex_local_bridge_cancel(raw)
    }
    if needsDetach {
      Task { @MainActor [self] in
        closeHost()
        detachDone.signal()
      }
    }
    for task in running {
      DispatchQueue.global(qos: .utility).async { task.cancel() }
    }
    if waitForHost && hasHost {
      _ = detachDone.wait(timeout: .now() + .milliseconds(250))
    }
  }

  private func removeTask(_ id: UInt64) {
    lock.withLock { _ = tasks.removeValue(forKey: id) }
  }

  private func complete(id: UInt64, ok: Bool, body: Data) {
    body.withUnsafeBytes { buf in
      exact_ibex_local_bridge_complete(
        raw, id, ok, buf.bindMemory(to: UInt8.self).baseAddress, buf.count)
    }
  }

  @MainActor private func activeHost() -> AppModuleHost? {
    let allowed = lock.withLock { () -> Bool in
      if cancelled || (wake?.isExpired ?? true) { return false }
      hostCreated = true
      return true
    }
    guard allowed else { return nil }
    let host = AppModuleHost.owned(by: self)
    if host.contextLive == nil {
      host.contextLive = { [weak self] in
        guard let self else { return false }
        return !self.isRevoked
      }
    }
    return host
  }

  @MainActor private func closeHost() {
    AppModuleHost.detach(from: self)
  }
}

private func exactModuleErrorMessage(_ error: Error) -> String {
  guard let callError = error as? ModuleCallError else { return error.localizedDescription }
  switch callError {
  case .invalidArgument(let field, let detail): return "\(field): \(detail)"
  case .busy(let resource): return "busy: \(resource)"
  case .staleLease: return "stale lease"
  case .reentrancyError(let detail): return detail
  case .cancelled: return "operation cancelled"
  case .declaredRefusal(let reason): return reason
  case .grantDenied(let capability): return "grant denied: \(capability)"
  case .custom(_, let message): return message
  @unknown default: return String(describing: callError)
  }
}

/// Runs a bundled JS background handler off the main thread while servicing parked
/// `local/*` `async` operations through `invokeAppModule` and cancelling on wake expiration.
func exactInvokeBackgroundHandlerWithModules(
  _ handlerName: String,
  _ context: ExactBackgroundWakeContext,
  plan: Data,
  ibc: Data
) -> ExactBackgroundHandlerOutcome {
  guard !Thread.isMainThread else {
    NSLog("Exact background handler %@ refused: must run off the main thread", handlerName)
    return .retry
  }
  guard let bridge = ExactBackgroundLocalBridge(wake: context) else { return .retry }
  context.onExpire { [bridge] in bridge.retire(waitForHost: false) }
  defer { bridge.retire(waitForHost: !context.isExpired) }
  guard context.isAuthorized else { return .retry }
  return withExtendedLifetime(bridge) {
    let rawBridge = Unmanaged.passUnretained(bridge).toOpaque()
    return exactRunBundledCarrier(
      handlerName,
      plan: plan,
      ibc: ibc,
      invoke: { handle, src, srcLen, argPtr, argLen, outPtr, outLen in
        exact_ibex_carrier_call_local(
          handle, bridge.raw, src, srcLen, argPtr, argLen, rawBridge,
          { rawCtx, requestId, targetPtr, targetLen, argsPtr, argsLen in
            guard let rawCtx, let targetPtr else { return }
            let target = String(
              decoding: UnsafeBufferPointer(start: targetPtr, count: targetLen),
              as: UTF8.self
            )
            let args =
              (argsPtr != nil && argsLen > 0) ? Data(bytes: argsPtr!, count: argsLen) : Data()
            Unmanaged<ExactBackgroundLocalBridge>
              .fromOpaque(rawCtx)
              .takeUnretainedValue()
              .start(id: requestId, target: target, args: args)
          },
          outPtr, outLen
        )
      },
      stillAuthorized: { context.isAuthorized }
    )
  }
}
