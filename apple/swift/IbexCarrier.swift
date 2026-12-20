import Dispatch
import Foundation
import ObjectiveC

extension Data {
  fileprivate func withCarrierBytes<T>(_ body: (UnsafePointer<UInt8>?, Int) -> T) -> T {
    withUnsafeBytes { body($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
  }
}

/// One app worker per session. Only the owner can deliver its replies (LLP 1208, P14).
public final class IbexCarrierHost: @unchecked Sendable {
  // Delivery can replace the worker off main. Never lend its pointer across the lock.
  private let lock = NSLock()
  private var worker: UnsafeMutableRawPointer?
  private var wake: Wake?
  private weak var owner: SessionView?

  private final class Wake: @unchecked Sendable {
    weak var carrier: IbexCarrierHost?

    func schedule(_ refused: Bool) {
      DispatchQueue.main.async { [self] in
        guard let carrier, let owner = carrier.owner,
          IbexCarrierHost.attached(to: owner) === carrier
        else { return }
        let pending = carrier.lock.withLock { () -> Bool? in
          guard carrier.wake === self else { return nil }
          return !refused && owner.transferIbexImports(carrier.worker)
        }
        guard let pending else { return }
        if refused { return owner.refuse("Cannot run the bundled app bytecode") }
        if pending { owner.dispatchIbexImports() }
        owner.take()
      }
    }
  }

  private static let key = unsafeBitCast(IbexCarrierHost.self, to: UnsafeRawPointer.self)

  public static func attached(to owner: AnyObject) -> IbexCarrierHost? {
    objc_getAssociatedObject(owner, key) as? IbexCarrierHost
  }

  public static func attach(_ carrier: IbexCarrierHost?, to owner: AnyObject) {
    if let existing = attached(to: owner), existing !== carrier { existing.close() }
    carrier?.owner = owner as? SessionView
    objc_setAssociatedObject(owner, key, carrier, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  public static func detach(from owner: AnyObject) {
    attach(nil, to: owner)
  }

  public init(plan: Data, ibc: Data) {
    source = (plan, ibc)
  }

  public static func loadBundled(plan: Data) -> IbexCarrierHost? {
    guard let url = Bundle.main.url(forResource: "app", withExtension: "ibc"),
      let ibc = try? Data(contentsOf: url)
    else { return nil }
    return IbexCarrierHost(plan: plan, ibc: ibc)
  }

  @MainActor func pump(_ session: UnsafeMutableRawPointer) -> Bool {
    lock.withLock {
      if worker == nil, let source { startWorker(source.plan, source.ibc) }
      guard let worker else { return false }
      return exact_mac_calls_pump(worker, session)
    }
  }

  private func startWorker(_ plan: Data, _ ibc: Data) {
    let wake = Wake()
    wake.carrier = self
    self.wake = wake
    worker = plan.withCarrierBytes { planBytes, planCount in
      ibc.withCarrierBytes {
        exact_mac_calls_start(
          planBytes, planCount, $0, $1, nil, Unmanaged.passRetained(wake).toOpaque(),
          { context, refused in
            if let context {
              Unmanaged<Wake>.fromOpaque(context).takeUnretainedValue().schedule(refused)
            }
          },
          { context in
            if let context { Unmanaged<Wake>.fromOpaque(context).release() }
          })
      }
    }
  }

  public func reload(plan: Data, ibc: Data) {
    replace((plan, ibc))
  }

  public func close() { replace(nil) }

  private func replace(_ next: (Data, Data)?) {
    queue.sync {
      lock.withLock {
        if let worker { exact_mac_calls_close(worker) }
        worker = nil
        wake = nil
        source = next
      }
      if let raw { exact_ibex_carrier_free(raw) }
      raw = nil
    }
  }

  deinit {
    if let worker { exact_mac_calls_close(worker) }
    if let raw { exact_ibex_carrier_free(raw) }
  }

  // Direct callers open their own handle on first use. A session never opens a second VM.
  private let queue = DispatchQueue(label: "Exact IbexCarrier")
  private var raw: UnsafeMutableRawPointer?
  private var source: (plan: Data, ibc: Data)?

  public func callSync(_ source: String, args: Data) throws -> Data {
    try queue.sync { try invoke(source, args: args) }
  }

  public func call(
    _ source: String,
    args: Data,
    completion: @escaping @Sendable (Result<Data, Error>) -> Void
  ) {
    queue.async { [self] in
      let outcome = Result { try invoke(source, args: args) }
      DispatchQueue.main.async { completion(outcome) }
    }
  }

  private func invoke(_ source: String, args: Data) throws -> Data {
    func failure(_ code: Int, _ message: String) -> NSError {
      NSError(
        domain: "ExactIbexCarrier", code: code, userInfo: [NSLocalizedDescriptionKey: message])
    }
    if raw == nil, let bytes = self.source {
      raw = bytes.plan.withCarrierBytes { plan, count in
        bytes.ibc.withCarrierBytes { exact_ibex_carrier_create(plan, count, $0, $1) }
      }
    }
    guard let handle = raw else { throw failure(1, "ibex carrier is closed") }
    var outPtr: UnsafePointer<UInt8>?
    var outLen = 0
    var srcCopy = source
    let ok = srcCopy.withUTF8 { src -> Bool in
      args.withCarrierBytes { bytes, count in
        exact_ibex_carrier_call(handle, src.baseAddress, src.count, bytes, count, &outPtr, &outLen)
      }
    }
    if ok {
      if let outPtr, outLen > 0 { return Data(bytes: outPtr, count: outLen) }
      return Data()
    }
    var errLen = 0
    let errPtr = exact_ibex_carrier_error(handle, &errLen)
    let msg =
      errPtr.map { String(decoding: UnsafeBufferPointer(start: $0, count: errLen), as: UTF8.self) }
      ?? "ibex carrier call failed"
    throw failure(2, msg)
  }
}
