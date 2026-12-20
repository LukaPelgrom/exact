extension SessionView {
  // An import can dismiss its own editor while UIKit still owes a scene acknowledgement.
  @MainActor func transferIbexImports(_ worker: UnsafeMutableRawPointer?) -> Bool {
    guard acknowledgement != nil, let session else { return false }
    return exact_mac_calls_transfer(worker, session)
  }

  @MainActor func dispatchIbexImports() { pumpAppModules() }
}
