import UIKit
import UIKit.UIGestureRecognizerSubclass

// Measure travel from the adjusted top, even when a parent obscures it.
@MainActor
private func reorderViewport(
  _ v: UIView, in root: UIView, _ out: UnsafeMutablePointer<Double>, credit: UIEdgeInsets = .zero
)
  -> Bool
{
  let r = v.convert(v.bounds, to: root)
  let scroll = v as? UIScrollView
  let inset = scroll?.adjustedContentInset ?? .zero
  let offset = scroll?.contentOffset ?? .zero
  let height = r.height - inset.top - inset.bottom
  let extent = scroll?.contentSize.height ?? r.height
  guard height.isFinite, extent.isFinite else { return false }
  // Only the visible part can receive a drop or drive edge scrolling.
  // Parent scroll offsets are already included in the conversion to root.
  let top = r.minY + inset.top
  // Padding scrolls away. Restore its credit only at the visible edges.
  var left = r.minX + max(0, inset.left + credit.left)
  var right = r.maxX - max(0, inset.right + credit.right)
  var upper = max(r.minY, top + credit.top)
  var lower = r.maxY - max(0, inset.bottom + credit.bottom)
  guard inset.left.isFinite, inset.right.isFinite, !v.isHidden else { return false }
  var ancestor = v.superview
  while let parent = ancestor {
    if parent.isHidden { return false }
    if parent.clipsToBounds {
      let clip = parent.convert(parent.bounds, to: root)
      left = max(left, clip.minX)
      right = min(right, clip.maxX)
      upper = max(upper, clip.minY)
      lower = min(lower, clip.maxY)
    }
    if parent === root { break }
    ancestor = parent.superview
  }
  out[0] = Double(left)
  out[1] = Double(upper)
  out[2] = Double(max(0, right - left))
  out[3] = Double(max(0, lower - upper))
  out[4] = Double(offset.y + inset.top)
  out[5] = Double(max(0, extent - height))
  out[6] = Double(max(extent, r.height))
  out[7] = Double(r.minX - offset.x)
  out[8] = Double(upper - top)
  return true
}

@MainActor
private func reorderLiftRect(_ layer: CALayer, in root: UIView, _ out: UnsafeMutablePointer<Double>)
  -> Bool
{
  let rect = layer.convert(layer.bounds, to: root.layer)
  out[0] = rect.minX
  out[1] = rect.minY
  out[2] = rect.width
  out[3] = rect.height
  return true
}

@MainActor
class ReorderGrip: UIGestureRecognizer {
  fileprivate var activeTouch: UITouch?

  func interruptReorder() {
    activeTouch = nil
    switch state {
    case .possible: state = .failed
    case .began, .changed: state = .cancelled
    default: break
    }
  }
}

// Each grip has its own recognizer, but a reorder session owns one contact.
@MainActor
struct ReorderContact {
  private weak var owner: ReorderGrip?
  private var id: UInt32 = 0
  var allowsAction: Bool { owner == nil }

  // Release before changing UIKit state, which can call reset.
  mutating func retireIfLost(_ live: Bool) -> ReorderGrip? {
    guard !live else { return nil }
    defer { owner = nil }
    return owner
  }

  mutating func pointer(for grip: ReorderGrip, begin: Bool) -> UInt32? {
    if begin {
      guard owner == nil else { return nil }
      owner = grip
      id &+= 1
    }
    return owner === grip ? id : nil
  }

  @discardableResult
  mutating func release(_ grip: ReorderGrip) -> Bool {
    guard owner === grip else { return false }
    owner = nil
    return true
  }
}

private func finishedReorderScroll(_ current: inout UInt32?, next: UInt32?) -> UInt32? {
  defer { current = next }
  return current == next ? nil : current
}

extension SessionView {
  func measureReorder(_ id: UInt32, _ out: UnsafeMutablePointer<Double>) -> Bool {
    guard let list = views[id] else { return false }
    return reorderViewport(list, in: self, out, credit: reorderCredit(self, id))
  }

  var reorderRoot: CALayer? { layer }
  func measureReorderRow(_ id: UInt32, _ out: UnsafeMutablePointer<Double>) -> Bool {
    guard let layer = views[id]?.layer ?? reorderPaintLayer(id) else { return false }
    return reorderLiftRect(layer, in: self, out)
  }
}

