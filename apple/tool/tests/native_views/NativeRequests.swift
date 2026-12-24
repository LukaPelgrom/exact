import AppKit

@MainActor final class SessionView: NSView {
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var streamChecks = 0
  func take() { fatalError("reply after retirement") }
}

func exact_app_modules_take(
  _ session: UnsafeMutableRawPointer, _ owner: UnsafeMutableRawPointer,
  _ activated: Bool,
  _ issue: (
    UnsafeMutableRawPointer?, UInt64, UInt64, UInt64, UInt64, Bool, UInt32, UInt32,
    UnsafePointer<UInt8>?, Int, UnsafePointer<UInt8>?, Int
  ) -> Void,
  _ cancel: (UnsafeMutableRawPointer?, UInt64) -> Void
) {
  let args: StaticString = #"{"default":"retired"}"#
  let calls: [(UInt64, StaticString)] = [(42, "local/one.read"), (43, "local/one.words")]
  for (id, name) in calls {
    issue(
      owner, id, 1, 1, 1, false, 0, 0, name.utf8Start, name.utf8CodeUnitCount,
      args.utf8Start, args.utf8CodeUnitCount)
  }
}

@MainActor func exact_app_modules_live(_ session: UnsafeMutableRawPointer, _ id: UInt64) -> Bool {
  // The read retires before invocation. The stream retires after it starts,
  // before the engine has sent the host a cancellation.
  guard id == 43 else { return false }
  let view = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  view.streamChecks += 1
  return view.streamChecks == 1
}

func exact_app_modules_publish(
  _ session: UnsafeMutableRawPointer, _ id: UInt64, _ data: UnsafePointer<UInt8>?, _ size: Int
) -> Bool {
  fatalError("published to a retired request")
}

func exact_app_modules_reply(
  _ session: UnsafeMutableRawPointer, _ id: UInt64, _ ok: Bool,
  _ data: UnsafePointer<UInt8>?, _ size: Int
) -> Bool {
  precondition(id == 43 && !ok, "late reply")
  return false
}

@MainActor func verifyRequestRetirement() async {
  let view = SessionView()
  view.pumpAppModules()
  let host = AppModuleHost.attached(to: view)!
  precondition(host.requests.count == 2)
  for request in host.requests.values { await request.value }
  precondition(host.requests.isEmpty && view.streamChecks >= 2)
  AppModuleHost.detach(from: view)
}
