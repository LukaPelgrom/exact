extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window or wrong owner")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() > deadline { fatalError("waiting for \(label)") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    until("mount") { find("edge") != nil }
    guard let edge = find("edge"), let field = host.views[edge] as? SceneTextAreaScroll
    else { fatalError("missing edge editor") }
    let original = host.additionalSafeAreaInsets
    // A window corner can add clearance even with a zero safe area.
    let reference = NSTextView.scrollableTextView()
    reference.borderType = .noBorder
    reference.frame = field.frame
    field.superview!.addSubview(reference, positioned: .below, relativeTo: field)
    let edgeSelection = NSRange(location: 0, length: 1)
    field.textArea.setSelectedRange(edgeSelection)
    for extra: CGFloat in [20, 12.5, 0] {
      host.additionalSafeAreaInsets.bottom = extra
      until("edge padding") {
        guard let snapshot = host.snapshot else { return false }
        return macFieldInsets(snapshot, edge).bottom == extra + 5
      }
      let clip = field.contentView.contentInsets.bottom
      let text = field.textArea.textContainerInset.height * 2 - field.textArea.textContainerOrigin.y
      let native = reference.contentView.contentInsets.bottom
      guard clip >= extra, clip == native, text == 5,
        field.safeAreaInsets.bottom == extra, field.textArea.selectedRange() == edgeSelection
      else {
        fatalError(
          "edge padding: reference \(native), clip \(clip), text \(text), safe \(field.safeAreaInsets), frame \(field.frame) host \(host.bounds)"
        )
      }
    }
    reference.removeFromSuperview()
    host.additionalSafeAreaInsets = original
  }
}
