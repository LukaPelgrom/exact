extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("wrong session")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String? { find(name).flatMap { host.snapshot?.text($0) } }
    func until(_ ready: () -> Bool) {
      let limit = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > limit { fatalError("replacement events: \(text("edits") ?? "-")") }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    until { find("draft") != nil && macEditsSettled(host) }
    window.layoutIfNeeded()
    precondition(host.performAccessiblePress(find("replace")!))
    until { text("draft") == "xy" && macEditsSettled(host) }
    precondition(text("edits") == "x:xb:0:1;y:xy:1:2;", "events: \(text("edits") ?? "-")")
  }
}
