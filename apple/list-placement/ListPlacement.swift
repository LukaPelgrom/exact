import ObjectiveC
import UIKit

typealias ListPlacementRow = ExactSceneScrollPlacement

/// Keep UIKit's content range and mounted rows stable until the request settles.
private final class UIKitPlacement: AppliedPlacement {
  var pendingHeight: CGFloat?
  var coast: (revision: UInt64, range: ClosedRange<Double>?)?
  private var shifted: [(layer: CALayer, y: CGFloat)] = []

  // Move only the mounted content. UIKit positions the scroll indicator separately.
  func shiftRows(_ scroll: UIScrollView, _ host: SessionView, by shift: CGFloat) {
    guard shift != 0, shifted.isEmpty else { return }
    #if APPEARANCE
      guard let layers = (scroll as? SceneScroll)?.sceneContentLayers() else { return }
    #else
      let layers = scroll.subviews.compactMap { view in
        host.views[UInt32(clamping: view.tag)] === view ? view.layer : nil
      }
    #endif
    for layer in layers {
      shifted.append((layer, layer.position.y))
      layer.position.y += shift
    }
  }

  func restoreRows() {
    guard !shifted.isEmpty else { return }
    for (layer, y) in shifted { layer.position.y = y }
    shifted.removeAll(keepingCapacity: true)
  }

  func settle(_ scroll: UIScrollView) {
    restoreRows()
    guard let height = pendingHeight else { return }
    pendingHeight = nil
    scroll.contentSize.height = height
  }
}

/// The UIKit consumer of windowed lists' placement requests (LLP 1172.002.001 D2, D3),
/// session-scoped on `Snapshot` (P12). It applies a request after layout, at most
/// once per sequence of a node generation, and answers it with the offset it observed.
/// A live gesture owns the offset. It cancels earlier end requests and defers
/// anchor corrections until rest.
@MainActor private final class ListPlacementHost {
  // Kept sorted by node id so per-frame application iterates without allocating or sorting keys.
  var entries: [(id: UInt32, state: UIKitPlacement)] = []
  var resting = Set<UInt32>()

  // Both a newer revision and a successful empty take have seen the last
  // scroll report. An older revision's delayed acknowledgement has not.
  func releaseRest() -> Bool {
    guard !resting.isEmpty else { return false }
    for id in resting { existingState(id)?.gesture = false }
    resting.removeAll(keepingCapacity: true)
    return true
  }

  private static let token = NSObject()
  private static let key = UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())

  private func index(_ id: UInt32) -> Int {
    var (lo, hi) = (0, entries.count)
    while lo < hi {
      let mid = (lo + hi) >> 1
      if entries[mid].id < id { lo = mid + 1 } else { hi = mid }
    }
    return lo
  }
  func existingState(_ id: UInt32) -> UIKitPlacement? {
    let i = index(id)
    return i < entries.count && entries[i].id == id ? entries[i].state : nil
  }
  func state(_ id: UInt32, _ generation: UInt32) -> UIKitPlacement {
    let i = index(id)
    let found = i < entries.count && entries[i].id == id
    if found && entries[i].state.generation == generation { return entries[i].state }
    let fresh = UIKitPlacement(generation)
    if found { entries[i].state = fresh } else { entries.insert((id, fresh), at: i) }
    return fresh
  }
  static func existing(on snapshot: Snapshot) -> ListPlacementHost? {
    objc_getAssociatedObject(snapshot, key) as? ListPlacementHost
  }
  static func on(_ snapshot: Snapshot) -> ListPlacementHost {
    if let host = existing(on: snapshot) { return host }
    let host = ListPlacementHost()
    objc_setAssociatedObject(snapshot, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }
}

extension SessionView {
  /// Track the lists whose placement rows a revision upserted or removed.
  func noteListPlacements(_ nodes: [UInt32]) {
    guard let snapshot else { return }
    var host = ListPlacementHost.existing(on: snapshot)
    _ = host?.releaseRest()
    // Acknowledging a request removes its row, but the list keeps its input epoch.
    host?.entries.removeAll { id, state in
      // The next layout or a recycled mount needs the scene's coordinates.
      state.restoreRows()
      return snapshot.node(id)?.generation != state.generation
    }
    for id in nodes {
      guard let _: ExactSceneScrollPlacement = snapshot.row(id, .scrollplacement),
        let node = snapshot.node(id)
      else { continue }
      let active = host ?? ListPlacementHost.on(snapshot)
      _ = active.state(id, node.generation)
      host = active
    }
  }

  // Shrinking contentSize can clamp UIKit's offset before the anchor moves.
  // Keep the native range until placement can use the reader's full travel.
  func listSize(_ scroll: UIScrollView, _ id: UInt32, _ size: CGSize) -> CGSize {
    guard let snapshot, let state = ListPlacementHost.existing(on: snapshot)?.existingState(id)
    else { return size }
    state.pendingHeight = nil
    guard size.height < scroll.contentSize.height,
      let row: ExactSceneScrollPlacement = snapshot.row(id, .scrollplacement),
      row.sequence > state.sequence, row.kind == 1, state.remainder(row) < 0
    else { return size }
    state.pendingHeight = size.height
    return CGSize(width: size.width, height: scroll.contentSize.height)
  }

