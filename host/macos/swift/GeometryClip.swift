import AppKit

// AppKit can move the document or adjust its clip without a scroll layout.
class MacGeometryClip: NSClipView {
  override var contentInsets: NSEdgeInsets {
    didSet { if !NSEdgeInsetsEqual(oldValue, contentInsets) { changed(1) } }
  }

  override var documentView: NSView? {
    didSet { if oldValue !== documentView { changed(4) } }
  }

  override func viewFrameChanged(_ notification: Notification) {
    super.viewFrameChanged(notification)
    if let documentView, notification.object as? NSView === documentView { changed(4) }
  }

  private func changed(_ fields: UInt8) {
    guard let scroll = superview as? SceneScrollView, let host = scroll.host else { return }
    host.scrollGeometry.schedule(host, node: scroll.nodeId, fields: fields)
  }
}
