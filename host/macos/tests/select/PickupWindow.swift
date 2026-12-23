extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, let scene = host.snapshot,
      let control = host.views.values.compactMap({ $0 as? SceneSelectView }).first,
      let lock = scene.order.first(where: { scene.name($0) == "Lock" }),
      let swap = scene.order.first(where: { scene.name($0) == "Swap keys" }),
      let hours = scene.order.first(where: { scene.name($0) == "Hours" })
    else { fatalError("missing pickup controls") }
    window.layoutIfNeeded()
    let popup = control.popup
    func check(_ row: Int, _ value: String) {
      let expected = "Destination " + value
      guard popup.indexOfSelectedItem == row,
        scene.order.contains(where: { scene.text($0).utf8.elementsEqual(expected.utf8) })
      else {
        fatalError(
          "expected row \(row) with key \(Array(value.utf8)), got row \(popup.indexOfSelectedItem)")
      }
    }
    func choose(_ row: Int) {
      popup.selectItem(at: row)
      precondition(popup.sendAction(popup.action, to: popup.target))
    }
    let titles = ["Library", "Library", "Park closed", "No pickup", "Museum", "A", "B"]
    guard popup.itemTitles == titles else {
      fatalError("expected all pickup locations, got \(popup.itemTitles)")
    }
    check(1, "east")
    guard popup.accessibilityLabel() == "Pickup" else { fatalError("missing pickup label") }
    host.rebuildKeyViewLoopIfNeeded()
    if popup.acceptsFirstResponder && host.nextKeyView !== popup {
      fatalError("the pop-up must be in the key loop")
    }
    var enabledWrites = 0
    let observation = popup.observe(\.isEnabled) { _, _ in enabledWrites += 1 }
    control.configure(host, control.nodeId, scene, false, "Pickup", "pickup")
    guard enabledWrites == 0 else { fatalError("unchanged selection rewrote the enabled state") }
    precondition(host.performAccessiblePress(lock))
    observation.invalidate()
    guard enabledWrites == 1 && !popup.isEnabled else {
      fatalError("locking the pop-up produced \(enabledWrites) enabled state changes")
    }
    host.rebuildKeyViewLoopIfNeeded()
    guard host.nextKeyView !== popup, !control.selectValueFromScript("west") else {
      fatalError("disabled pop-up still accepts keyboard navigation or selection")
    }
    precondition(host.performAccessiblePress(lock))
    host.rebuildKeyViewLoopIfNeeded()
    if popup.acceptsFirstResponder && host.nextKeyView !== popup {
      fatalError("missing pop-up after unlocking")
    }
    popup.menu?.update()
    precondition(popup.item(at: 2)?.isEnabled == false)
    precondition(!control.selectValueFromScript("park"))
    precondition(!control.selectValueFromScript("Museum"))
    check(1, "east")
    let decomposed = "\u{304b}\u{3099}"
    precondition(control.selectValueFromScript(decomposed))
    check(6, decomposed)
    precondition(host.performAccessiblePress(swap))
    check(5, decomposed)
    choose(6)
    check(6, "\u{304c}")
    choose(3)
    check(3, "")
    choose(0)
    check(0, "west")
    choose(1)
    check(1, "east")
    precondition(host.performAccessiblePress(hours))
    guard popup.item(at: 2)?.title == "Park open", popup.item(at: 2)?.isEnabled == true else {
      fatalError("the menu did not follow the new hours")
    }
    guard control.selectValueFromScript("Museum") else { fatalError("museum still disabled") }
    check(4, "Museum")
    choose(2)
    check(2, "park")
    precondition(host.performAccessiblePress(hours))
    precondition(popup.item(at: 2)?.isEnabled == false)
    check(2, "park")
    let original = host.session
    for _ in 0..<2 {
      window.performClose(nil)
      guard !applicationShouldTerminateAfterLastWindowClosed(NSApp),
        NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: false) == false,
        NSApp.delegate?.applicationShouldHandleReopen?(NSApp, hasVisibleWindows: false) == true,
        sessionView === host, !host.retired, original != nil, host.session == original
      else { fatalError("close and Dock reopen lost the pickup session") }
      check(2, "park")
    }
    guard applicationShouldTerminate(NSApp) == .terminateNow else { fatalError("Quit refused") }
    print("Checked two close and reopen cycles with the selected pickup and Quit")
  }
}