@MainActor
struct ReorderState {
  var contact = ReorderContact()
  var recognizers: [UInt64: ExactReorderRecognizer] = [:]
  let preview = ReorderPreview()
  var grips: [UInt32: GestureSessionHost.Grip] = [:]
  var initialScrollReported: Set<UInt32> = []
  var isEmpty: Bool { recognizers.isEmpty }
}

extension GestureSessionHost {
  var preview: ReorderPreview { reorder.preview }

  func tickReorder(_ now: Double) -> Bool { preview.tick(self, now) }

  func closeReorder() {
    preview.cancel(self)
    for grip in reorder.recognizers.values { grip.view?.removeGestureRecognizer(grip) }
    reorder.recognizers.removeAll()
  }

  func resetGrip(on view: UIView) {
    view.layer.removeAnimation(forKey: "exact.reorder")
    for case let g as ExactReorderRecognizer in view.gestureRecognizers ?? [] {
      if reorder.recognizers[g.handleNode] === g {
        reorder.recognizers.removeValue(forKey: g.handleNode)
      }
      view.removeGestureRecognizer(g)
    }
  }

  func rejectReorderHold() {
    guard let raw else { return }
    let now = CACurrentMediaTime()
    exact_gesture_reorder_reject_hold(raw, now)
    if preview.start(self, now) { setDisplayLink(true) }
  }

  func syncGrips(in sv: SessionView) {
    guard raw != nil, let snap = sv.snapshot else { return }
    let now = CACurrentMediaTime()
    let (ctx, live) = syncReorder(sv, snap, now)
    reorder.contact.retireIfLost(live)?.interruptReorder()
    for id in ctx.lists.subtracting(reorder.initialScrollReported) {
      if let scroll = sv.views[id] as? UIScrollView {
        sv.reorderEnqueueScroll(scroll, interactive: false)
      }
    }
    reorder.initialScrollReported = ctx.lists
    reorder.grips = ctx.enabled
    let seen = Set(ctx.handles.map { UInt64($0.0) })
    for (h64, rec) in reorder.recognizers where !seen.contains(h64) {
      rec.view?.accessibilityCustomActions = nil
      rec.view?.removeGestureRecognizer(rec)
      reorder.recognizers.removeValue(forKey: h64)
    }
    for (hid, disabled) in ctx.handles {
      guard let view = sv.views[hid] else { continue }
      let h64 = UInt64(hid)
      let rec = reorder.recognizers[h64] ?? ExactReorderRecognizer(handleNode: h64, host: self)
      if rec.view !== view {
        rec.view?.removeGestureRecognizer(rec)
        view.addGestureRecognizer(rec)
      }
      rec.isEnabled = !disabled
      reorder.recognizers[h64] = rec
      let grip = reorder.grips[hid]
      view.accessibilityCustomActions =
        grip == nil
        ? nil
        : reorderActions(h64) { title, kind, lid, msg in
          UIAccessibilityCustomAction(name: title) { [weak self] _ in
            guard let self, self.reorder.contact.allowsAction, self.reorder.grips[hid] == grip,
              self.moveGrip(hid, kind, lid)
            else { return false }
            self.drainCommits()
            UIAccessibility.post(notification: .announcement, argument: msg)
            return true
          }
        }
    }
    if !ctx.handles.isEmpty || live || preview.overlay != nil || !preview.displaced.isEmpty {
      drainHaptics()
      finishReorder(now, active: live)
    }
  }

  fileprivate func finishReorder(_ now: Double, active: Bool) {
    drainCommits()
    if preview.start(self, now) || active { setDisplayLink(true) }
    scheduleDeadline(now: now)
  }

  func lostGrip() { reorder.contact.retireIfLost(false)?.interruptReorder() }

  func scrollReorder(_ sv: SessionView, _ id: UInt32?, _ dy: CGFloat, _ now: Double) {
    var scrolling: UInt32?
    if let id, let s = sv.views[id] as? UIScrollView {
      let inset = s.adjustedContentInset
      let top = -inset.top
      let maxOff = max(top, s.contentSize.height + inset.bottom - s.bounds.height)
      let nextY = min(maxOff, max(top, s.contentOffset.y + dy))
      if abs(nextY - s.contentOffset.y) > 0.05 {
        s.contentOffset = CGPoint(x: s.contentOffset.x, y: nextY)
        // UIKit may adjust the requested position as the bar collapses.
        refreshReorder(now: now)
        drainHaptics()
        sv.reorderEnqueueScroll(s, interactive: true)
      }
      scrolling = id
    }
    if let prev = finishedReorderScroll(&preview.scrolling, next: scrolling) {
      if let s = sv.views[prev] as? UIScrollView { sv.reorderEnqueueScroll(s, interactive: false) }
    }
  }

