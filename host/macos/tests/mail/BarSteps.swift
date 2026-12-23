extension ExactMacAppDelegate {
  // Each step presses a control and names the toolbar items it leaves, or nil for no toolbar.
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    defer { window.orderOut(nil) }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > deadline {
          fatalError(
            "\(label), toolbar \(String(describing: labels())), ids \(host.testIds.values)")
        }
        window.layoutIfNeeded()
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func labels() -> [String]? {
      window.toolbar?.items.map { $0 is NSSearchToolbarItem ? "Search" : $0.label }
    }
    window.setContentSize(NSSize(width: 900, height: 600))
    window.becomeKey()
    for (index, (control, items)) in steps.enumerated() {
      let label = "step \(index), \(control)"
      if control == "back" {
        guard host.performNavigationBack() else { fatalError("\(label) was refused") }
      } else {
        until(label) { find(control) != nil }
        guard host.performAccessiblePress(find(control)!) else {
          fatalError("\(label) was refused")
        }
      }
      until("\(label) expects \(String(describing: items))") { labels() == items }
    }
  }
}
