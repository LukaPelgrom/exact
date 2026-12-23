import ObjectiveC.runtime
import UIKit
import UIKit.UIGestureRecognizerSubclass

@MainActor
private func resizeHeightDrag(_ layer: CALayer, to height: CGFloat, pinnedBottom: Bool) {
  guard layer.bounds.height != height else { return }
  func fixedEdge() -> CGPoint {
    let bounds = layer.bounds
    let point = CGPoint(x: bounds.midX, y: pinnedBottom ? bounds.maxY : bounds.minY)
    return layer.convert(point, to: layer.superlayer)
  }
  let before = fixedEdge()
  layer.bounds.size.height = height
  let after = fixedEdge()
  layer.position = CGPoint(
    x: layer.position.x + before.x - after.x, y: layer.position.y + before.y - after.y)
}

@MainActor private func cancelFoldAnimations(_: some UIView, _: CALayer, verticalOnly: Bool) {}
@MainActor private func syncFoldGestureDrag(_: some AnyObject, _: AnyObject, height: CGFloat) {}
@MainActor private func cancelFoldGestureHeight(_: some AnyObject, _: UIView, _: CALayer?) {}
@MainActor private func clearFoldGestureDrag(_: some AnyObject, _: AnyObject) {}
@MainActor private func syncFoldHeightDrag(
  _: some AnyObject, node: UInt32, view: UIView?, active: Bool
) {}

private let gestureSessionAssocKey = UnsafeRawPointer(bitPattern: 0x6578_6773)!

@MainActor
private final class GestureDisplayLinkProxy: NSObject {
  weak var owner: GestureSessionHost?
  init(_ owner: GestureSessionHost) { self.owner = owner }
  @objc func step(_ link: CADisplayLink) { owner?.tickDisplayLink(link) }
}

/// Session-scoped native gesture host shared by all gesture views in one `SessionView` (`LLP 1215.002` D2, P12).
@MainActor
final class GestureSessionHost {
  private(set) var raw: UnsafeMutableRawPointer?
  private var bridges: [UInt64: ExactGestureBridge] = [:]
  private var touches: [ObjectIdentifier: (id: UInt32, owner: ObjectIdentifier)] = [:]
  private var nextTouchId: UInt32 = 1
  private var displayLink: CADisplayLink?
  private var deadlineTimer: Timer?
  let onCommit: ((UInt64, UInt32, String) -> Void)?
  weak var sessionView: SessionView?
  var reorder = ReorderState()

  private init(_ host: SessionView) {
    sessionView = host
    onCommit = host.gestureCommit
    raw = exact_gesture_session_create()
  }

  private static func installed(_ host: SessionView) -> GestureSessionHost? {
    objc_getAssociatedObject(host, gestureSessionAssocKey) as? GestureSessionHost
  }

