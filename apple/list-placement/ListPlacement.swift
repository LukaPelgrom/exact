import ObjectiveC
import UIKit

/// What a list's scroll view applied, per node generation: a reused node starts afresh.
@MainActor private final class AppliedPlacement {
  let generation: UInt32
  var sequence: UInt32 = 0, run: UInt32 = 0, epoch: UInt32 = 0
  var total: Double = 0
  var gesture = false
  var deferred: (run: UInt32, offset: Double)?
  var pendingHeight: CGFloat?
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

  func remainder(_ row: ExactSceneScrollPlacement) -> CGFloat {
    CGFloat(Double(row.total) - (run == row.run ? total : 0))
  }

  func settle(_ scroll: UIScrollView) {
    restoreRows()
    guard let height = pendingHeight else { return }
    pendingHeight = nil
    scroll.contentSize.height = height
  }

  init(_ generation: UInt32) { self.generation = generation }
}

/// The UIKit consumer of windowed lists' placement requests (LLP 1172.002.001 D2, D3),
/// session-scoped on `Snapshot` (P12). It applies a request after layout, at most
/// once per sequence of a node generation, and answers it with the offset it observed.
/// A live gesture owns the offset. It cancels earlier end requests and defers
/// anchor corrections until rest.
@MainActor private final class ListPlacementHost {
  // Kept sorted by node id so per-frame application iterates without allocating or sorting keys.
  var entries: [(id: UInt32, state: AppliedPlacement)] = []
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
  func existingState(_ id: UInt32) -> AppliedPlacement? {
    let i = index(id)
    return i < entries.count && entries[i].id == id ? entries[i].state : nil
  }
  func state(_ id: UInt32, _ generation: UInt32) -> AppliedPlacement {
    let i = index(id)
    let found = i < entries.count && entries[i].id == id
    if found && entries[i].state.generation == generation { return entries[i].state }
    let fresh = AppliedPlacement(generation)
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

  /// A gesture begins a new input epoch for its list, which core stamps on later requests.
  func beginListGesture(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard views[id] === scroll, let session, let snapshot, let node = snapshot.node(id) else {
      return
    }
    let state = ListPlacementHost.on(snapshot).state(id, node.generation)
    state.epoch &+= 1
    state.gesture = true
    answer(session, snapshot, scroll, state, epoch: state.epoch)
  }

  /// Deliver rest after the last report. The same scroll view can start another drag
  /// or be recycled before the queued callback runs.
  func resumeListPlacements(_ scroll: UIScrollView) {
    let id = UInt32(clamping: scroll.tag)
    guard let snapshot, let state = ListPlacementHost.existing(on: snapshot)?.existingState(id)
    else {
      return
    }
    let epoch = state.epoch
    DispatchQueue.main.async { [weak self, weak scroll, weak snapshot, weak state] in
      guard let self, let scroll, let snapshot, self.snapshot === snapshot,
        let state, state.epoch == epoch, self.views[id] === scroll, let session = self.session,
        !scroll.isDragging, !scroll.isDecelerating
      else { return }
      if state.gesture {
        state.gesture = false
        self.answer(session, snapshot, scroll, state, epoch: epoch)
      }
      self.applyListPlacements()
    }
  }

  /// Stage the rows with layout. Apply the native offset only after acknowledgement and rest.
  func applyListPlacements(staging: Bool = false) {
    guard let session, let snapshot, let host = ListPlacementHost.existing(on: snapshot),
      !host.entries.isEmpty
    else { return }
    var answered = false
    for (id, state) in host.entries {
      guard let scroll = views[id] as? UIScrollView,
        let node = snapshot.node(id), state.generation == node.generation
      else { continue }
      guard let row: ExactSceneScrollPlacement = snapshot.row(id, .scrollplacement) else {
        state.deferred = nil
        state.settle(scroll)
        continue
      }
      guard row.sequence > state.sequence else { continue }
      if staging {
        if row.kind == 1 { state.shiftRows(scroll, self, by: -state.remainder(row)) }
        continue
      }
      let epoch = state.epoch
      // A resting touch has no drag-end callback to retry a deferred request.
      let live = state.gesture || scroll.isDragging || scroll.isDecelerating
      let stale = row.kind == 0 && row.input_epoch < epoch
      if state.deferred?.run != row.run { state.deferred = nil }
      if live && !stale {
        guard row.kind == 1 else { continue }
        state.deferred = state.deferred ?? (row.run, mainAxis(scroll).offset)
        continue
      }
      // Measure from UIKit’s adjusted origin at both ends, as in a scroll report.
      let departed =
        state.deferred.map {
          abs(mainAxis(scroll).offset - $0.offset) > Double(scroll.bounds.height)
        } ?? false
      state.deferred = nil
      let cancelled = stale || (row.kind == 1 && departed)
      let target = scroll.contentOffset.y + state.remainder(row)
      state.settle(scroll)
      if !cancelled {
        let inset = scroll.adjustedContentInset
        let start = -inset.top
        let end = max(start, scroll.contentSize.height - scroll.bounds.height + inset.bottom)
        let y = row.kind == 0 ? end : min(max(target, start), end)
        if scroll.contentOffset.y != y { scroll.contentOffset.y = y }
        if row.kind == 1 {
          (state.run, state.total) = (row.run, Double(row.total))
        }
      }
      state.sequence = row.sequence
      answer(
        session, snapshot, scroll, state, epoch: epoch, sequence: row.sequence, cancelled: cancelled
      )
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
    _ state: AppliedPlacement, epoch: UInt32, sequence: UInt32 = 0, cancelled: Bool = false
  ) {
    let h = snapshot.header
    var target = ExactSceneTarget(
      revision: h.revision, node: UInt32(clamping: scroll.tag), generation: state.generation)
    // The offset a report of this position carries, so its echo is recognised.
    let axis = mainAxis(scroll)
    let offset = max(0, min(axis.maximum, axis.offset))
    if !exact_session_placed(
      session, h.session, h.generation, &target, sequence, epoch, sequence == 0 ? 0 : state.run,
      sequence == 0 ? 0 : state.total, offset, cancelled)
    {
      refuse(sessionError())
    }
  }
}
