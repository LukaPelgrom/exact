struct MacPointerTarget {
  var down = false
  var motion = false
  var up = false
  var wheel = false
  var cursor: NSCursor?
  var touch: UInt32 = 0

  var listens: Bool { down || motion || up || touch & 4 != 0 }
  var hits: Bool { listens || wheel || cursor != nil }
}

func macHasPointerTarget(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  exact_snapshot_row(snapshot.raw, SceneTable.pointertarget.rawValue, UInt64(id)) != nil
    || exact_snapshot_row(snapshot.raw, SceneTable.transform.rawValue, UInt64(id)) != nil
}

@MainActor private let macPointerCursors: [String: NSCursor] = [
  "col-resize": .resizeLeftRight, "ew-resize": .resizeLeftRight,
  "row-resize": .resizeUpDown, "ns-resize": .resizeUpDown,
  "e-resize": .resizeRight, "w-resize": .resizeLeft,
  "n-resize": .resizeUp, "s-resize": .resizeDown,
  "grab": .openHand, "grabbing": .closedHand, "pointer": .pointingHand,
  "text": .iBeam, "crosshair": .crosshair, "not-allowed": .operationNotAllowed,
  "copy": .dragCopy, "default": .arrow,
]

@MainActor func applyMacPointerTarget(_ view: NSView, _ snapshot: Snapshot, _ id: UInt32) {
  guard let box = view as? SceneBoxView else {
    return applyMacTextWheel(view, snapshot, id)
  }
  let transform: ExactSceneTransform? = snapshot.row(id, .transform)
  let row: ExactScenePointerTarget? = snapshot.row(id, .pointertarget)
  box.pointerTarget = MacPointerTarget(
    down: row?.down ?? 0 != 0, motion: row?.motion ?? 0 != 0, up: row?.up ?? 0 != 0,
    wheel: row?.wheel ?? 0 != 0 || row?.history ?? 0 != 0,
    cursor: row.flatMap { _ in macPointerCursors[snapshot.sideText(id, .pointertarget)] },
    touch: transform?.touch_action ?? 0)
}

@MainActor func macPointerBox(_ hit: NSView?, _ accepts: (SceneBoxView) -> Bool) -> SceneBoxView? {
  guard let box = hit as? SceneBoxView else { return nil }
  let path = sequence(first: box) { $0.isPressable ? nil : $0.superview as? SceneBoxView }
  return path.first { !$0.isDisabled && !$0.pointerEventsNone && accepts($0) }
}

