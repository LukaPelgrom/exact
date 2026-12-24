extension ExactMacAppDelegate {
  /// No page has a `head` title and the app selects no navigation chrome.
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing app") }
    func until(_ label: String, _ subtitle: String, _ shown: () -> NSWindow?) {
      let limit = Date().addingTimeInterval(8)
      while shown()?.subtitle != subtitle {
        if Date() > limit { fatalError("\(label): '\(shown()?.subtitle ?? "no window")'") }
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String) {
      guard let id = host.testIds.first(where: { $0.value == name })?.key,
        host.performAccessiblePress(id)
      else { fatalError("cannot press \(name)") }
    }
    until("opening", "12 due") { window }
    precondition(!macosHasSceneAdmission && !macosHasNavChrome && window.title == "Study Cards")
    press("review")
    until("review", "11 due") { window }
    press("note")
    until("a pressable title in a sheet", "11 left") { host.routeSheets.front }
    press("again")
    until("a change in the sheet", "10 left") { host.routeSheets.front }
    until("the page behind it", "10 due") { window }
  }
}