  static func forHost(_ host: SessionView) -> GestureSessionHost {
    if let existing = installed(host) { return existing }
    let created = GestureSessionHost(host)
    objc_setAssociatedObject(
      host, gestureSessionAssocKey, created, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return created
  }

  static func closeHost(_ host: SessionView) {
    guard let session = installed(host) else { return }
    session.close()
    objc_setAssociatedObject(host, gestureSessionAssocKey, nil, .OBJC_ASSOCIATION_ASSIGN)
  }

  func register(_ bridge: ExactGestureBridge) { bridges[bridge.nodeId] = bridge }

  static func sample(in view: SessionView, for id: UInt32) -> ExactGestureBridge.Sample? {
    guard let bridge = installed(view)?.bridges[UInt64(id)], bridge.targetDepth == 0
    else { return nil }
    return bridge.sample(now: CACurrentMediaTime())
  }

  func unregister(_ bridge: ExactGestureBridge) {
    if bridges[bridge.nodeId] === bridge { bridges.removeValue(forKey: bridge.nodeId) }
    if let raw { exact_gesture_detach_node(raw, bridge.nodeId) }
    if bridges.isEmpty && reorder.isEmpty { setDisplayLink(false) }
  }
  func claimTouch(_ touch: UITouch, owner: ExactGestureBridge) -> UInt32? {
    let (key, ownerKey) = (ObjectIdentifier(touch), ObjectIdentifier(owner))
    if let held = touches[key] { return held.owner == ownerKey ? held.id : nil }
    defer { nextTouchId &+= 1 }
    touches[key] = (nextTouchId, ownerKey)
    return nextTouchId
  }
  func releaseTouch(_ touch: UITouch) {
    touches.removeValue(forKey: ObjectIdentifier(touch))
  }
  func releaseTouches(ownedBy owner: ExactGestureBridge, cancelAt now: Double) {
    for (key, held) in touches where held.owner == ObjectIdentifier(owner) {
      if let raw {
        _ = exact_gesture_step_pointer(raw, held.id, 3, 0, 0, now, .infinity, .infinity, nil, 0)
      }
      touches.removeValue(forKey: key)
    }
  }
  func hasActiveTouches(for owner: ExactGestureBridge) -> Bool {
    touches.values.contains { $0.owner == ObjectIdentifier(owner) }
  }

  func setDisplayLink(_ active: Bool) {
    if active {
      guard displayLink == nil else { return }
      let link = CADisplayLink(
        target: GestureDisplayLinkProxy(self), selector: #selector(GestureDisplayLinkProxy.step(_:))
      )
      link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
      link.add(to: .main, forMode: .common)
      displayLink = link
    } else {
      displayLink?.invalidate()
      displayLink = nil
    }
  }

  fileprivate func tickDisplayLink(_ link: CADisplayLink) {
    guard raw != nil else { return setDisplayLink(false) }
    if !sampleBridges(link.timestamp, active: tickReorder(link.timestamp)) { setDisplayLink(false) }
  }

  private func sampleBridges(_ time: Double, active: Bool) -> Bool {
    bridges.values.reduce(active) { $1.sampleAndApply(now: time) || $0 }
  }

  func playHaptic(_ kind: UInt32, in view: SessionView) {
    if let cue = HapticCue(gesture: kind) { HapticFeedback.forSession(view).play(cue, in: view) }
  }

  func drainCommits() {
    guard raw != nil, let onCommit else { return }
    for (node, wire, payload) in gestureCommits() {
      // UIKit can still send touchUpInside after a hold or swipe commits.
      if let event = SceneNativeEvent(rawValue: wire),
        event == .longpress || event == .swipeleft || event == .swiperight,
        let bridge = bridges[node], let root = bridge.view, let origin = bridge.pressOrigin,
        let button = sequence(first: origin, next: \.superview).first(where: { $0 is UIControl })
          as? UIControl,
        button.isTracking, button.isDescendant(of: root),
        button.actions(forTarget: sessionView, forControlEvent: .touchUpInside) != nil
      {
        button.cancelTracking(with: nil)
      }
      onCommit(node, wire, payload)
    }
  }

  func reconcilePhoto(_ node: UInt64) {
    guard let bridge = bridges[node], let id = UInt32(exactly: node),
      let generation = sessionView?.snapshot?.node(id)?.generation
    else { return }
    // Queue behind runPosted. A release can keep the same authored transform,
    // in which case the scene delta has no style change for this bridge.
    DispatchQueue.main.async { [weak self, weak bridge] in
      guard let self, let bridge, self.bridges[node] === bridge, let host = self.sessionView,
        let view = bridge.view, host.views[id] === view,
        host.snapshot?.node(id)?.generation == generation, !self.hasActiveTouches(for: bridge)
      else { return }
      guard bridge.targetDepth == 0 else { return bridge.syncPhoto(in: host) }
      host.gestureFace(id)
    }
  }

  func observe(_ id: UInt64, mask: UInt32, values: [(Float, Float)], at time: Double?) {
    guard let raw else { return }
    for (i, pair) in values.enumerated() where mask & (1 << i) != 0 {
      let active = exact_gesture_observe_style(
        raw, id, UInt32(i), Double(pair.0), Double(pair.1), time ?? 0)
      if time != nil && active { setDisplayLink(true) }
    }
  }

  func scheduleDeadline(now: Double) {
    deadlineTimer?.invalidate()
    deadlineTimer = nil
    guard let raw else { return }
    let deadline = exact_gesture_next_deadline(raw)
    guard deadline >= 0 else { return }
    deadlineTimer = Timer.scheduledTimer(
      withTimeInterval: max(0.001, deadline - now), repeats: false
    ) {
      [weak self] _ in
      MainActor.assumeIsolated { self?.fireDeadline(at: deadline) }
    }
  }

  private func fireDeadline(at target: Double) {
    deadlineTimer = nil
    guard let raw else { return }
    _ = exact_gesture_advance(raw, target)
    drainHaptics()
    drainCommits()
    if sampleBridges(target, active: applyReorderVisuals(now: target)) { setDisplayLink(true) }
    scheduleDeadline(now: target)
  }

  fileprivate func noAnim(_ body: () -> Void) {
    // A per-view commit can display a gesture before the rest of its frame.
    let previous = CATransaction.disableActions()
    CATransaction.setDisableActions(true)
    defer { CATransaction.setDisableActions(previous) }
    body()
  }

  func resetRecycledRow(_ view: UIView) {
    ExactGestureBridge.detach(view)
    resetGrip(on: view)
    (view.transform, view.alpha, view.accessibilityCustomActions) = (.identity, 1, nil)
  }

  func syncReorder(in sv: SessionView) {
    for bridge in bridges.values where bridge.targetDepth != 0 { bridge.syncPhoto(in: sv) }
    syncGrips(in: sv)
  }

  func close() {
    deadlineTimer?.invalidate()
    deadlineTimer = nil
    setDisplayLink(false)
    closeReorder()
    bridges.removeAll()
    touches.removeAll()
    guard let ptr = raw else { return }
    raw = nil
    exact_gesture_session_free(ptr)
  }

  deinit {
    deadlineTimer?.invalidate()
    displayLink?.invalidate()
    if let ptr = raw { exact_gesture_session_free(ptr) }
  }
}

/// Hybrid UIKit shell over session-scoped Rust `AppleGestureSession` (`LLP 1215.002` D2, P9, P12).
@MainActor
final class ExactGestureBridge: UIGestureRecognizer, UIGestureRecognizerDelegate {
  private let hostSession: GestureSessionHost
  let nodeId: UInt64
  let dsl: String
  private var primaryGestureId: UInt32 = 1
  private var lastTime: Double = 0
  private var currentTy: Double = 0
  private var dragOriginCenter: CGPoint?
  private var minimumDetent: Double?
  fileprivate weak var pressOrigin: UIView?
  private weak var handoffScroll: UIScrollView?
  private var handoffLastY: Double = 0
  private var handoffConsumedY: Double = 0
  private var handoffLockedOffset: CGFloat = 0
  private var handoffSheetOwns: Bool = false
  fileprivate var targetDepth: UInt32 = 0
  private weak var photo: UIView?
  private var geometry: [Double]?
  private var visual: UIView? { targetDepth == 0 ? view : photo }