@MainActor /* $final */ class MacPointerInput {
  private let wheelInput = MacWheelInput()

  fileprivate final class Contact {
    weak var owner: SceneBoxView?
    var target: (node: UInt32, generation: UInt32)
    var last: NSEvent
    var dragged = false
    var ending = false
    let touch: UInt32
    var panning = false
    var delivered: NSPoint
    var velocity: NSPoint = .zero
    private var lastMotion: TimeInterval

    @MainActor init(_ box: SceneBoxView, _ node: ExactSceneNode, _ event: NSEvent) {
      owner = box
      target = (node.node, node.generation)
      last = event
      touch = box.pointerTarget.touch
      delivered = event.locationInWindow
      lastMotion = event.timestamp
    }

    func record(_ event: NSEvent) {
      defer { last = event }
      let p = event.locationInWindow
      if !dragged {
        let dx = abs(p.x - delivered.x)
        let dy = abs(p.y - delivered.y)
        guard dx * dx + dy * dy > 16 else { return }
        dragged = true
        guard event.type == .leftMouseDragged, touch & 4 != 0 else { return }
        let axis = touch & 3
        panning = axis < 2 || (axis == 2 ? dy > dx : dx > dy)
      }
      guard panning else { return }
      let q = last.locationInWindow
      let dt = event.timestamp - last.timestamp
      if p != q {
        velocity = dt > 0 ? NSPoint(x: (p.x - q.x) / dt, y: (q.y - p.y) / dt) : .zero
        lastMotion = event.timestamp
      } else if event.timestamp - lastMotion > 0.1 {
        velocity = .zero
      }
    }
  }

  fileprivate var held: Contact?
  private var pending: Contact?
  private var hoverSpare: Contact?
  private var frame: CADisplayLink?
  fileprivate weak var sessionView: SessionView?

  func cursor(_ hit: NSView?) -> NSCursor? {
    let captured = held.flatMap { c in sessionView.flatMap { live(c, $0) } }
    if held?.ending == false, let cursor = captured?.pointerTarget.cursor { return cursor }
    return macPointerBox(hit) { $0.pointerTarget.cursor != nil }?.pointerTarget.cursor
  }

  fileprivate func grip(_ id: UInt32) -> Bool { false }
  fileprivate func track(_ c: Contact, _ phase: UInt32) -> Bool { false }
  fileprivate func key(_ event: NSEvent, _ active: () -> NSWindow?) -> Bool { false }
  fileprivate func animate() -> Bool { false }

  private func contact(_ host: SessionView, _ hit: NSView?, _ event: NSEvent) -> Contact? {
    guard let snapshot = host.snapshot,
      let box = macPointerBox(
        hit, { ($0.pointerTarget.listens || grip($0.nodeId)) && !snapshot.inert($0.nodeId) }),
      let node = snapshot.node(box.nodeId)
    else { return nil }
    guard event.type == .mouseMoved else { return Contact(box, node, event) }
    guard box.pointerTarget.motion else { return nil }
    let c = pending ?? hoverSpare ?? Contact(box, node, event)
    hoverSpare = nil
    if c.owner !== box { c.owner = box }
    c.target = (node.node, node.generation)
    c.last = event
    c.ending = false
    return c
  }

  private func live(_ contact: Contact, _ host: SessionView) -> SceneBoxView? {
    let (id, generation) = contact.target
    guard let box = contact.owner, host.views[id] === box, box.nodeId == id,
      let snapshot = host.snapshot, snapshot.node(id)?.generation == generation,
      !snapshot.inert(id), !box.isDisabled, !box.pointerEventsNone,
      !box.isHiddenOrHasHiddenAncestor, box.window === host.pointerRoot.window
    else { return nil }
    return box
  }

  private func post(_ host: SessionView, _ c: Contact, _ kind: SceneNativeEvent) {
    guard let box = live(c, host) else { return }
    let event = c.last
    let offset = box.convert(event.locationInWindow, from: nil)
    let point = host.pointerRoot.convert(event.locationInWindow, from: nil)
    let pressed = kind != .pointerup && event.type != .mouseMoved
    let pressure = pressed ? (event.pressure > 0 ? min(event.pressure, 1) : 0.5) : 0
    let payload =
      "\(offset.x),\(offset.y),\(point.x),\(point.y),\(pressure),\(pressed ? 1 : 0),\(macMouseModifiers(event))"
    send(host, c.target, kind, payload)
  }

  private func pan(
    _ host: SessionView, _ c: Contact, ending: Bool = false, interrupted: Bool = false
  ) {
    guard c.panning, live(c, host)?.pointerTarget.touch == c.touch else { return }
    let p = c.last.locationInWindow
    let scale = host.pointerRoot === host ? host.pageZoom.factor : 1
    if p != c.delivered {
      let previous = c.delivered
      c.delivered = p
      send(host, c.target, .pan, "\((p.x - previous.x) / scale),\((previous.y - p.y) / scale)")
    }
    guard ending, held === c, live(c, host)?.pointerTarget.touch == c.touch else { return }
    if interrupted && c.touch & 16 != 0 {
      send(host, c.target, .pancancel, "")
    } else if c.touch & 8 != 0 {
      send(host, c.target, .panrelease, "\(c.velocity.x / scale),\(c.velocity.y / scale)")
    }
  }

  @discardableResult fileprivate func send(
    _ host: SessionView, _ key: (UInt32, UInt32), _ kind: SceneNativeEvent, _ value: String
  ) -> Bool {
    guard let snapshot = host.snapshot, let session = host.session else { return false }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: key.0, generation: key.1)
    guard postAppNativeEvent(session, target, kind.rawValue, value, snapshot) else { return false }
    host.take()
    return true
  }

  fileprivate func schedule(_ host: SessionView, _ c: Contact? = nil) {
    guard pending == nil else { return }
    pending = c
    sessionView = host
    let root = host.pointerRoot
    if root.window?.occlusionState.contains(.visible) == true {
      if frame == nil {
        frame = root.displayLink(target: self, selector: #selector(step))
        frame?.add(to: .main, forMode: .common)
      }
      frame?.isPaused = false
    } else if c == nil {
      DispatchQueue.main.asyncAfter(deadline: .now() + 1.0 / 60) { [weak self] in self?.step() }
    } else {
      DispatchQueue.main.async { [weak self] in self?.step() }
    }
  }

  @objc fileprivate func step() {
    if let c = pending, let host = sessionView {
      pending = nil
      if c.owner?.pointerTarget.motion == true { post(host, c, .pointermove) }
      if held === c { pan(host, c) } else { hoverSpare = c }
    }
    if animate() {
      if frame == nil, let host = sessionView { schedule(host) }
    } else if held != nil {
      frame?.isPaused = true
    } else {
      frame?.invalidate()
      frame = nil
    }
  }

  func revalidate(_ host: SessionView) {
    if let c = held ?? pending, live(c, host) == nil { cancel() }
  }

  func cancel() {
    wheelInput.cancel()
    frame?.invalidate()
    frame = nil
    pending = nil
    hoverSpare = nil
    (held?.owner as? SceneControlView)?.setPressed(false)
    held = nil
  }

  @discardableResult func end(_ host: SessionView, release: NSEvent? = nil) -> Bool {
    if release == nil { wheelInput.cancel() }
    guard let c = held ?? pending, !c.ending else { return false }
    c.ending = true
    if pending != nil { step() }
    guard held === c else { return false }
    if let release { c.record(release) } else { c.velocity = .zero }
    pan(host, c, ending: true, interrupted: release == nil)
    guard held === c else { return false }
    if c.owner?.pointerTarget.up == true { post(host, c, .pointerup) }
    guard held === c else { return false }
    if release == nil || !track(c, 2) { cancel() }
    return true
  }

  func moved(_ host: SessionView, _ event: NSEvent, _ hit: NSView?) {
    guard held == nil, let c = contact(host, hit, event) else { return }
    schedule(host, c)
  }

  func route(_ host: SessionView, _ event: NSEvent, from sender: NSWindow? = nil) -> Bool {
    func activeWindow() -> NSWindow? {
      guard let window = sender ?? host.window, event.belongs(to: window) else { return nil }
      return host.activePointerRoot(in: window)?.window
    }
    switch event.type {
    case .scrollWheel: return wheelInput.route(host, event, sender ?? host.window)
    case .keyDown: return key(event, activeWindow)
    case .leftMouseDown:
      guard activeWindow() != nil else { return false }
      if pending != nil || held != nil { end(host) }
      guard held == nil, activeWindow() != nil else { return false }
      let hit = host.contentHit(at: event.locationInWindow)
      guard let c = contact(host, hit, event) else { return false }
      host.flushPendingFocusOut()
      guard held == nil, activeWindow() != nil, let box = live(c, host) else { return true }
      sessionView = host
      held = c
      (box as? SceneControlView)?.setPressed(true)
      _ = track(c, 0)
      if held === c, box.pointerTarget.down { post(host, c, .pointerdown) }
    case .leftMouseDragged, .leftMouseUp:
      guard let c = held, !c.ending, activeWindow() != nil else { return false }
      if event.type == .leftMouseUp {
        if end(host, release: event), !c.dragged, activeWindow() != nil, let box = live(c, host),
          box.isPressable, box.acceptsPointerPress(at: event.locationInWindow)
        {
          _ = host.performAccessiblePress(c.target.node, mouse: event)
        }
      } else {
        c.record(event)
        if track(c, 1) { c.panning = false }
        if held === c, c.panning || c.owner?.pointerTarget.motion == true { schedule(host, c) }
      }
    default: return false
    }
    return true
  }
}
