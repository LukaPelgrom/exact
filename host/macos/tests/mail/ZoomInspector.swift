extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { find(name).flatMap { host.views[$0] } }
    func until(_ ready: () -> Bool, _ error: @autoclosure () -> String) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        if Date() > deadline { fatalError(error()) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String) {
      until({ view(name)?.window != nil && !host.routeSheets.transitioning }, name)
      precondition(host.performAccessiblePress(find(name)!))
    }
    window.setContentSize(NSSize(width: 1440, height: 780))
    window.layoutIfNeeded()
    press("enter")
    press("inspect")
    until(
      {
        view("panel")?.window === window && view("panel")?.superview is AppRoutePane
          && !host.routeSheets.transitioning
      }, "missing column")
    let panel = view("panel")!
    let pane = panel.superview as! AppRoutePane
    let container = pane.split!
    let port = view("items") as! SceneScrollView
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 7, bottom: 17, right: 11)
    let clipView = port.contentView
    func move(_ y: CGFloat) {
      clipView.scroll(to: CGPoint(x: clipView.bounds.minX, y: clipView.scrollRange.minY + y))
      port.reflectScrolledClipView(clipView)
    }
    func verify(_ factor: CGFloat, at distance: CGFloat = 0) {
      var observed = ""
      until(
        {
          let top = window.frame.height - window.contentLayoutRect.maxY
          let row = window.frame.height - port.flippedDoc.convert(CGPoint.zero, to: nil).y
          let clip = port.contentView.contentInsets
          let raw = find("reported").flatMap { host.snapshot?.text($0) } ?? ""
          let local = find("local").flatMap { host.snapshot?.node($0)?.height } ?? -1
          let safe = pane.safeAreaInsets
          let windowTop = top + host.additionalSafeAreaInsets.top
          let parent = container.safeAreaInsets
          let native = [safe.top, parent.top, parent.left, windowTop, windowTop].map {
            String(Int($0.rounded()))
          }.joined(separator: ",")
          let inherited = container.additionalSafeAreaInsets
          let extra = pane.additionalSafeAreaInsets
          let expected = windowTop / factor + inherited.top + extra.top
          let offset = min(distance, clipView.scrollRange.height)
          let pixel = 1 / (window.backingScaleFactor * factor)
          let frame = pane.convert(pane.bounds, to: host)
          let split = container.frame
          // The divider can leave a fractional gap at the trailing edge.
          let gap = container.bounds.maxX - pane.convert(pane.bounds, to: container).maxX
          let right = extra.right + max(0, inherited.right - gap)
          observed =
            "zoom \(host.pageZoom.factor) bar \(top) row \(row) offset \(clipView.scrollPosition.y)/\(offset) clip \(clip) local \(local) expected \(expected) raw \(raw) native \(native) panel \(panel.frame) pane \(frame) split \(split) host \(host.bounds)"
          return host.pageZoom.factor == factor && top > 0 && port.window === window
            && abs(frame.height - host.bounds.height) < 1
            && abs(port.bounds.height - frame.height) < 1
            && abs(clipView.scrollPosition.y - offset) <= pixel + 1e-6
            && abs(row - (expected - offset) * factor) < 1 && abs(CGFloat(local) - expected) < 1
            && port.automaticallyAdjustsContentInsets && abs(clip.top - expected) < 0.01
            && abs(safe.top - expected) < 0.01
            && raw == native && abs(frame.maxX - host.bounds.maxX) < 1
            && clip.left == extra.left && abs(clip.right - right) < 0.01
            && clip.bottom == inherited.bottom + extra.bottom
        }, observed)
    }
    verify(1)
    press("larger")
    verify(1.25)
    // Pick a row exactly one backing pixel beyond the taller window's limit.
    func resize(_ height: CGFloat, at distance: CGFloat) {
      window.setContentSize(NSSize(width: 1440, height: height))
      until({ abs(port.bounds.height * 1.25 - height) < 1 }, "waiting for inspector height")
      verify(1.25, at: distance)
    }
    resize(880, at: 0)
    let limit = clipView.scrollRange.height
    let pixel = 1 / (window.backingScaleFactor * 1.25)
    resize(780, at: 0)
    move(limit + pixel)
    let chosen = clipView.scrollPosition.y
    precondition(abs(chosen - limit - pixel) < pixel / 2)
    verify(1.25, at: chosen)
    resize(880, at: chosen)
    let clamped = clipView.scrollPosition.y
    precondition(abs(clamped - limit) < pixel / 2)
    resize(780, at: chosen)
    until(
      { abs(clipView.scrollPosition.y - chosen) < pixel / 2 },
      "inspector moved from \(chosen) to \(clamped) and returned to \(clipView.scrollPosition.y)")
    move(0)
    verify(1.25)
    // One display pixel spans two thirds of a page point at 75% on a 2x display.
    move(2400)
    verify(1.25, at: 2400)
    press("smaller")
    verify(0.5, at: 2400)
    press("middle")
    verify(0.75, at: 2400)
    precondition(clipView.scrollRange.height < 2400)
    press("larger")
    verify(1.25, at: 2400)
    move(0)
    pane.additionalSafeAreaInsets = NSEdgeInsets(top: 20, left: 3, bottom: 6, right: 8)
    verify(1.25)
    // Only the detail touches the left edge. The inspector still reads its parent.
    container.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 19, bottom: 0, right: 0)
    verify(1.25)
    container.additionalSafeAreaInsets = NSEdgeInsets(top: 7, left: 19, bottom: 9, right: 5)
    verify(1.25)
    host.additionalSafeAreaInsets = NSEdgeInsets(top: 15, left: 0, bottom: 0, right: 0)
    verify(1.25)
    // Zooming out makes the clip tall enough to clamp this row.
    func roundTrip(_ choose: (CGFloat) -> CGFloat) {
      move(2100)
      verify(1.25, at: 2100)
      press("smaller")
      verify(0.5, at: 2100)
      precondition(clipView.scrollRange.height < 2100)
      let bottom = port.flippedDoc.convert(port.flippedDoc.bounds, to: pane).maxY
      precondition(abs(bottom - pane.bounds.maxY + pane.safeAreaInsets.bottom) < 1)
      let chosen = choose(clipView.scrollRange.height)
      press("larger")
      verify(1.25, at: chosen)
    }
    roundTrip { _ in 2100 }
    roundTrip { _ in
      move(600)
      return 600
    }
    // Returning to the same limit after a real move must retire the saved row.
    roundTrip { end in
      let away = end - 1 / (window.backingScaleFactor * host.pageZoom.factor)
      move(away)
      precondition(abs(clipView.scrollPosition.y - away) < 0.01)
      move(end)
      return end
    }
    move(0)
    press("smaller")
    verify(0.5)
    container.additionalSafeAreaInsets = NSEdgeInsets()
    verify(0.5)
    host.additionalSafeAreaInsets = NSEdgeInsets()
    verify(0.5)
    press("reset")
    verify(1)
  }
}