  fileprivate func syncPhoto(in host: SessionView) {
    guard let snap = host.snapshot, let id = dragTarget(host, nodeId, targetDepth),
      let target = host.views[id], let image = snap.node(id),
      let parent = UInt32(exactly: snap.parent(id)), let clip = snap.node(parent),
      let handle = snap.node(UInt32(nodeId))
    else { return }
    if photo !== target { geometry = nil }
    photo = target
    paintLayer = host.reorderPaintLayer(id)
    let transform: ExactSceneTransform? = snap.row(id, .transform)
    hostSession.observe(
      nodeId, mask: 3,
      values: [(transform?.tx ?? 0, transform?.ty ?? 0), (transform?.scale ?? 1, 0)],
      at: max(lastTime, CACurrentMediaTime()))
    let size = [Double(clip.width), Double(clip.height), Double(image.width), Double(image.height)]
    guard size != geometry else { return }
    geometry = size
    // Applying a revision cannot re-enter the input path. Coalesce resizes
    // and reject callbacks from recycled handles before delivering the fact.
    let generation = handle.generation
    DispatchQueue.main.async { [weak self, weak host] in
      guard let self, let host, self.geometry == size, self.view != nil,
        host.views[UInt32(self.nodeId)] === self.view,
        host.snapshot?.node(UInt32(self.nodeId))?.generation == generation
      else { return }
      self.hostSession.onCommit?(
        self.nodeId, SceneNativeEvent.transformgeometry.rawValue,
        size.map { String($0) }.joined(separator: ","))
    }
  }
  weak var paintLayer: CALayer?

