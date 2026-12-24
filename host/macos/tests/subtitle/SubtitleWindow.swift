extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing app") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func count() -> String? { find("count").flatMap { host.snapshot?.text($0) } }
    func until(_ label: String, _ title: String, _ subtitle: String, _ ready: () -> Bool) {
      let limit = Date().addingTimeInterval(8)
      while !ready() || window.title != title || window.subtitle != subtitle {
        if Date() > limit {
          fatalError("\(label): '\(window.title)' '\(window.subtitle)', count \(count() ?? "-")")
        }
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String) {
      guard let id = find(name), host.performAccessiblePress(id) else {
        fatalError("cannot press \(name)")
      }
    }
    // The scene keeps the text as written. The title bar collapses its spaces as the page does.
    until("opening", "Travel", "12 due") { count() == " 12  due " }
    for width in [760.0, 320] {
      window.setContentSize(NSSize(width: width, height: 440))
      until("width \(width)", "Travel", "12 due") { host.bounds.width == width }
    }
    press("review")
    until("review", "Travel", "11 due") { true }
    press("settings")
    until("a header with no subtitle", "Settings", "") { find("late") != nil }
    press("late")
    until("a change on a covered page", "Settings", "") { count() == " 10  due " }
    press("back")
    until("back", "Travel", "10 due") { find("late") == nil }
    press("note")
    func untilSheet(_ subtitle: String, _ parent: String) {
      until("sheet \(host.routeSheets.front?.subtitle ?? "-")", "Travel", parent) {
        host.routeSheets.front?.title == "Note" && host.routeSheets.front?.subtitle == subtitle
      }
    }
    untilSheet("10 left", "10 due")
    press("again")
    untilSheet("9 left", "9 due")
    press("back")
    until("closed sheet", "Travel", "9 due") { host.routeSheets.front == nil }
    // This visit has no page, so the page before it stays in front.
    press("later")
    until("a visit with no page", "Travel", "9 due") {
      host.snapshot?.entries.last?.node == 0
    }
    press("review")
    until("a change under that visit", "Travel", "8 due") { true }
  }
}
