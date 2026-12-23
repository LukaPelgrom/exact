extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    let dialogs = MacDialogHost(background: false)
    dialogs.host = host
    host.dialogHostStorage = dialogs
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline {
          let pane = dialogs.inputWindow?.contentView
          fatalError(
            "waiting for \(label), presenter \(window.contentLayoutRect), sheet \(String(describing:pane?.bounds)), safe \(String(describing:pane?.safeAreaRect))"
          )
        }
        RunLoop.main.run(mode: .default, before: deadline)
      }
    }
    func press(_ name: String) {
      until(name) { view(name)?.window != nil }
      precondition(host.performAccessiblePress(find(name)!))
    }
    func open() -> NSView {
      press("ask")
      until("sheet") { view("review")?.window?.sheetParent === window }
      return view("review")!.window!.contentView!
    }
    func check(_ pane: NSView, top: CGFloat, left: CGFloat) {
      let expected = CGRect(
        x: left, y: top, width: pane.bounds.width - 24, height: pane.bounds.height - 26)
      until("safe content \(expected)") {
        guard let body = find("body"), let root = view("review"), root.window === pane.window,
          let local = find("local")
        else {
          return false
        }
        return root.convert(root.bounds, to: pane) == expected
          && host.snapshot?.node(body)?.frame.size == expected.size
          && host.snapshot?.node(local)?.height == 0
      }
    }
    let old = open()
    let initialSize = host.frame.size
    let review = view("review")!
    func medium(_ height: CGFloat) {
      window.setContentSize(CGSize(width: initialSize.width, height: height))
      window.layoutIfNeeded()
      until("medium at \(height)") {
        let expected = window.contentLayoutRect.height / 2
        return abs(old.bounds.height - expected) < 1 && review.frame == old.bounds
          && review.window === old.window && old.window?.sheetParent === window
      }
    }
    medium(440)
    medium(610)
    medium(initialSize.height)
    let style = window.styleMask
    window.styleMask.insert(.fullSizeContentView)
    window.layoutIfNeeded()
    let full = window.frame
    let bare = window.contentLayoutRect.height
    let toolbar = window.toolbar
    func setBar(_ bar: NSToolbar?) {
      window.toolbar = bar
      window.setFrame(full, display: true)
      window.layoutIfNeeded()
      until("medium under toolbar") {
        let available = window.contentLayoutRect.height
        return (bar === toolbar ? available == bare : available < bare)
          && abs(old.bounds.height - available / 2) < 1 && review.frame == old.bounds
      }
    }
    setBar(NSToolbar(identifier: "Dialog"))
    setBar(toolbar)
    window.styleMask = style
    medium(initialSize.height)
    old.additionalSafeAreaInsets = NSEdgeInsets(top: 17, left: 11, bottom: 9, right: 13)
    check(old, top: 17, left: 11)
    old.additionalSafeAreaInsets = NSEdgeInsets(top: 9, left: 13, bottom: 17, right: 11)
    check(old, top: 9, left: 13)
    press("done")
    until("closed") { window.attachedSheet == nil }
    let pane = open()
    precondition(pane !== old)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 20, left: 4, bottom: 6, right: 20)
    old.additionalSafeAreaInsets = .init()
    old.layoutSubtreeIfNeeded()
    check(pane, top: 20, left: 4)
    press("done")
    until("closed again") { window.attachedSheet == nil }

    press("measure")
    until("content-sized sheet") { view("fit")?.window?.sheetParent === window }
    let sheet = view("fit")!.window!
    let surface = sheet.contentView!
    func checkFit(_ height: CGFloat, top: CGFloat, bottom: CGFloat) {
      until("content height \(height) plus \(top) and \(bottom)") {
        let frame = view("fit")!.frame
        let safe = surface.safeAreaRect.intersection(surface.bounds)
        let button = view("finish")!
        let end = button.convert(button.bounds, to: surface).maxY
        let content = find("article").flatMap { host.snapshot?.node($0)?.height }
        return surface.safeAreaInsets.top == top && surface.safeAreaInsets.bottom == bottom
          && surface.bounds.height == height + max(0, top) + max(0, bottom)
          && safe.height == height && frame == safe && end == safe.maxY && content == Float(height)
      }
    }
    checkFit(180, top: 0, bottom: 0)
    press("choose")
    until("nested options") { view("options")?.window?.sheetParent === sheet }
    let options = view("options")!
    let child = options.window!
    func checkChild(_ height: CGFloat) {
      until("nested height \(height)") {
        guard let pane = child.contentView else { return false }
        return pane.bounds.height == height && options.frame == pane.safeAreaRect
          && options.window === child && child.sheetParent === sheet
      }
    }
    checkChild(90)
    surface.additionalSafeAreaInsets = .init(top: 0, left: 0, bottom: 24, right: 0)
    checkFit(180, top: 0, bottom: 24)
    checkChild(102)
    surface.additionalSafeAreaInsets.bottom = 12
    checkFit(180, top: 0, bottom: 12)
    checkChild(96)
    press("accept")
    until("close options") { child.sheetParent == nil && dialogs.inputWindow === sheet }
    surface.additionalSafeAreaInsets.bottom = 24
    checkFit(180, top: 0, bottom: 24)
    press("grow")
    checkFit(268, top: 0, bottom: 24)
    surface.additionalSafeAreaInsets = .init(top: -13, left: 0, bottom: 7, right: 0)
    checkFit(268, top: -13, bottom: 7)
    surface.additionalSafeAreaInsets = .init(top: 17, left: 0, bottom: 7, right: 0)
    checkFit(268, top: 17, bottom: 7)
    press("grow")
    checkFit(180, top: 17, bottom: 7)
    surface.additionalSafeAreaInsets = .init()
    checkFit(180, top: 0, bottom: 0)
    press("finish")
    until("finished") { window.attachedSheet == nil }

    // A percentage resolved against the opening document must not repeatedly halve the sheet.
    press("present")
    until("standard sheet") { view("standard")?.window?.sheetParent === window }
    let standard = view("standard")!
    let container = standard.window!.contentView!
    let initial = host.bounds.height / 2
    until("opening height") { container.bounds.height == initial }
    container.additionalSafeAreaInsets = .init(top: 0, left: 0, bottom: 24, right: 0)
    until("standard inset") {
      container.bounds.height == initial + 24 && standard.frame == container.safeAreaRect
    }
    container.additionalSafeAreaInsets = .init()
    until("standard cleared") {
      container.bounds.height == initial && standard.frame == container.bounds
    }
    press("dismiss")
    until("standard closed") { window.attachedSheet == nil }
  }
}