  private init(nodeId: UInt64, dsl: String, session: GestureSessionHost) {
    self.nodeId = nodeId
    self.dsl = dsl
    hostSession = session
    super.init(target: nil, action: nil)
    if let raw = hostSession.raw {
      var copy = dsl
      let gid = copy.withUTF8 { exact_gesture_register_dsl(raw, nodeId, $0.baseAddress, $0.count) }
      if gid > 0 { primaryGestureId = gid }
      var lo = 0.0
      var hi = 0.0
      minimumDetent = exact_gesture_handoff_bounds(raw, nodeId, &lo, &hi) ? lo : nil
    }
    hostSession.register(self)
    delegate = self
    cancelsTouchesInView = false
  }

  static func sync(_ view: UIView, in host: SessionView, row: ExactSceneGesture, dsl: String) {
    let session = GestureSessionHost.forHost(host)
    let id = UInt64(row.node)
    let depth = row.target_depth
    let recognizers = (view.gestureRecognizers ?? []).filter {
      $0 is ExactHeightDrag || $0 is ExactGestureBridge
    }
    let only = recognizers.count == 1 ? recognizers.first : nil
    if depth != 0 && dsl.isEmpty {
      if let pan = only as? ExactHeightDrag, pan.session === session, pan.node == id,
        pan.depth == depth
      {
        return
      }
      detach(view)
      return view.addGestureRecognizer(ExactHeightDrag(session, id, depth))
    }
    let values: [(Float, Float)] =
      row.style_mask == 0
      ? []
      : [
        (row.tx, row.ty), (row.scale, .zero), (row.rotate, .zero), (row.opacity, .zero),
        (row.height, .zero),
      ]
    let current = only as? ExactGestureBridge
    let bridge: ExactGestureBridge
    if let current, current.hostSession === session, current.nodeId == id, current.dsl == dsl,
      current.targetDepth == depth
    {
      bridge = current
    } else {
      detach(view)
      view.isMultipleTouchEnabled = true
      // Seed the pose before registration installs the spring for later edits.
      if depth == 0 { session.observe(id, mask: row.style_mask & 15, values: values, at: nil) }
      bridge = ExactGestureBridge(nodeId: id, dsl: dsl, session: session)
      bridge.targetDepth = depth
      view.addGestureRecognizer(bridge)
    }
    guard depth == 0 else { return }
    bridge.paintLayer = host.reorderPaintLayer(row.node)
    guard row.style_mask != 0 else { return }
    let now = max(bridge.lastTime, CACurrentMediaTime())
    session.observe(id, mask: row.style_mask, values: values, at: now)
    if current !== bridge || row.style_mask & 16 != 0 { bridge.sampleAndApply(now: now) }
  }

  static func detach(_ view: UIView, returningTo host: SessionView? = nil) {
    for case let pan as ExactHeightDrag in view.gestureRecognizers ?? [] {
      pan.cancelHold()
      view.removeGestureRecognizer(pan)
    }
    for case let bridge as ExactGestureBridge in view.gestureRecognizers ?? [] {
      bridge.close(returningTo: host)
      view.removeGestureRecognizer(bridge)
    }
  }

  private func setVisual(_ transform: CATransform3D?, alpha: CGFloat) {
    hostSession.noAnim {
      if let transform {
        visual?.layer.transform = transform
        paintLayer?.transform = transform
      }
      guard targetDepth == 0 else { return }
      if let transform { syncGestureShadow(hostSession, nodeId, transform) }
      if let view, abs(view.alpha - alpha) > 1e-4 { view.alpha = alpha }
      paintLayer?.opacity = Float(alpha)
    }
  }

