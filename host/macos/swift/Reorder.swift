extension SessionView {
  func reorderRoot(forList _: UInt32) -> CALayer? { pointerRoot.layer }
  func reorderPaintLayer(_ id: UInt32) -> CALayer? { nil }

  func measureReorderRow(_ id: UInt32, _ out: UnsafeMutablePointer<Double>) -> Bool {
    guard let row = views[id] else { return false }
    let rect = row.convert(row.bounds, to: pointerRoot)
    out.update(from: [rect.minX, rect.minY, rect.width, rect.height], count: 4)
    return true
  }

  func measureReorder(_ id: UInt32, _ out: UnsafeMutablePointer<Double>) -> Bool {
    guard let scroll = views[id] as? SceneScrollView, !scroll.isHiddenOrHasHiddenAncestor,
      scroll.window === pointerRoot.window
    else { return false }
    let clip = scroll.contentView
    let m = clip.scrollMetrics()
    let i = clip.contentInsets
    let port = CGRect(
      x: m.position.x, y: m.position.y, width: m.port.width - i.left - i.right,
      height: m.port.height - i.top - i.bottom)
    guard port.size.width > 0, port.size.height > 0 else { return false }
    let rect = clip.convert(clip.visibleRect.intersection(port), to: pointerRoot)
    let geometry: [Double] = [
      rect.minX, rect.minY, rect.width, rect.height,
      m.position.y, m.range.height, clip.documentRect.height,
      clip.convert(CGPoint.zero, to: pointerRoot).x,
      max(0, rect.minY - clip.convert(port, to: pointerRoot).minY),
    ]
    out.update(from: geometry, count: geometry.count)
    return !rect.isEmpty
  }
}

@MainActor final class GestureSessionHost: MacPointerInput {
  let raw = exact_gesture_session_create()
  let preview = ReorderPreview()
  private var grips: [UInt32: Grip] = [:]
  private var source: Grip?
  deinit { exact_gesture_session_free(raw) }

  override func revalidate(_ host: SessionView) {
    guard let scene = host.snapshot else { return }
    sessionView = host
    let (next, live) = syncReorder(host, scene, CACurrentMediaTime(), groups: false)
    if grips.keys != next.enabled.keys { host.keyViewLoopDirty = true }
    for (id, old) in grips where old != next.enabled[id] {
      guard let box = old.view as? SceneBoxView else { continue }
      box.setAccessibilityCustomActions(nil)
      if box.window?.firstResponder === box { box.window?.makeFirstResponder(host.pointerRoot) }
      guard let node = scene.node(id), node.generation == old.owner else { continue }
      applyMacPointerTarget(box, scene, id)
      box.isFocusableNode = box.isPressable || node.flags & SceneFlag.focusable != 0
      box.listensKey = node.flags & SceneFlag.fieldKey != 0
      if box.axRole == .handle { box.setAccessibilityRole(.group) }
      if box.axLabel == "Reorder \(old.key)" { box.setAccessibilityLabel(scene.name(id)) }
    }
    grips = next.enabled
    for (id, grip) in grips {
      guard let box = grip.view as? SceneBoxView else { continue }
      box.isFocusableNode = true
      box.listensKey = true
      if box.pointerTarget.cursor == nil { box.pointerTarget.cursor = .openHand }
      if box.axRole == .group { box.setAccessibilityRole(.handle) }
      if box.axLabel.isEmpty { box.setAccessibilityLabel("Reorder \(grip.key)") }
      box.setAccessibilityCustomActions(
        reorderActions(UInt64(id)) { title, kind, _, message in
          NSAccessibilityCustomAction(name: title) { [weak self] in
            guard let self, let host = sessionView, held == nil, grips[id] == grip,
              let box = grip.view as? SceneBoxView, !box.axHidden,
              host.activePointerRoot(in: box.window) != nil, !box.visibleContentBounds.isEmpty,
              moveGrip(id, kind), dispatch(host, grip)
            else { return false }
            NSAccessibility.post(
              element: NSApp!, notification: .announcementRequested,
              userInfo: [.announcement: message])
            return true
          }
        })
    }
    guard let source, let c = held else { return super.revalidate(host) }
    if !live || scene.node(source.list)?.generation != source.generation { return cancel() }
    guard scene.node(c.target.node)?.generation == source.owner else { return }
    if grips[c.target.node] != source { return cancel() }
    super.revalidate(host)
  }

  override fileprivate func grip(_ id: UInt32) -> Bool { grips[id] != nil }

  override fileprivate func track(_ c: Contact, _ phase: UInt32) -> Bool {
    if phase == 0 { source = grips[c.target.node] }
    guard let source, let host = sessionView else { return false }
    let point = host.pointerRoot.convert(c.last.locationInWindow, from: nil)
    let now = CACurrentMediaTime()
    let bits = feedReorder(UInt64(c.target.node), phase, point, now)
    guard held === c else { return true }
    if c.dragged || phase == 2 { (c.owner as? SceneControlView)?.setPressed(false) }
    if phase == 2 {
      held = nil
      self.source = nil
      _ = dispatch(host, source)
    } else if bits & 2 == 0 {
      self.source = nil
      return false
    }
    if phase == 2 || bits & 4 != 0 || preview.overlay != nil, preview.start(self, now) {
      schedule(host)
    }
    return true
  }

  override fileprivate func key(_ event: NSEvent, _ active: () -> NSWindow?) -> Bool {
    guard let host = sessionView, let window = active() else { return false }
    if event.keyCode == 53, source != nil { return end(host) }
    guard held == nil, event.keyCode == 125 || event.keyCode == 126, macMouseModifiers(event) == 12,
      let box = window.firstResponder as? SceneBoxView, let grip = grips[box.nodeId],
      grip.view === box, !box.visibleContentBounds.isEmpty
    else { return false }
    return event.isARepeat
      || (moveGrip(box.nodeId, event.keyCode == 125 ? 1 : 0) && dispatch(host, grip))
  }

  private func dispatch(_ host: SessionView, _ grip: Grip) -> Bool {
    guard let (id, _, value) = gestureCommits().first, id == grip.list else { return false }
    if send(host, (grip.list, grip.generation), .reorderdrop, value) { return true }
    exact_gesture_reorder_reject_hold(raw, CACurrentMediaTime())
    return false
  }

  func lostGrip() { if source != nil { cancel() } }

  override func cancel() {
    super.cancel()
    source = nil
    preview.cancel(self)
  }

  override fileprivate func animate() -> Bool { preview.tick(self, CACurrentMediaTime()) }

  func scrollReorder(_ host: SessionView, _ id: UInt32?, _ dy: CGFloat, _ now: Double) {
    if let old = preview.scrolling, old != id {
      (host.views[old] as? SceneScrollView)?.finishScrollSettle(scripted: false)
    }
    guard let id, let list = host.views[id] as? SceneScrollView else { return }
    if preview.scrolling == nil { list.beginScrollGesture() }
    let clip = list.contentView
    let range = clip.scrollRange
    let y = min(range.maxY, max(range.minY, clip.bounds.minY + dy))
    list.moveClip(to: CGPoint(x: clip.bounds.minX, y: y))
    refreshReorder(now: now)
  }

  func reorderImage(_ id: UInt32, _ size: CGSize, in host: SessionView) -> CALayer? {
    guard let row = host.views[id], let pixels = row.bitmapImageRepForCachingDisplay(in: row.bounds)
    else { return nil }
    row.cacheDisplay(in: row.bounds, to: pixels)
    let layer = CALayer()
    layer.contents = pixels.cgImage
    return layer
  }

  func playHaptic(_ kind: UInt32, in host: SessionView) {}
}
