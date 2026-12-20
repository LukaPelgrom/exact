import AppKit

@MainActor final class MacRefreshControl: MacPull {
  private weak var scroll: SceneScrollView?
  private let generation: UInt32
  private let indicator = NSProgressIndicator()
  private var distance: CGFloat?
  private var busy = false

  static func sync(_ scroll: SceneScrollView, _ id: UInt32, _ scene: Snapshot) {
    guard let row: ExactSceneRefresh = scene.row(id, .refresh), let node = scene.node(id),
      row.flags & 3 != 0
    else {
      scroll.pull?.remove()
      scroll.pull = nil
      return
    }
    if (scroll.pull as? MacRefreshControl)?.generation != node.generation {
      scroll.pull?.remove()
      scroll.pull = MacRefreshControl(scroll, node.generation)
    }
    guard let control = scroll.pull as? MacRefreshControl else { return }
    control.busy = row.flags & 1 != 0
    if control.busy { control.distance = nil }
    control.render()
  }

  private init(_ scroll: SceneScrollView, _ generation: UInt32) {
    self.scroll = scroll
    self.generation = generation
    indicator.style = .spinning
    indicator.controlSize = .small
    indicator.sizeToFit()
    indicator.frame.origin = NSPoint(
      x: (scroll.bounds.width - indicator.frame.width) / 2,
      y: scroll.isFlipped ? 6 : scroll.bounds.height - indicator.frame.height - 6)
    indicator.autoresizingMask = [
      .minXMargin, .maxXMargin, scroll.isFlipped ? .maxYMargin : .minYMargin,
    ]
    indicator.setAccessibilityLabel("Refresh")
    scroll.addSubview(indicator)
  }

  private func render() {
    indicator.isHidden = !busy && distance == nil
    indicator.isIndeterminate = busy
    if busy {
      indicator.startAnimation(nil)
    } else {
      indicator.stopAnimation(nil)
      indicator.doubleValue = min(100, Double(distance ?? 0) * 100 / 64)
    }
  }

  private func target() -> (SessionView, Snapshot)? {
    guard let scroll, let host = scroll.host, !host.retired, scroll.window != nil,
      host.views[scroll.nodeId] === scroll, let scene = host.snapshot,
      let node = scene.node(scroll.nodeId), node.generation == generation,
      node.flags & SceneFlag.disabled == 0, !scene.inert(scroll.nodeId),
      let row: ExactSceneRefresh = scene.row(scroll.nodeId, .refresh), row.flags & 3 == 2
    else { return nil }
    return (host, scene)
  }

  func begin() -> Bool {
    guard let clip = scroll?.contentView, clip.scrollPosition.y <= clip.scrollPixel / 2,
      target() != nil
    else { return false }
    distance = 0
    return true
  }

  func update(_ event: NSEvent) {
    guard let value = distance else { return }
    if event.phase == .began || event.phase == .changed {
      let next = value + event.scrollingDeltaY
      guard next > 0 else { return cancel() }
      distance = next
      render()
      return
    }
    cancel()
    guard event.phase == .ended, value >= 64, let scroll, let (host, scene) = target(),
      let session = host.session
    else { return }
    let eventTarget = ExactSceneTarget(
      revision: scene.header.revision, node: scroll.nodeId,
      generation: generation)
    if postAppNativeEvent(session, eventTarget, SceneNativeEvent.refresh.rawValue, "", scene) {
      host.take()
    }
  }

  func cancel() {
    guard distance != nil else { return }
    distance = nil
    render()
  }

  func remove() {
    indicator.stopAnimation(nil)
    indicator.removeFromSuperview()
  }
}