  func close(returningTo host: SessionView? = nil) {
    clearFoldGestureDrag(hostSession, self)
    (handoffScroll, dragOriginCenter) = (nil, nil)
    let id = UInt32(nodeId)
    // Style may have created or recycled the paint layer earlier in this revision.
    if targetDepth == 0, let owner = hostSession.sessionView, let view {
      paintLayer = owner.views[id] === view ? owner.reorderPaintLayer(id) : nil
    }
    // A live box applies its matrix later in this revision. Resetting opacity
    // to one in the meantime would expose a fully opaque frame.
    let snapshot = targetDepth == 0 ? host?.snapshot : nil
    let box: ExactSceneTransform? = snapshot?.row(id, .transform)
    let effect: ExactSceneEffect? = snapshot?.row(id, .effect)
    setVisual(box == nil ? CATransform3DIdentity : nil, alpha: CGFloat(effect?.opacity ?? 1))
    hostSession.releaseTouches(ownedBy: self, cancelAt: max(lastTime, CACurrentMediaTime()))
    hostSession.unregister(self)
  }

  struct Sample {
    let offset: CGPoint
    let scale: CGFloat
    let angle: CGFloat
    let alpha: CGFloat
    let height: CGFloat
    let active: Bool
  }

  fileprivate func sample(now: Double) -> Sample? {
    guard let raw = hostSession.raw, view != nil else { return nil }
    var vals = [Double](repeating: 0.0, count: 6)
    let active = exact_gesture_sample_transform(raw, nodeId, now, &vals)
    currentTy = vals[1]
    return Sample(
      offset: CGPoint(x: vals[0], y: vals[1]), scale: CGFloat(vals[2]),
      angle: CGFloat(vals[3]), alpha: CGFloat(min(1.0, max(0.0, vals[4]))),
      height: CGFloat(vals[5]), active: active
    )
  }

  @discardableResult
  fileprivate func sampleAndApply(now: Double) -> Bool {
    guard let pose = sample(now: now) else { return false }
    if targetDepth == 0,
      let (matrix, alpha) = gestureMotionVisual(hostSession.sessionView, nodeId, pose)
    {
      setVisual(matrix, alpha: alpha)
    } else {
      let transform = CGAffineTransform(translationX: pose.offset.x, y: pose.offset.y)
        .rotated(by: pose.angle * .pi / 180.0)
        .scaledBy(x: pose.scale, y: pose.scale)
      setVisual(CATransform3DMakeAffineTransform(transform), alpha: pose.alpha)
    }
    syncFoldGestureDrag(hostSession, self, height: pose.height)
    if let view, pose.height.isFinite, pose.height >= 0, pose.height != view.bounds.height {
      let offset = (pose.height - view.bounds.height) / 2
      hostSession.noAnim {
        let paint = paintLayer
        cancelFoldGestureHeight(hostSession, view, paint)
        view.bounds.size.height = pose.height
        view.center.y += offset
        paint?.bounds.size.height = pose.height
        paint?.position.y += offset
      }
    }
    return pose.active
  }

  private func ancestorHitChain() -> [UInt64] {
    guard let parent = view?.superview else { return [nodeId] }
    return [nodeId]
      + sequence(first: parent, next: \.superview).flatMap { ancestor in
        (ancestor.gestureRecognizers ?? []).compactMap { ($0 as? ExactGestureBridge)?.nodeId }
      }
  }

  private func edgeDistances(for point: CGPoint) -> (Double, Double) {
    guard let window = view?.window else { return (.infinity, .infinity) }
    let left = max(0.0, Double(point.x))
    let right = max(0.0, Double(window.bounds.width) - Double(point.x))
    return view?.effectiveUserInterfaceLayoutDirection == .rightToLeft
      ? (right, left) : (left, right)
  }

