import AppKit

struct MacWheelSample {
  enum Phase: String { case none, began, changed, ended, cancelled }

  let phase: Phase
  let momentum: Bool
  let discrete: Bool

  init(_ phase: NSEvent.Phase, _ momentumPhase: NSEvent.Phase) {
    momentum = !momentumPhase.isEmpty
    discrete = phase.isEmpty && !momentum
    switch momentum ? momentumPhase : phase {
    case []: self.phase = .none
    case .began: self.phase = .began
    case .ended: self.phase = .ended
    case .cancelled: self.phase = .cancelled
    default: self.phase = .changed
    }
  }

  func payload(_ event: NSEvent, offset: NSPoint) -> String {
    let mode = event.hasPreciseScrollingDeltas ? 0 : 1
    return
      "\(offset.x),\(offset.y),\(-event.scrollingDeltaX),\(-event.scrollingDeltaY),\(mode),\(macMouseModifiers(event)),\(phase.rawValue),\(momentum ? 1 : 0)"
  }
}

// Choose once, before AppKit starts moving any clip. A phase-less mouse
// turn is independent of the drag and its subsequent momentum.
struct MacWheelRoute {
  private var consumed: Bool?
  private var released = false

  mutating func prepare(_ sample: MacWheelSample) -> Bool {
    guard !sample.discrete, !sample.momentum else { return false }
    if sample.phase == .began || (released && sample.phase == .changed) {
      self = MacWheelRoute()
    }
    return consumed == nil && !released
  }

  mutating func consume(
    _ sample: MacWheelSample, dx: CGFloat, dy: CGFloat, veto: Bool,
    canScroll: Bool, startHistory: () -> Bool
  ) -> Bool {
    if sample.discrete { return veto }
    if sample.phase == .ended || sample.phase == .cancelled { released = true }
    if !sample.momentum && !released && consumed == nil {
      if veto {
        consumed = true
      } else if abs(dx) > 0.001 || abs(dy) > 0.001 {
        consumed = !canScroll && abs(dx) > abs(dy) * 1.5 && startHistory()
      }
    }
    return consumed ?? false
  }
}

@MainActor final class MacWheelInput {
  private var routing = MacWheelRoute()
  private let history = MacHistoryInput()
  private var wheelRun: UInt64 = 0
  private var runPhase: MacWheelSample.Phase?

  func cancel() {
    history.cancel()
    runPhase = nil
    routing = MacWheelRoute()
  }

  func route(_ host: SessionView, _ event: NSEvent, _ window: NSWindow?) -> Bool {
    guard let window, event.belongs(to: window) else { return false }
    let sample = MacWheelSample(event.phase, event.momentumPhase)
    // Even an unposted mayBegin ends the previous run.
    let repeatable =
      (event.phase == .changed && event.momentumPhase.isEmpty)
      || (event.phase.isEmpty && event.momentumPhase == .changed)
      || (sample.discrete && !event.hasPreciseScrollingDeltas)
    if !repeatable || runPhase != sample.phase { wheelRun &+= 1 }
    runPhase = repeatable ? sample.phase : nil
    guard let root = host.activePointerRoot(in: window), event.phase != .mayBegin else {
      return false
    }
    if !sample.momentum && (sample.phase == .began || sample.phase == .cancelled) {
      history.cancel()
    }
    let dx = event.scrollingDeltaX
    let dy = event.scrollingDeltaY
    let choosing = routing.prepare(sample) && abs(dx) > abs(dy) * 1.5
    let point = event.locationInWindow
    var candidate = host.contentHit(at: point)
    var canScroll = false
    var veto = false
    var navigation: (ExactSceneTarget, UInt64)?
    guard let snapshot = host.snapshot else { return false }
    while let view = candidate, view !== root {
      candidate = view.superview
      let (scroll, movable) = macWheelScroll(view, dx, dy, choosing && !canScroll)
      canScroll = canScroll || movable
      let box = view as? SceneBoxView
      let scene = box?.nodeId ?? scroll ?? (view as? SceneTextView)?.wheelNode
      guard box?.pointerEventsNone != true,
        let id = scene ?? macFieldNodeId(view) ?? macFormControlNodeId(view),
        let row: ExactScenePointerTarget = snapshot.row(id, .pointertarget),
        row.wheel != 0 || row.history != 0,
        host.views[id] === view, let node = snapshot.node(id),
        node.flags & SceneFlag.disabled == 0, !snapshot.inert(id)
      else { continue }
      let target = ExactSceneTarget(
        revision: snapshot.header.revision, node: id, generation: node.generation)
      if row.history & (dx > 0 ? 1 : 2) != 0 { navigation = (target, row.history_visit) }
      if row.wheel != 0 {
        veto = veto || row.wheel == 2
        let value = sample.payload(event, offset: view.convert(point, from: nil))
        post(host, target, .wheel, value, wheelRun)
      }
    }
    return routing.consume(sample, dx: dx, dy: dy, veto: veto, canScroll: canScroll) {
      guard window.isKeyWindow, let (target, visit) = navigation else { return false }
      let origin = root.convert(point, from: nil)
      return history.begin(event) { [weak self, weak host] sample in
        guard let self, let host else { return }
        self.post(host, target, .historyswipe, "\(origin.x),\(origin.y),\(sample)", visit)
      }
    }
  }

  // Even a direct session runs after sendEvent returns. Never hold a snapshot
  // across queue turns or deliver to a replacement that reused the node number.
  private func post(
    _ host: SessionView, _ target: ExactSceneTarget, _ kind: SceneNativeEvent, _ value: String,
    _ request: UInt64
  ) {
    DispatchQueue.main.async { [weak host] in
      guard let host, !host.retired else { return }
      host.flushPendingFocusOut()
      guard !host.retired, let session = host.session, let snapshot = host.snapshot,
        snapshot.node(target.node)?.generation == target.generation, !snapshot.inert(target.node)
      else { return }
      let live = ExactSceneTarget(
        revision: snapshot.header.revision, node: target.node, generation: target.generation)
      if postAppNativeEventWithRequest(session, live, kind.rawValue, request, value, snapshot) {
        host.take()
      }
    }
  }
}
