import UIKit

class SnapScroll: SnapScrollBase {
  var snapDragOrigin: CGPoint?
  var snapSettle: (release: CGPoint, target: CGPoint)?
}

struct SwipeRowState {
  var openScrollId: UInt32?
  var armedIds = Set<UInt32>()
  var pendingTrigger = Set<UInt32>()
  var naturalReveal: [UInt32: CGFloat] = [:]
  var feedback: UIImpactFeedbackGenerator?

  mutating func retire(_ id: UInt32) {
    if openScrollId == id { openScrollId = nil }
    armedIds.remove(id)
    pendingTrigger.remove(id)
    naturalReveal.removeValue(forKey: id)
  }

  mutating func clear() {
    openScrollId = nil
    armedIds.removeAll()
    pendingTrigger.removeAll()
    naturalReveal.removeAll()
    feedback = nil
  }
}

private func hasTrailingSwipe(
  _ snapshot: Snapshot, _ port: ExactSceneSnapPort
) -> Bool {
  port.swipe_trailing != 0 && snapshot.node(port.swipe_trailing) != nil
}

private func swipeMetrics(
  _ host: SessionView, _ scroll: UIScrollView, _ id: UInt32, _ port: ExactSceneSnapPort
) -> (width: CGFloat, naturalFrame: CGRect, gap: CGFloat, revealW: CGFloat, threshold: CGFloat)? {
  let width = scroll.bounds.width
  guard width > 0, let snapshot = host.snapshot,
    let trailingNode = snapshot.node(port.swipe_trailing)
  else { return nil }
  let naturalFrame = snapshot.pixelRect(trailingNode.frame, in: Int64(id))
  let gap = max(0, naturalFrame.minX - width)
  let revealW = host.swipeRows.naturalReveal[id] ?? (gap + naturalFrame.width)
  let threshold = max(width * 0.48, revealW + 72)
  return (width, naturalFrame, gap, revealW, threshold)
}

func clearSwipeRowsHook(_ host: SessionView) {
  host.swipeRows.clear()
}

func retireSwipeRowHook(_ host: SessionView, _ id: UInt32) {
  host.swipeRows.retire(id)
}

func adjustSwipeScrollExtentHook(
  _ host: SessionView, _ scroll: UIScrollView, _ id: UInt32, _ size: CGSize
) -> CGSize {
  guard let snapshot = host.snapshot,
    let port: ExactSceneSnapPort = snapshot.row(id, .snapport),
    port.swipe_trailing != 0
  else { return size }
  let revealW = max(0, size.width - scroll.bounds.width)
  if scroll.bounds.width > 0 && revealW > 0 {
    host.swipeRows.naturalReveal[id] = revealW
  }
  if scroll.decelerationRate != .fast { scroll.decelerationRate = .fast }
  if scroll.alwaysBounceHorizontal { scroll.alwaysBounceHorizontal = false }
  if scroll.showsHorizontalScrollIndicator { scroll.showsHorizontalScrollIndicator = false }
  if (port.swipe_flags & 1) != 0 && scroll.bounds.width > 0 {
    return CGSize(width: max(size.width, scroll.bounds.width * 2), height: size.height)
  }
  return size
}

func applySwipeRowVisualsHook(_ host: SessionView, _ scroll: UIScrollView, _ id: UInt32) {
  guard let snapshot = host.snapshot,
    let port: ExactSceneSnapPort = snapshot.row(id, .snapport),
    hasTrailingSwipe(snapshot, port),
    let trailingView = host.views[port.swipe_trailing],
    let m = swipeMetrics(host, scroll, id, port)
  else { return }
  let offsetX = scroll.contentOffset.x
  let alpha: CGFloat
  let targetFrame: CGRect
  if offsetX <= 0.5 {
    alpha = 0
    targetFrame = m.naturalFrame
  } else if offsetX <= m.revealW {
    alpha = min(1, offsetX / max(12, m.gap + 16))
    targetFrame = m.naturalFrame
  } else {
    alpha = 1
    let expandedW = max(m.naturalFrame.width, offsetX - m.gap)
    targetFrame = CGRect(
      x: m.width + m.gap, y: m.naturalFrame.minY, width: expandedW, height: m.naturalFrame.height)
  }
  if trailingView.alpha != alpha { trailingView.alpha = alpha }
  if trailingView.frame != targetFrame { trailingView.frame = targetFrame }
  #if APPEARANCE
    if let layer = host.layers[port.swipe_trailing] {
      if layer.opacity != Float(alpha) { layer.opacity = Float(alpha) }
      if layer.frame != targetFrame { layer.frame = targetFrame }
      let radius = min(targetFrame.height / 2, targetFrame.width / 2)
      if layer.cornerRadius != radius && layer.mask == nil { layer.cornerRadius = radius }
      if layer.mask != nil, let p: ExactScenePaint = snapshot.row(port.swipe_trailing, .paint) {
        host.paint(p, targetFrame.size, on: layer)
      }
    }
  #endif
}