  private func feed(_ touches: Set<UITouch>, phase: UInt32) {
    guard let raw = hostSession.raw else { return }
    let window = view?.window
    let hit = phase == 0 ? ancestorHitChain() : []
    var latestTime: Double?
    for touch in touches {
      guard let id = hostSession.claimTouch(touch, owner: self) else { continue }
      let winPt = touch.location(in: window)
      var rawPt = winPt
      if minimumDetent == nil, let view = visual, let parent = view.superview {
        if phase == 0 && dragOriginCenter == nil { dragOriginCenter = view.center }
        let anchor = dragOriginCenter ?? view.center
        let p = touch.location(in: parent)
        rawPt = CGPoint(x: p.x - anchor.x, y: p.y - anchor.y)
      }
      latestTime = touch.timestamp
      lastTime = max(lastTime, touch.timestamp)
      var feedY = Double(rawPt.y)
      if let minDetent = minimumDetent {
        if phase == 0 {
          handoffScroll = sheetScroll(at: touch.view, within: view)
          if let scroll = handoffScroll {
            handoffLastY = feedY
            handoffConsumedY = 0
            handoffLockedOffset = max(scroll.contentOffset.y, -scroll.adjustedContentInset.top)
            handoffSheetOwns = currentTy > minDetent + 0.5
          }
        } else if let scroll = handoffScroll {
          if phase == 1 {
            let dy = feedY - handoffLastY
            handoffLastY = feedY
            let (topY, atTop) = scroll.panTop
            let expanded = currentTy <= minDetent + 0.5
            handoffSheetOwns = !expanded || (atTop && dy > 0)
            guard handoffSheetOwns else {
              handoffConsumedY += dy
              handoffLockedOffset = max(scroll.contentOffset.y, topY)
              continue
            }
            if atTop { handoffLockedOffset = topY }
            scroll.contentOffset.y = handoffLockedOffset
            scroll.panGestureRecognizer.setTranslation(.zero, in: scroll)
            feedY -= handoffConsumedY
          } else {
            if phase == 2 {
              if handoffSheetOwns { scroll.contentOffset.y = handoffLockedOffset }
              feedY -= handoffConsumedY
            }
            handoffScroll = nil
          }
        }
      }
      if phase >= 2 { hostSession.releaseTouch(touch) }
      let (leading, trailing) = phase == 0 ? edgeDistances(for: winPt) : (.infinity, .infinity)
      let nextState = hit.withUnsafeBufferPointer {
        exact_gesture_step_pointer(
          raw, id, phase, Double(rawPt.x), feedY, touch.timestamp, leading, trailing,
          phase == 0 ? $0.baseAddress : nil, phase == 0 ? $0.count : 0)
      }
      applyState(nextState, phase: phase)
    }
    guard let latestTime else { return }
    if phase >= 2 && !hostSession.hasActiveTouches(for: self) {
      dragOriginCenter = nil
      if state == .possible { state = .failed }
    }
    if state != .possible && state != .failed {
      if sampleAndApply(now: latestTime) { hostSession.setDisplayLink(true) }
      hostSession.drainHaptics()
    }
    hostSession.drainCommits()
    hostSession.scheduleDeadline(now: latestTime)
  }

  private func applyState(_ code: UInt32, phase: UInt32) {
    switch code {
    case 1 where state == .possible: state = .began
    case 2 where state == .began || state == .changed: state = .changed
    case 3, 4:
      guard !hostSession.hasActiveTouches(for: self) || phase == 3 else { break }
      clearFoldGestureDrag(hostSession, self)
      if state == .began || state == .changed {
        state = code == 3 ? .ended : .cancelled
      } else if state == .possible {
        state = .failed
      }
    default: break
    }
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    if pressOrigin == nil { pressOrigin = touches.first?.view }
    feed(touches, phase: 0)
  }
  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 1)
  }
  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 2)
  }
  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
    feed(touches, phase: 3)
  }
  override func reset() {
    clearFoldGestureDrag(hostSession, self)
    (pressOrigin, handoffScroll, dragOriginCenter) = (nil, nil, nil)
    hostSession.releaseTouches(ownedBy: self, cancelAt: max(lastTime, CACurrentMediaTime()))
    super.reset()
  }

  private func scrollMask(_ other: UIGestureRecognizer) -> UInt32 {
    guard let raw = hostSession.raw, let scroll = other.view as? UIScrollView,
      scroll.panGestureRecognizer === other
    else { return 0 }
    let axes = gestureScrollAxes(scroll)
    return axes == 0 ? 0 : exact_gesture_scroll_arbitration(raw, primaryGestureId, axes)
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
  ) -> Bool { (scrollMask(other) & 1) != 0 }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldRequireFailureOf other: UIGestureRecognizer
  ) -> Bool { (scrollMask(other) & 2) != 0 }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer,
    shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { (scrollMask(other) & 4) != 0 }
}

