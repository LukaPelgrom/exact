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
    var sheetReading: [CGFloat] {
      [
        child.safeAreaInsets.top, pane.safeAreaInsets.top, host.windowInsets.top,
        options.screen.map { options.frame.maxY - $0.frame.maxY } ?? -1,
        options.frame.maxY - window.convertToScreen(host.convert(host.bounds, to: nil)).maxY,
        pane.convert(pane.bounds, to: nil).height,
      ]
    }
    func checkScroll() {
      var last = ""
      until("nested list at \(factor) with child insets \(child.safeAreaInsets)") {
        guard let port = find("items").flatMap({ host.views[$0] as? SceneScrollView }),
          port.window === options, let reading = find("clip").flatMap({ host.snapshot?.text($0) })
        else { return false }
        let safe = child.safeAreaInsets
        let clip = port.contentView.contentInsets
        let row = port.flippedDoc.convert(CGPoint.zero, to: child)
        let reported = reading.split(separator: ",").compactMap { Double($0) }
        let expected = [safe.top, safe.right, safe.bottom, safe.left].map { max(0, $0 - 4) }
        if port.automaticallyAdjustsContentInsets,
          [clip.top, clip.right, clip.bottom, clip.left] == expected,
          reported == expected.map({ Double($0) }),
          abs(row.y - safe.top) < 0.51, abs(row.x - safe.left) < 0.51
        {
          return true
        }
        let info =
          "Clip \(clip) read \(reading) row \(row) pane \(safe) frame \(port.frame) auto \(port.automaticallyAdjustsContentInsets)"
        if last != info {
          FileHandle.standardError.write(Data((info + "\n").utf8))
          last = info
        }
        return false
      }
    }
    var picks = ""
    var reading = ""
    func pick(_ index: Int, then change: () -> Void = {}) {
      guard let row = find("pick-\(index)").flatMap({ host.views[$0] }),
        row.window === options
      else { fatalError("missing option \(index)") }
      let point = row.convert(NSPoint(x: row.bounds.midX, y: row.bounds.midY), to: nil)
      guard let hit = host.contentHit(at: point), hit === row else {
        fatalError(
          "missed option \(index) at \(point), zoom \(factor), insets \(child.safeAreaInsets)")
      }
      func mouse(_ type: NSEvent.EventType) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: point, modifierFlags: [], timestamp: 0,
          windowNumber: options.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: 1)!
      }
      let displayed =
        sheetReading
        .map { String(Int($0.rounded())) }.joined(separator: ",")
      hit.mouseDown(with: mouse(.leftMouseDown))
      hit.mouseUp(with: mouse(.leftMouseUp))
      // Submit the next layout before waiting for the worker to publish the click.
      change()
      picks += "/\(index)"
      reading = "\(picks):\(displayed)"
      until("expected picks \(reading)") {
        find("picks").flatMap { host.snapshot?.text($0) } == reading
      }
    }
    func checkChain(then change: () -> Void = {}) {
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
        let expected =
          (sheetReading + [
            child.safeAreaInsets.top, top, options.screen?.safeAreaInsets.top ?? -1,
            options.frame.maxY
              - paneWindow.convertToScreen(pane.convert(pane.bounds, to: nil)).maxY,
          ]).map { String(Int($0.rounded())) }.joined(separator: ",")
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
      checkScroll()
      if !reading.isEmpty {
        let saved = find("picks").flatMap { host.snapshot?.text($0) }
        if saved != reading {
          fputs("expected saved click \(reading), got \(saved ?? "missing")\n", stderr)
          exit(2)
        }
      }
      pick(5, then: change)
    }
    checkChain()
    zoom("larger", 1.25)
    let start = window.frame.origin
    checkChain { window.setFrameOrigin(NSPoint(x: start.x, y: start.y - 29)) }
    precondition(window.frame.origin != start)
    checkChain { window.setFrameOrigin(start) }
    until("restore document") { window.frame.origin == start }

    // Moving the document and resizing the immediate presenter are independent.
    let size = pane.bounds.size
    checkChain {
      paneWindow.setContentSize(NSSize(width: size.width, height: size.height - 53))
    }
    until("shrink presenter") { pane.bounds.height < size.height }
    checkChain { paneWindow.setContentSize(size) }
    until("restore presenter") { pane.bounds.size == size }
    let local = child.additionalSafeAreaInsets
    var changed = local
    checkChain {
      localTop = 43
      changed.top = localTop
      child.additionalSafeAreaInsets = changed
      options.layoutIfNeeded()
    }
    checkChain()
    // Change the three other edges without moving the top of the list.
    changed.left = 8
    changed.bottom = 18
    changed.right = 3
    child.additionalSafeAreaInsets = changed
    options.layoutIfNeeded()
    let original = pane.additionalSafeAreaInsets
    checkChain {
      pane.additionalSafeAreaInsets.top += 19
      paneWindow.layoutIfNeeded()
    }
    precondition(pane.safeAreaInsets.top == 42)
    let windowTop = host.windowInsets.top
    let document = host.additionalSafeAreaInsets
    checkChain {
      host.additionalSafeAreaInsets.top += 53
      window.layoutIfNeeded()
    }
    precondition(host.windowInsets.top == windowTop + 53)
    checkChain()
    zoom("smaller", 0.5)
    checkChain {
      localTop = 31
      child.additionalSafeAreaInsets = local
      options.layoutIfNeeded()
    }
    checkChain()
    pane.additionalSafeAreaInsets = original
    host.additionalSafeAreaInsets = document
    checkChain()
    zoom("reset", 1)
    checkChain()
    let port = host.views[find("items")!] as! SceneScrollView
    port.contentView.scroll(to: NSPoint(x: 0, y: 40 * 40))
    until("scrolled options") {
      guard let row = find("pick-45").flatMap({ host.views[$0] }) else { return false }
      return row.window === options
        && row.visibleRect.contains(
          NSPoint(x: row.bounds.midX, y: row.bounds.midY))
    }
    pick(45)
    let clip = port.contentView
    // A freshly attached clip starts at -13. Align both origins before moving
    // horizontally so AppKit reveals the same overlay on each view.
    do {
      let reference = NSScrollView(frame: port.convert(port.bounds, to: child))
      reference.hasVerticalScroller = true
      reference.hasHorizontalScroller = true
      reference.autohidesScrollers = true
      reference.scrollerStyle = .overlay
      reference.documentView = FlippedDocumentView(frame: port.flippedDoc.frame)
      child.addSubview(reference, positioned: .below, relativeTo: nil)
      defer { reference.removeFromSuperview() }
      options.layoutIfNeeded()
      let start = clip.bounds.origin
      reference.contentView.scroll(to: start)
      let row = host.views[find("pick-55")!]!
      func center() -> NSPoint {
        row.convert(NSPoint(x: row.bounds.midX, y: row.bounds.midY), to: nil)
      }
      func waitForRow() {
        until("scrollbars release row 55") {
          let point = center()
          return reference.hitTest(child.convert(point, from: nil)) === reference.documentView
            && host.contentHit(at: point) === row
        }
      }
      waitForRow()
      let target = NSPoint(x: start.x + 5, y: start.y)
      clip.scroll(to: target)
      reference.contentView.scroll(to: target)
      let point = center()
      let bar = port.horizontalScroller!
      precondition(bar.bounds.contains(bar.convert(point, from: nil)))
      precondition(
        reference.hitTest(child.convert(point, from: nil)) === reference.horizontalScroller)
      precondition(host.contentHit(at: point) === bar, "row intercepted a visible scrollbar")
      waitForRow()
      pick(55)
      clip.scroll(to: start)
    }
    let full = child.bounds.size
    let height = clip.bounds.height
    let bottom = clip.contentInsets.bottom
    precondition(bottom == 5)
    let end = port.flippedDoc.bounds.height + bottom - height
    func resize(_ delta: CGFloat, extra: CGFloat = 0) {
      child.additionalSafeAreaInsets.bottom = local.bottom + extra
      options.setContentSize(NSSize(width: full.width, height: full.height + delta))
      until("resize nested list") {
        options.layoutIfNeeded()
        return clip.bounds.height == height + delta && clip.contentInsets.bottom == bottom + extra
      }
    }
    for distance in [CGFloat(0), 2, 12] {
      let y = end - distance
      clip.scroll(to: NSPoint(x: clip.bounds.minX, y: y))
      port.reflectScrolledClipView(clip)
      for extra in [CGFloat(0), 16] {
        resize(-80, extra: extra)
        precondition(clip.bounds.minY == y)
        resize(0)
        precondition(clip.bounds.minY == y, "nested list moved from \(y) to \(clip.bounds.minY)")
      }
    }
    // A real clamp remains in effect when the sheet gets smaller again.
    resize(80)
    precondition(clip.bounds.minY == end - 80)
    resize(0)
    precondition(clip.bounds.minY == end - 80)
    pick(77)
  }
}