func swipeRowWillBeginDraggingHook(_ host: SessionView, _ scroll: UIScrollView) {
  let id = UInt32(clamping: scroll.tag)
  if let openId = host.swipeRows.openScrollId, openId != id,
    let openScroll = host.views[openId] as? UIScrollView
  {
    openScroll.setContentOffset(.zero, animated: true)
    host.swipeRows.openScrollId = nil
  }
  guard let snapshot = host.snapshot,
    let port: ExactSceneSnapPort = snapshot.row(id, .snapport),
    hasTrailingSwipe(snapshot, port)
  else { return }
  host.swipeRows.armedIds.remove(id)
  if (port.swipe_flags & 1) != 0 && scroll.bounds.width > 0 {
    let minExtent = scroll.bounds.width * 2
    if scroll.contentSize.width < minExtent {
      scroll.contentSize = CGSize(width: minExtent, height: scroll.contentSize.height)
    }
    let generator = host.swipeRows.feedback ?? UIImpactFeedbackGenerator(style: .medium)
    generator.prepare()
    host.swipeRows.feedback = generator
  }
}

func swipeRowDidScrollHook(_ host: SessionView, _ scroll: UIScrollView) {
  let id = UInt32(clamping: scroll.tag)
  guard let snapshot = host.snapshot,
    let port: ExactSceneSnapPort = snapshot.row(id, .snapport),
    hasTrailingSwipe(snapshot, port)
  else { return }
  if (port.swipe_flags & 2) == 0 && scroll.contentOffset.x < 0 {
    scroll.contentOffset.x = 0
  }
  applySwipeRowVisualsHook(host, scroll, id)
  guard scroll.isDragging, (port.swipe_flags & 1) != 0,
    let m = swipeMetrics(host, scroll, id, port)
  else { return }
  let offsetX = scroll.contentOffset.x
  let armed = host.swipeRows.armedIds.contains(id)
  if !armed && offsetX >= m.threshold {
    host.swipeRows.armedIds.insert(id)
    let generator = host.swipeRows.feedback ?? UIImpactFeedbackGenerator(style: .medium)
    generator.impactOccurred()
    host.swipeRows.feedback = generator
  } else if armed && offsetX < m.threshold - 16 {
    host.swipeRows.armedIds.remove(id)
    UIImpactFeedbackGenerator(style: .light).impactOccurred()
  }
}

#if !REPORTS
  extension SessionView: UIScrollViewDelegate {
    func scrollViewWillBeginDragging(_ scroll: UIScrollView) {
      beginSnapDrag(self, scroll)
    }
  }
#endif

@MainActor func beginSnapDrag(_ host: SessionView, _ scroll: UIScrollView) {
  guard let view = scroll as? SnapScroll else { return }
  var origin = scroll.contentOffset
  if view.isDecelerating, let (release, target) = view.snapSettle {
    // Count an interrupted stop once, only on axes still travelling toward it.
    func resume(_ start: CGFloat, _ now: CGFloat, _ end: CGFloat) -> CGFloat {
      (start < now && now < end) || (end < now && now < start) ? end : now
    }
    origin.x = resume(release.x, origin.x, target.x)
    origin.y = resume(release.y, origin.y, target.y)
  }
  view.snapSettle = nil
  view.snapDragOrigin = origin
  #if !os(tvOS)
    let id = UInt32(clamping: scroll.tag)
    let inset = scroll.adjustedContentInset
    var pages = false
    if let scene = host.snapshot, let port: ExactSceneSnapPort = scene.row(id, .snapport),
      inset.left == 0, inset.right == 0, scroll.maximumZoomScale == 1,
      scroll.contentSize.height + inset.top + inset.bottom <= scroll.bounds.height + 0.5
    {
      let credit = reorderCredit(host, id)
      pages =
        credit.left == 0 && credit.right == 0
        && scene.snapAreas.pagesByWidth(
          id, port, width: scroll.bounds.width, content: scroll.contentSize.width)
    }
    if pages != scroll.isPagingEnabled { scroll.isPagingEnabled = pages }
  #endif
}