  /// A final native tick can arrive after UIKit clears isDragging and before
  /// the gesture ends. Its report must still measure the reader's travel.
  func hasListGesture(_ id: UInt32, _ generation: UInt32) -> Bool {
    guard let snapshot, let state = ListPlacementHost.existing(on: snapshot)?.existingState(id)
    else { return false }
    return state.gesture && state.generation == generation
  }

  // Velocity projections use the full quiet interval. A slow sample may
  // request one earlier refill even if it produces no scene revision.
  func refillCoastingList(
    _ id: UInt32, _ generation: UInt32, _ offset: Double, _ lead: Double,
    query: (UnsafeMutableRawPointer, UInt32, inout Double, inout Double) -> Bool
  ) -> Bool {
    guard lead == 0, let snapshot, let session,
      let state = ListPlacementHost.existing(on: snapshot)?.existingState(id),
      state.gesture, state.generation == generation
    else { return false }
    let revision = snapshot.header.revision
    if state.coast?.revision != revision {
      var (lo, hi) = (0.0, 0.0)
      state.coast = (revision, query(session, id, &lo, &hi) ? lo...hi : nil)
    }
    guard let range = state.coast?.range, !range.contains(offset) else { return false }
    state.coast = (revision, nil)
    return true
  }

  /// A gesture begins a new input epoch for its list, which core stamps on later requests.
  func beginListGesture(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard views[id] === scroll, let session, let snapshot, let node = snapshot.node(id) else {
      return
    }
    let host = ListPlacementHost.on(snapshot)
    host.resting.remove(id)
    let state = host.state(id, node.generation)
    state.beginGesture()
    answer(session, snapshot, scroll, state.gestureAnswer)
  }

  /// Deliver rest after the last report. The same scroll view can start another drag
  /// or be recycled before the queued callback runs.
  func resumeListPlacements(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard let snapshot, let host = ListPlacementHost.existing(on: snapshot),
      let state = host.existingState(id)
    else { return }
    let epoch = state.epoch
    DispatchQueue.main.async { [weak self, weak scroll, weak snapshot] in
      guard let self, let scroll, let snapshot else { return }
      @MainActor func atRest() -> Bool {
        self.snapshot === snapshot && self.views[id] === scroll && host.existingState(id) === state
          && state.epoch == epoch && snapshot.node(id)?.generation == state.generation
          && !scroll.isDragging && !scroll.isDecelerating
      }
      // The last report can retire a correction or replace the scroll view.
      if let report = self.reports.pending[id], atRest() {
        self.flushReports(finishedOnly: !report.interactive)
      }
      guard atRest(), let session = self.session, host.resting.insert(id).inserted else { return }
      if state.gesture { self.answer(session, snapshot, scroll, state.gestureAnswer) }
      self.take()
    }
  }

  /// An empty take only has work if a gesture was waiting for its last report.
  func applyListPlacements(staging: Bool = false, afterEmptyTake: Bool = false) {
    guard let session, let snapshot, let host = ListPlacementHost.existing(on: snapshot),
      !host.entries.isEmpty
    else { return }
    if afterEmptyTake && !host.releaseRest() { return }
    var answered = false
    for (id, state) in host.entries {
      guard let scroll = views[id] as? UIScrollView,
        let node = snapshot.node(id), state.generation == node.generation
      else { continue }
      let row: ListPlacementRow? = snapshot.row(id, .scrollplacement)
      if staging, let row {
        if row.sequence > state.sequence && row.kind == 1 {
          state.shiftRows(scroll, self, by: -CGFloat(state.remainder(row)))
        }
        continue
      }
      // A resting touch has no drag-end callback to retry a deferred request.
      guard
        let placed = state.take(
          row,
          live: state.gesture || scroll.isDragging || scroll.isDecelerating
            || host.resting.contains(id))
      else {
        if row == nil { state.settle(scroll) }
        continue
      }
      let requested = scroll.contentOffset.y + CGFloat(placed.shift)
      // UIKit can call the delegate synchronously while resizing or moving the port.
      let applying = reports.applying
      reports.applying = true
      defer { reports.applying = applying }
      state.settle(scroll)
      if !placed.answer.cancelled {
        let inset = scroll.adjustedContentInset
        let end = max(-inset.top, scroll.contentSize.height - scroll.bounds.height + inset.bottom)
        let y = placed.end ? end : min(end, max(-inset.top, requested))
        if y != scroll.contentOffset.y {
          scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: y), animated: false)
        }
      }
      answer(session, snapshot, scroll, placed.answer)
      answered = true
    }
    if answered {
      DispatchQueue.main.async { [weak self, weak snapshot] in
        guard let self, let snapshot, self.snapshot === snapshot else { return }
        self.take()
      }
    }
  }

  private func answer(
    _ session: UnsafeMutableRawPointer, _ snapshot: Snapshot, _ scroll: UIScrollView,
    _ reply: AppliedPlacement.Answer
  ) {
    let h = snapshot.header
    var target = ExactSceneTarget(
      revision: h.revision, node: UInt32(clamping: scroll.tag), generation: reply.generation)
    // The offset a report of this position carries, so its echo is recognised.
    let axis = mainAxis(scroll)
    let offset = max(0, min(axis.maximum, axis.offset))
    if !exact_session_placed(
      session, h.session, h.generation, &target, reply.sequence, reply.epoch, reply.run,
      reply.applied, offset, reply.cancelled)
    {
      refuse(sessionError())
    }
  }
}
