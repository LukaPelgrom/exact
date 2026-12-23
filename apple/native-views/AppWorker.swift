import Foundation

extension Data {
  func withCarrierBytes<T>(_ body: (UnsafePointer<UInt8>?, Int) -> T) -> T {
    withUnsafeBytes { body($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
  }
}

protocol AppWorkerOwner: AnyObject {
  @MainActor func workerDidWake(_ wake: AppWorker.Wake, refused: Bool)
}

class AppWorker {
  // Rust keeps the wake target through the last post. A queued post must still
  // match the worker attached to the owner when the main thread handles it.
  final class Wake: @unchecked Sendable {
    weak var owner: AppWorkerOwner?

    func schedule(_ refused: Bool) {
      DispatchQueue.main.async { [self] in owner?.workerDidWake(self, refused: refused) }
    }
  }

  let wake: Wake
  let raw: UnsafeMutableRawPointer

  init?(owner: AppWorkerOwner, plan: UnsafeBufferPointer<UInt8>, ibc: Data, library: String? = nil)
  {
    let wake = Wake()
    wake.owner = owner
    self.wake = wake
    let handle = ibc.withCarrierBytes {
      exact_mac_calls_start(
        plan.baseAddress, plan.count, $0, $1, library, Unmanaged.passRetained(wake).toOpaque(),
        { context, refused in
          if let context {
            Unmanaged<Wake>.fromOpaque(context).takeUnretainedValue().schedule(refused)
          }
        },
        { context in
          if let context { Unmanaged<Wake>.fromOpaque(context).release() }
        })
    }
    guard let raw = handle.flatMap(installIbexHTTP) else { return nil }
    self.raw = raw
  }

  deinit { exact_mac_calls_close(raw) }
}
