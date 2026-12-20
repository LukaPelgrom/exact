extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline { fatalError(label) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func open(_ key: String, from parent: NSWindow, showing target: String) -> NSWindow {
      until("mount " + key) { find(key).flatMap { host.views[$0] }?.window === parent }
      guard let button = find(key), host.performAccessiblePress(button) else { fatalError(key) }
      until(target) {
        guard let sheet = host.routeSheets.front, sheet.sheetParent === parent else { return false }
        return find(target) != nil && sheet.contentView != nil
      }
      return host.routeSheets.front!
    }
    let paneWindow = open("compose", from: window, showing: "options")
    let pane = paneWindow.contentView!
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 23, left: 0, bottom: 0, right: 0)
    paneWindow.layoutIfNeeded()
    let options = open("options", from: paneWindow, showing: "nested-chain")
    let child = options.contentView!
    child.additionalSafeAreaInsets = NSEdgeInsets(top: 31, left: 17, bottom: 9, right: 13)
    options.layoutIfNeeded()
    precondition(child.safeAreaInsets.top == 31 && pane.safeAreaInsets.top == 23)
    var localTop: CGFloat = 31
    var factor: CGFloat = 1
    func zoom(_ action: String, _ value: CGFloat) {
      guard let button = find(action), host.performAccessiblePress(button) else {
        fatalError(action)
      }
      factor = value
      until(action) { host.pageZoom.factor == value }
    }
    func checkChain() {
      var last = ""
      until(
        "nested sheet at \(factor) with presenter \(pane.safeAreaInsets.top), document \(host.windowInsets.top)"
      ) {
        guard child.window === options, options.sheetParent === paneWindow,
          paneWindow.sheetParent === window, child.safeAreaInsets.top == localTop,
          let local = find("local").flatMap({ host.snapshot?.node($0) }),
          let global = find("document").flatMap({ host.snapshot?.node($0) })
        else { return false }
        let top = max(
          0, child.convert(child.bounds, to: nil).maxY - options.contentLayoutRect.maxY)
        let expected = [
          child.safeAreaInsets.top, pane.safeAreaInsets.top, host.windowInsets.top,
          child.safeAreaInsets.top, top, options.screen?.safeAreaInsets.top ?? -1,
          options.frame.maxY
            - paneWindow.convertToScreen(pane.convert(pane.bounds, to: nil)).maxY,
          options.frame.maxY - window.convertToScreen(host.convert(host.bounds, to: nil)).maxY,
        ]
        .map { String(Int($0.rounded())) }.joined(separator: ",")
        let actual = find("nested-chain").flatMap { host.snapshot?.text($0) } ?? "missing"
        let documentTop = host.windowInsets.top / factor
        if actual == expected && abs(CGFloat(local.height) - localTop) < 0.02
          && abs(CGFloat(global.height) - documentTop) < 0.02
        {
          return true
        }
        let detail =
          "expected \(expected), read \(actual)"
          + " local \(local.height)/\(localTop) document \(global.height)/\(documentTop)"
        if detail != last {
          FileHandle.standardError.write(Data((detail + "\n").utf8))
          last = detail
        }
        return false
      }
    }
    checkChain()
    zoom("larger", 1.25)
    checkChain()
    let local = child.additionalSafeAreaInsets
    localTop = 43
    var changed = local
    changed.top = localTop
    child.additionalSafeAreaInsets = changed
    options.layoutIfNeeded()
    checkChain()
    let original = pane.additionalSafeAreaInsets
    var extra = original
    extra.top += 19
    pane.additionalSafeAreaInsets = extra
    paneWindow.layoutIfNeeded()
    precondition(pane.safeAreaInsets.top == 42)
    checkChain()
    let windowTop = host.windowInsets.top
    let document = host.additionalSafeAreaInsets
    extra = document
    extra.top += 53
    host.additionalSafeAreaInsets = extra
    window.layoutIfNeeded()
    precondition(host.windowInsets.top == windowTop + 53)
    checkChain()
    zoom("smaller", 0.5)
    checkChain()
    localTop = 31
    child.additionalSafeAreaInsets = local
    options.layoutIfNeeded()
    checkChain()
    pane.additionalSafeAreaInsets = original
    host.additionalSafeAreaInsets = document
    checkChain()
    zoom("reset", 1)
    checkChain()
  }
}