// The handle owns delivery. Every lookup walks the mounted scene, so two
// keyed sheets with the same authored id cannot move each other's contents.
@MainActor
private func dragTarget(_ host: SessionView, _ id: UInt64, _ depth: UInt32) -> UInt32? {
  guard let snap = host.snapshot, depth > 0 else { return nil }
  var node = UInt32(id)
  for _ in 0..<depth {
    guard let next = UInt32(exactly: snap.parent(node)) else { return nil }
    node = next
  }
  return node
}

@MainActor
final class ExactHeightDrag: UIPanGestureRecognizer, UIGestureRecognizerDelegate {
  weak var session: GestureSessionHost?
  let node: UInt64
  let depth: UInt32
  private weak var touchedView: UIView?
  private weak var sheet: UIView?
  private var targetNode: UInt32 = 0
  private var pinnedBottom = false
  private var start: CGFloat = 0

  init(_ session: GestureSessionHost, _ node: UInt64, _ depth: UInt32) {
    self.session = session
    self.node = node
    self.depth = depth
    super.init(target: nil, action: nil)
    maximumNumberOfTouches = 1
    delegate = self
    addTarget(self, action: #selector(step))
  }

  func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
    touchedView = touch.view
    return true
  }

  func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
    sheetCanBegin(velocity(in: view?.window), at: touchedView, within: view)
  }

  func gestureRecognizer(
    _ gestureRecognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer
  ) -> Bool { (other.view as? UIScrollView)?.panGestureRecognizer === other }

  private func display(_ height: CGFloat) {
    guard let sheet else { return }
    let sheetLayer = sheet.layer
    let host = session?.sessionView
    let paint = host?.views[targetNode] === sheet ? host?.reorderPaintLayer(targetNode) : nil
    let separate = paint !== sheetLayer ? paint : nil
    if let host {
      cancelFoldAnimations(host, sheetLayer, verticalOnly: true)
      if let separate { cancelFoldAnimations(host, separate, verticalOnly: true) }
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    resizeHeightDrag(sheetLayer, to: height, pinnedBottom: pinnedBottom)
    if let separate { resizeHeightDrag(separate, to: height, pinnedBottom: pinnedBottom) }
    CATransaction.commit()
  }

  func cancelHold() {
    if sheet != nil { display(start) }
    syncFoldHeightDrag(self, node: targetNode, view: nil, active: false)
    sheet = nil
    targetNode = 0
  }

  @objc private func step() {
    guard let host = session?.sessionView, host.views[UInt32(node)] === view,
      let id = dragTarget(host, node, depth), let target = host.views[id]
    else { return cancelHold() }
    func height() -> CGFloat { max(0, start - translation(in: target.window).y) }
    let phase = state
    switch phase {
    case .began:
      guard let row = host.snapshot?.node(id) else { return }
      pinnedBottom = row.flags & SceneFlag.heightDragPinnedBottom != 0
      sheet = target
      targetNode = id
      start = target.bounds.height
      syncFoldHeightDrag(self, node: id, view: target, active: true)
      display(height())
    case .changed, .ended:
      guard target === sheet else { return cancelHold() }
      if phase == .changed { return display(height()) }
      let payload = "\(Double(height())),\(Double(-velocity(in: target.window).y))"
      cancelHold()
      session?.onCommit?(node, SceneNativeEvent.heightrelease.rawValue, payload)
    case .cancelled, .failed: cancelHold()
    default: break
    }
  }
}
