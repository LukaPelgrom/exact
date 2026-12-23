extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func verify(_ factor: CGFloat) {
      let deadline = Date().addingTimeInterval(5)
      var observed = "missing scroll view"
      while true {
        if let id = find("items"), let port = host.views[id] as? SceneScrollView {
          let top = window.frame.height - window.contentLayoutRect.maxY
          let row = window.frame.height - port.flippedDoc.convert(CGPoint.zero, to: nil).y
          let clip = port.contentView.contentInsets.top
          let readout = find("readout").flatMap { host.snapshot?.text($0) } ?? ""
          if host.pageZoom.factor == factor, top > 0, port.automaticallyAdjustsContentInsets,
            abs(row - top) < 0.51, abs(clip * factor - top) < 0.51, Double(readout) == Double(clip)
          {
            return
          }
          observed =
            "zoom \(host.pageZoom.factor) top \(top) row \(row) clip \(clip) readout \(readout) frame \(port.frame) safe \(host.safeAreaInsets) auto \(port.automaticallyAdjustsContentInsets)"
        }
        if Date() > deadline { fatalError("expected zoom \(factor), \(observed)") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    verify(1)
    for (name, factor) in [("larger", 2.0), ("smaller", 0.5), ("reset", 1.0)] {
      guard let id = find(name), host.performAccessiblePress(id) else { fatalError(name) }
      verify(factor)
      guard let items = find("items"), let list = host.views[items] as? SceneScrollView,
        let tracks = find("tracks")
      else { fatalError("missing scroll controls") }
      let clip = list.contentView
      clip.scrollToPosition(CGPoint(x: 0, y: 168))
      list.reflectScrolledClipView(clip)
      let reader = clip.bounds.origin
      let inset = clip.contentInsets
      let native = NSScrollView(frame: list.frame)
      native.hasVerticalScroller = true
      native.hasHorizontalScroller = true
      native.autohidesScrollers = true
      native.scrollerStyle = .overlay
      native.documentView = NSView(frame: list.flippedDoc.frame)
      list.superview!.addSubview(native)
      defer { native.removeFromSuperview() }
      host.layoutSubtreeIfNeeded()
      precondition(NSEdgeInsetsEqual(native.contentView.contentInsets, inset))
      for top in [CGFloat(7), inset.top] {
        let offsets = NSEdgeInsets(
          top: top - inset.top, left: 0, bottom: top == 7 ? 3 : 0, right: 0)
        native.scrollerInsets = offsets
        host.layoutSubtreeIfNeeded()
        let expected = native.verticalScroller!.frame
        precondition(host.performAccessiblePress(tracks))
        let deadline = Date().addingTimeInterval(5)
        while !NSEdgeInsetsEqual(list.scrollerInsets, offsets)
          || list.verticalScroller?.frame != expected
        {
          if Date() > deadline {
            fatalError(
              "zoom \(factor), native \(expected), actual \(String(describing: list.verticalScroller?.frame)), offsets \(list.scrollerInsets), content \(clip.contentInsets)"
            )
          }
          RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        precondition(
          list.automaticallyAdjustsContentInsets && NSEdgeInsetsEqual(clip.contentInsets, inset))
        precondition(
          clip.bounds.origin == reader, "indicator moved the reader under zoom \(factor)")
      }
      clip.scrollToPosition(.zero)
      list.reflectScrolledClipView(clip)
    }
  }
}
