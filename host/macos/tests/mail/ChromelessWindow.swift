extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func labels(_ window: NSWindow) -> [String]? { window.toolbar?.items.map(\.label) }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > deadline {
          fatalError(
            "waiting for \(label), toolbar \(String(describing: labels(window))), band \(band()), content \(host.frame.size)"
          )
        }
        window.layoutIfNeeded()
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func press(_ name: String) { precondition(host.performAccessiblePress(find(name)!), name) }
    func back(_ window: NSWindow) {
      let key = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: "[",
        charactersIgnoringModifiers: "[", isARepeat: false, keyCode: 33)!
      precondition(window.performKeyEquivalent(with: key), "⌘[ did not go back")
    }
    func band() -> CGFloat { window.frame.height - window.contentLayoutRect.height }
    window.becomeKey()
    until("home") { find("open-plain") != nil }
    let frame = window.frame
    let content = host.frame.size
    let title = band()
    func checkBare(_ label: String) {
      until(label) { window.toolbar == nil }
      guard window.frame.size == frame.size, host.frame.size == content, band() == title
      else { fatalError("\(label) resized the window \(window.frame), title band \(band())") }
    }
    checkBare("home without a toolbar")

    // A page that hides the bar has no Back item. The shortcut still leaves it.
    press("open-plain")
    until("plain page") { find("toggle") != nil }
    checkBare("plain page without a toolbar")
    back(window)
    until("home after Back") { find("toggle") == nil }
    checkBare("home after Back")

    // The page underneath keeps its own toolbar.
    press("open-tools")
    until("tools toolbar") { labels(window) == ["Back", "Refresh"] }
    let unified = band()
    precondition(unified > title && host.frame.size == content)
    press("tools-plain")
    until("plain page over tools") { find("toggle") != nil }
    checkBare("plain page over tools")
    back(window)
    until("restore the tools toolbar") { labels(window) == ["Back", "Refresh"] }
    precondition(band() == unified && host.frame.size == content)

    // The setting can change while its page is on top.
    press("tools-plain")
    until("plain page again") { find("toggle") != nil }
    checkBare("plain page again")
    press("toggle")
    until("show the bar") { labels(window) == ["Back", "Share"] }
    precondition(band() == unified && host.frame.size == content)
    press("toggle")
    checkBare("hide the bar")
    back(window)
    until("tools before the root") { labels(window) == ["Back", "Refresh"] }
    back(window)
    until("root") { find("tools-plain") == nil }
    checkBare("root")

    // A sheet applies the same rule to a page pushed inside it.
    press("open-compose")
    until("sheet") {
      host.routeSheets.front?.sheetParent === window && !host.routeSheets.transitioning
    }
    let sheet = host.routeSheets.front!
    press("open-step")
    until("step") { find("toggle-step") != nil && !host.routeSheets.transitioning }
    until("sheet without a toolbar") { sheet.toolbar == nil }
    press("toggle-step")
    until("sheet Back") { labels(sheet) == ["Back"] }
    press("toggle-step")
    until("hide sheet Back") { sheet.toolbar == nil }
    back(sheet)
    until("first sheet page") { find("toggle-step") == nil && find("open-step") != nil }
    back(sheet)
    until("dismiss the sheet") { sheet.sheetParent == nil && !host.routeSheets.transitioning }

    // Side by side, the detail decides whether the window shows Back.
    window.setContentSize(NSSize(width: 1100, height: content.height))
    press("open-plain")
    until("detail beside home") {
      guard let detail = find("toggle"), let home = find("open-plain") else { return false }
      return host.views[detail]?.isHiddenOrHasHiddenAncestor == false
        && host.views[home]?.isHiddenOrHasHiddenAncestor == false
    }
    until("detail without a toolbar") { window.toolbar == nil && band() == title }
    press("toggle")
    until("detail with its bar") { labels(window) == ["Back", "Share"] }
    press("toggle")
    until("detail hides its bar") { window.toolbar == nil && band() == title }
    back(window)
    until("home alone") { find("toggle") == nil }
  }
}
