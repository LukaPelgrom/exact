extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func search() -> NSSearchField? {
      window.toolbar?.items.lazy.compactMap { ($0 as? NSSearchToolbarItem)?.searchField }.first
    }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        if Date() > deadline { fatalError("\(label): \(search()?.stringValue ?? "no field")") }
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    // Each turn changes the placeholder, so the toolbar configures its search again.
    var turns = 0
    func turn() {
      guard host.performAccessiblePress(find("turn")!) else { fatalError("press turn") }
      turns += 1
      until("turn \(turns)") { search()?.placeholderString == "Find \(turns)" }
    }
    window.setContentSize(NSSize(width: 990, height: 688))
    until("search toolbar") { search()?.window === window && find("turn") != nil }
    guard let field = search(), let id = find("search") else { fatalError("missing search") }
    precondition(host.focusMacNodeById(id, notifyEngine: true))
    until("focus") { field.currentEditor() != nil }
    (field.currentEditor() as! NSTextView).insertText(
      "ab", replacementRange: NSRange(location: 0, length: 0))
    turn()
    precondition(search() === field && field.currentEditor()?.string == "ab", "during the edit")
    precondition(window.makeFirstResponder(host))
    turn()
    precondition(search() === field && field.stringValue == "ab", "after the edit")
  }
}
