extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let host = sessionView, let window else { fatalError("missing window") }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(15)
      while !ready() {
        guard Date() < deadline else { fatalError("waiting for \(label) \(host.sessionError())") }
        _ = RunLoop.main.run(mode: .default, before: deadline)
      }
    }
    func find(_ name: String) -> UInt32 {
      guard let id = host.testIds.first(where: { $0.value == name })?.key else { fatalError(name) }
      return id
    }
    until("first frame") { host.firstFrameTime != nil }
    guard let dialogs = host.dialogHostStorage as? MacDialogHost else { fatalError("no dialogs") }
    let button = host.views[find("b")]!
    let link = host.views[find("helpa")]!
    func key(_ window: NSWindow, _ text: String = "\u{1B}", _ code: UInt16 = 53) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: text,
        charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)!
    }
    func hover(_ view: NSView) {
      let point = NSPoint(x: view.bounds.midX, y: view.bounds.midY)
      host.updatePointerTarget(windowPoint: view.convert(point, to: nil))
    }
    func shown(_ label: String, at anchor: NSView) {
      let id = find("tip" + label)
      until("anchored hint " + label) {
        guard dialogs.isOpenDialog(id), let content = host.views[id], !content.isHidden,
          let panel = content.window, let owner = anchor.window, panel !== owner, panel.isVisible
        else { return false }
        let rect = owner.convertToScreen(anchor.convert(anchor.bounds, to: nil))
        return panel.frame.minX <= rect.midX && panel.frame.maxX >= rect.midX
      }
      precondition(macInputWindow(host) === anchor.window)
    }
    func delayed(_ seconds: Double, _ arm: () -> Void) {
      let before = Date()
      arm()
      guard let timer = host.interest.timer, timer.isValid else { fatalError("missing delay") }
      let start = timer.fireDate.addingTimeInterval(-seconds)
      precondition(
        start >= before.addingTimeInterval(-0.001) && start <= Date().addingTimeInterval(0.001))
    }
    // Each window fixture runs with its own preferences directory.
    UserDefaults.standard.set(350, forKey: "NSInitialToolTipDelay")
    hover(link)
    host.leavePointer()
    delayed(0.2) { hover(button) }
    window.sendEvent(key(window))
    precondition(host.interest.timer == nil)
    host.leavePointer()
    hover(button)
    precondition(dialogs.openDialogIds.isEmpty)
    shown("b", at: button)
    precondition(appOpenDialogsCount(host) == 0)
    precondition(host.dispatchMacKeyEvent(key(window, "a", 0)))
    until("key outside hint") { host.snapshot?.text(find("typed")) == "a" }
    host.leavePointer()
    precondition(dialogs.openDialogIds.isEmpty && dialogs.presentedCount == 1)
    delayed(0.35) { precondition(window.makeFirstResponder(link)) }
    shown("a", at: link)
    window.sendEvent(key(window))
    until("Escape") { dialogs.openDialogIds.isEmpty }
    precondition(window.firstResponder === link)
    precondition(window.makeFirstResponder(button))
    shown("b", at: button)
    precondition(window.makeFirstResponder(host))
    until("focus loss") { dialogs.openDialogIds.isEmpty }
    precondition(window.makeFirstResponder(button))
    shown("b", at: button)
    precondition(host.performAccessiblePress(find("b")))
    until("press") { host.snapshot?.text(find("saves")) == "1" }
    precondition(dialogs.openDialogIds.isEmpty)
    host.leavePointer()

    func focusSheet(_ opener: String, _ name: String) -> NSWindow {
      precondition(host.performAccessiblePress(find(opener)))
      until(name) { macInputWindow(host)?.sheetParent === window }
      let sheet = macInputWindow(host)!
      let target = host.views[find(name + "Button")]!
      precondition(sheet.makeFirstResponder(nil))
      let point = NSPoint(x: target.bounds.midX, y: target.bounds.midY)
      let event = NSEvent.mouseEvent(
        with: .mouseMoved, location: target.convert(point, to: nil), modifierFlags: [],
        timestamp: 0, windowNumber: sheet.windowNumber, context: nil, eventNumber: 0,
        clickCount: 0, pressure: 0)!
      delayed(0.2) { host.mouseMoved(with: event) }
      precondition(sheet.contentView!.trackingAreas.contains { $0.owner === host })
      shown(name, at: target)
      host.leavePointer()
      until("leave " + name) { host.interest.shown == nil }
      precondition(sheet.makeFirstResponder(target))
      shown(name, at: target)
      sheet.sendEvent(key(sheet))
      until("dismiss hint in " + name) { host.interest.shown == nil }
      precondition(sheet.sheetParent === window && sheet.firstResponder === target)
      precondition(sheet.makeFirstResponder(nil))
      precondition(sheet.makeFirstResponder(target))
      precondition(host.interest.timer?.isValid == true)
      return sheet
    }
    for (opener, name) in [("show", "Dialog"), ("panel", "Glass")] {
      let dialog = focusSheet(opener, name)
      precondition((dialog is NSPanel) == (name == "Glass"))
      dialog.sendEvent(key(dialog))
      until("Escape closes " + name + " during delay") { dialog.sheetParent == nil }
      precondition(host.interest.timer == nil && host.pointerRoot === host)
    }
    let route = focusSheet("route", "Route")
    let target = host.views[find("RouteButton")]!
    precondition(route.makeFirstResponder(nil))
    hover(target)
    shown("Route", at: target)
    route.sendEvent(key(route))
    until("Escape over route") { host.interest.shown == nil || route.sheetParent == nil }
    guard route.sheetParent === window else { fatalError("Escape dismissed the route") }
    host.leavePointer()
    precondition(route.makeFirstResponder(target))
    let pending = host.interest.timer!
    host.retireWindow()
    precondition(!pending.isValid)
  }
}
