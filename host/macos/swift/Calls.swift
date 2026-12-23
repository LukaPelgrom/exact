import AppKit
import Foundation

extension SessionView: AppWorkerOwner {
  func workerDidWake(_ wake: AppWorker.Wake, refused: Bool) {
    guard let calls = callsStorage as? MacCalls, calls.wake === wake else { return }
    if refused && isPrimaryWindow { macDeliveryRefused() }
    take()
  }
}

final class MacCalls: AppWorker {
  var reviewing = false
  private var awaitingComposition = false

  static func start(_ host: SessionView, plan: Data, bytes: Data, library: String?) -> Bool {
    let worker = withDecodedPlanBytes(plan) {
      MacCalls(owner: host, plan: $0, ibc: bytes, library: library)
    }
    guard let worker else {
      host.presentRefusal("Cannot start the app worker. Check the bundled plan and app data.")
      return false
    }
    host.callsStorage = worker
    return true
  }

  func pump(_ host: SessionView) {
    guard !reviewing else { return }
    // Keep the original revision until marked text commits or is cancelled. A live
    // refresh during composition could otherwise stamp stale text with a new revision.
    if macWorkspaceComposing(host) {
      if !awaitingComposition {
        awaitingComposition = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self, weak host] in
          guard let self, let host, host.callsStorage === self else { return }
          self.awaitingComposition = false
          host.take()
        }
      }
      return
    }
    if let session = host.session, !pumpMacSessionCalls(raw, session) {
      host.presentRefusal("The app worker stopped. Reopen this window.")
    }
  }
}