  func reorderImage(_ originRow: UInt32, _ size: CGSize, in sv: SessionView) -> CALayer? {
    guard size.width > 0, size.height > 0 else { return nil }
    let img = UIGraphicsImageRenderer(size: size).image { ctx in
      for layer in [sv.reorderPaintLayer(originRow), sv.views[originRow]?.layer].compactMap({ $0 })
      {
        let saved = layer.opacity
        layer.opacity = 1
        layer.render(in: ctx.cgContext)
        layer.opacity = saved
      }
    }
    let layer = CALayer()
    layer.bounds.size = size
    layer.backgroundColor = liftBackground(originRow, in: sv)
    layer.contents = img.cgImage
    layer.contentsScale = img.scale
    return layer
  }

  private func liftBackground(_ row: UInt32, in sv: SessionView) -> CGColor {
    func opaqueFill(_ layer: CALayer?) -> CGColor? {
      guard let layer, !layer.isHidden, layer.opacity == 1,
        let fill = layer.backgroundColor, fill.alpha == 1
      else { return nil }
      return fill
    }

    // A list can paint its background on a separate layer outside the view hierarchy.
    var node = row
    while let snapshot = sv.snapshot, let parent = UInt32(exactly: snapshot.parent(node)) {
      if let fill = opaqueFill(sv.views[parent]?.layer) { return fill }
      if let fill = opaqueFill(sv.reorderPaintLayer(parent)) { return fill }
      node = parent
    }
    return opaqueFill(sv.layer)
      ?? UIColor.systemBackground.resolvedColor(with: sv.traitCollection).cgColor
  }

}

@MainActor
final class ExactReorderRecognizer: ReorderGrip, UIGestureRecognizerDelegate {
  let handleNode: UInt64
  private unowned let hostSession: GestureSessionHost

  init(handleNode: UInt64, host: GestureSessionHost) {
    (self.handleNode, self.hostSession) = (handleNode, host)
    super.init(target: nil, action: nil)
    (delegate, cancelsTouchesInView) = (self, true)
  }

  private func feed(_ touches: Set<UITouch>, phase: UInt32) {
    guard hostSession.raw != nil, let sv = hostSession.sessionView else { return }
    guard let touch = phase == 0 ? (activeTouch == nil ? touches.first : nil) : activeTouch,
      touches.contains(touch)
    else { return }
    guard let pointerId = hostSession.reorder.contact.pointer(for: self, begin: phase == 0) else {
      state = .failed
      return
    }
    if phase == 0 { activeTouch = touch }
    let bits = hostSession.feedReorder(
      handleNode, phase, touch.location(in: sv), touch.timestamp, pointer: pointerId)
    if phase >= 2 {
      activeTouch = nil
      hostSession.reorder.contact.release(self)
    }
    let (active, dragging) = ((bits & 2) != 0, (bits & 4) != 0)
    if dragging {
      state =
        state == .possible ? .began : (state == .began || state == .changed ? .changed : state)
    } else if phase >= 2 {
      state = (state == .began || state == .changed) ? (phase == 2 ? .ended : .cancelled) : .failed
    } else if !active {
      hostSession.reorder.contact.release(self)
      interruptReorder()
    }
    hostSession.finishReorder(touch.timestamp, active: active)
  }

  override func touchesBegan(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 0) }
  override func touchesMoved(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 1) }
  override func touchesEnded(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 2) }
  override func touchesCancelled(_ t: Set<UITouch>, with e: UIEvent) { feed(t, phase: 3) }

  override func reset() {
    defer { super.reset() }
    guard activeTouch != nil else { return }
    activeTouch = nil
    guard hostSession.reorder.contact.release(self), let raw = hostSession.raw else { return }
    let now = CACurrentMediaTime()
    if hostSession.refreshReorder(now: now, inputHandle: handleNode) {
      exact_gesture_reorder_cancel(raw, now)
    }
  }

  func gestureRecognizer(
    _ g: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { (other.view as? UIScrollView)?.panGestureRecognizer === other }
}