extension SessionView {
  @objc func scrollViewWillEndDragging(
    _ scroll: UIScrollView, withVelocity velocity: CGPoint,
    targetContentOffset target: UnsafeMutablePointer<CGPoint>
  ) {
    let view = scroll as? SnapScroll
    defer { view?.snapDragOrigin = nil }
    let id = UInt32(clamping: scroll.tag)
    guard let s = snapshot, let port: ExactSceneSnapPort = s.row(id, .snapport) else {
      return
    }
    if hasTrailingSwipe(s, port), let m = swipeMetrics(self, scroll, id, port) {
      let allowsFullSwipe = (port.swipe_flags & 1) != 0
      let offsetX = scroll.contentOffset.x
      let triggersFullSwipe =
        allowsFullSwipe
        && (offsetX >= m.threshold || (velocity.x > 1.35 && offsetX >= m.revealW + 24))
      if triggersFullSwipe {
        target.pointee = CGPoint(x: m.width, y: 0)
        swipeRows.armedIds.remove(id)
        if swipeRows.openScrollId == id { swipeRows.openScrollId = nil }
        guard !swipeRows.pendingTrigger.contains(id) else { return }
        swipeRows.pendingTrigger.insert(id)
        let trailingId = port.swipe_trailing
        let generation = s.node(trailingId)?.generation ?? 0
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(80)) {
          [weak self, weak scroll] in
          guard let self else { return }
          self.swipeRows.pendingTrigger.remove(id)
          guard let snap = self.snapshot,
            let node = snap.node(trailingId),
            node.generation == generation,
            self.views[trailingId] != nil,
            !snap.inert(trailingId),
            node.flags & SceneFlag.disabled == 0
          else { return }
          self.dispatchPress(trailingId, generation: node.generation, snapshot: snap)
          if let scroll, self.views[id] === scroll {
            scroll.setContentOffset(.zero, animated: true)
          }
        }
        return
      }
      let shouldOpen =
        velocity.x > 0.25 || (velocity.x >= -0.25 && offsetX >= m.revealW * 0.45)
      target.pointee = CGPoint(x: shouldOpen ? m.revealW : 0, y: 0)
      swipeRows.armedIds.remove(id)
      if shouldOpen {
        swipeRows.openScrollId = id
      } else if swipeRows.openScrollId == id {
        swipeRows.openScrollId = nil
      }
      return
    }
    defer { finishDeleteSwipe(self, scroll, &target.pointee.x) }
    // UIKit projects from the interrupted destination. A second clamp
    // from the fractional drag origin would consume the previous page twice.
    #if !os(tvOS)
      guard !scroll.isPagingEnabled else { return }
    #endif
    let size = scroll.bounds.size
    let inset = scroll.adjustedContentInset
    let credit = reorderCredit(self, id)
    let range = CGRect(
      x: -inset.left, y: -inset.top,
      width: max(0, scroll.contentSize.width - size.width + inset.left + inset.right),
      height: max(0, scroll.contentSize.height - size.height + inset.top + inset.bottom))
    let visible = CGRect(
      x: inset.left + credit.left, y: inset.top + credit.top,
      width: max(0, size.width - inset.left - inset.right - credit.left - credit.right),
      height: max(0, size.height - inset.top - inset.bottom - credit.top - credit.bottom))
    target.pointee = s.snapAreas.target(
      id, port, target.pointee, range: range, visible: visible, dragOrigin: view?.snapDragOrigin)
    if view?.snapDragOrigin != nil {
      view?.snapSettle = (scroll.contentOffset, target.pointee)
    }
  }
}

private func finishDeleteSwipe(_: some UIView, _: UIScrollView, _: inout CGFloat) {}
