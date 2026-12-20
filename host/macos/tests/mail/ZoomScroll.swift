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
    }
  }
}
