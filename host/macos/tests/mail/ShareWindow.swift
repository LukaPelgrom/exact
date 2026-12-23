// Shadow the picker in this executable only. No service receives the items.
final class NSSharingServicePicker: AppKit.NSSharingServicePicker {
  let items: [Any]
  weak var source: NSView?
  var rect = NSRect.zero

  override init(items: [Any]) {
    precondition(items.first as? String != "Partial")
    self.items = items
    super.init(items: items)
  }

  override func show(relativeTo rect: NSRect, of view: NSView, preferredEdge: NSRectEdge) {
    precondition(source == nil)
    source = view
    self.rect = rect
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("wrong session owner")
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
    until("picture") {
      guard let node = find("hero"), let view = host.views[node] as? SceneImageView else {
        return false
      }
      return view.currentImage != nil && view.window === window
    }
    func press(_ name: String, from source: NSView? = nil, rect: NSRect? = nil)
      -> NSSharingServicePicker
    {
      let node = find(name)!
      precondition(host.performAccessiblePress(node))
      until(name) { host.sharing.picker != nil }
      let picker = host.sharing.picker!
      let view = source ?? host.views[node]!
      let expected = rect ?? view.bounds
      guard picker.source === view, view.window === window, !expected.isEmpty,
        picker.rect == expected
      else {
        fatalError(
          "Share \(name) expected \(view) \(expected), got \(String(describing: picker.source)) \(picker.rect)"
        )
      }
      host.sharing.sharingServicePicker(picker, didChoose: nil)
      return picker
    }
    let first = press("send").items
    precondition(first.count == 3 && first[0] as? String == "Look 🏔")
    precondition((first[1] as? URL)?.absoluteString == "https://example.org/")
    let image = first[2] as! NSImage
    let pixels = image.representations.first as! NSBitmapImageRep
    precondition(
      image.accessibilityDescription == "山" && image.size == NSSize(width: 40, height: 20))
    precondition(pixels.pixelsWide == Int(40 * window.backingScaleFactor))
    precondition(
      pixels.colorAt(x: pixels.pixelsWide / 2, y: pixels.pixelsHigh / 2)!.alphaComponent > 0)
    let second = press("resize").items
    precondition(second.count == 1 && (second[0] as? NSImage)?.size.width == 80)
    let last = press("invalid").items
    precondition(last as? [String] == ["After"])

    let actions = host.views[find("actions")!] as! NSScrollView
    let send = host.views[find("send")!]!
    let hero = host.views[find("hero")!]!
    func scroll(_ y: CGFloat) {
      actions.contentView.scroll(to: NSPoint(x: 0, y: y))
      until("actions at \(y)") { actions.documentVisibleRect.minY == y }
    }
    scroll(16)
    let partial = NSRect(x: 0, y: 16, width: send.bounds.width, height: 24)
    _ = press("send", rect: partial)
    scroll(120)
    _ = press("send", from: hero)
    let content = window.contentView!
    let center = NSRect(x: content.bounds.midX, y: content.bounds.midY, width: 1, height: 1)
    _ = press("invalid", from: content, rect: center)
    scroll(0)
    _ = press("send")

    window.styleMask.insert(.fullSizeContentView)
    window.layoutIfNeeded()
    let frame = send.convert(send.bounds, to: nil)
    let exposed = frame.intersection(window.contentLayoutRect)
    precondition(!exposed.isEmpty && exposed.height < frame.height)
    _ = press("send", rect: send.convert(exposed, from: nil))
  }
}
