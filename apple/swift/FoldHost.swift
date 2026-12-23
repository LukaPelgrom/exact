import ObjectiveC
import UIKit

/// Opt-in session-owned foldable posture and layout-region sampler (`LLP 1245.000` S1; `P9`, `P12`).
///
/// Linked only into plans that read `exactViewport` fold/segments, `env(viewport-segment-*)`,
/// `env(-exact-*)`, or `route_splits`. Attached to `SessionView` via associated object so
/// non-fold apps carry zero stored properties and zero `#if` guards.
@MainActor
final class FoldHost {
  private weak var view: SessionView?
  private var installedInteraction: UIInteraction?
  private var last: (sample: ExactViewportSample, keyboardGap: Float)?
  private var stopBarObservation: (() -> Void)?
  private var lastReserved: [LocalRegion]?
  private var lastDocument: [ExactNativeBand]?
  private var displayed: (fold: ExactViewportFold, width: Float, height: Float)?
  private var pendingSample = false
  private struct ActiveFoldLayer {
    weak var layer: CALayer?
    weak var superlayer: CALayer?
    var paintRoot: ObjectIdentifier?
    var position: CGPoint
    var size: CGSize
    var fromPosition: CGPoint
    var fromSize: CGSize
    var duration: TimeInterval
    var posAnims: [String: CAAnimation]
    var sizeAnims: [String: CAAnimation]
  }
  private struct VerticalDragHold {
    weak var view: UIView?
    var node: UInt32
  }
  private var capturedPaint:
    [ObjectIdentifier: (node: UInt32, position: CGPoint, size: CGSize, superlayer: CALayer?)] = [:]
  private var activeTargets: [ObjectIdentifier: ActiveFoldLayer] = [:]
  private var verticalDragHolds: [ObjectIdentifier: VerticalDragHold] = [:]
  private var animatingReplaced: Set<UInt32>?
  private var activeTxDelegate: AnyObject?
  private var framedViews:
    [ObjectIdentifier: (
      node: UInt32, layer: CALayer, posAnims: [String: CAAnimation],
      sizeAnims: [String: CAAnimation]
    )] = [:]
  private var hinge = Hinge()
  private var retryPending = false

  var lastSample: ExactViewportSample? { last?.sample }

  func settleDisplayed() {
    pendingSample = false
    guard let sample = last?.sample else { return }
    displayed = (sample.fold, sample.width, sample.height)
  }

  struct Hinge {
    var bent: Bool? {
      didSet { if bent != oldValue { remaining = 5 } }
    }
    private var remaining = 0

    mutating func needsRetry(active: Bool) -> Bool {
      guard let bent, bent != active, remaining > 0 else { return false }
      remaining -= 1
      return true
    }
  }

  private static let key = unsafeBitCast(FoldHost.self, to: UnsafeRawPointer.self)

  static func attached(to view: SessionView) -> FoldHost? {
    objc_getAssociatedObject(view, key) as? FoldHost
  }

  @discardableResult
  static func ensure(on view: SessionView) -> FoldHost {
    if let existing = attached(to: view) { return existing }
    let host = FoldHost(view: view)
    objc_setAssociatedObject(view, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    host.teardown()
    objc_setAssociatedObject(view, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private init(view: SessionView) {
    self.view = view
    observeViewportPreferences(view, active: true)
    stopBarObservation = watchDocumentEdge(view)
    if let interaction = Self.hingeInteraction({ [weak self] bent in
      self?.hinge.bent = bent
      self?.view?.scheduleViewportUpdate()
    }) {
      view.addInteraction(interaction)
      installedInteraction = interaction
    }
  }

  private func teardown() {
    stopBarObservation?()
    stopBarObservation = nil
    if let view { observeViewportPreferences(view, active: false) }
    if let installedInteraction { view?.removeInteraction(installedInteraction) }
    activeTargets.removeAll()
    verticalDragHolds.removeAll()
    framedViews.removeAll()
    installedInteraction = nil
    view = nil
  }

  static func continuousFold() -> ExactViewportFold {
    var fold = ExactViewportFold()
    fold.cols = 1
    fold.rows = 1
    return fold
  }

  static func sampleRegions(of view: UIView, in target: UIView? = nil, families: UInt8 = 0)
    -> ExactLayoutRegions
  {
    var out = ExactLayoutRegions()
    guard #available(iOS 26.0, *) else { return out }
    var d = UIEdgeInsets.zero
    if let t = target, t !== view {
      let (b, f) = (t.bounds, view.convert(view.bounds, to: t))
      d = UIEdgeInsets(
        top: f.minY - b.minY, left: f.minX - b.minX,
        bottom: b.maxY - f.maxY, right: b.maxX - f.maxX)
    }
    func e(_ v: CGFloat) -> Float { Float(max(0, v)) }
    func read(
      _ s: UIView, _ o: UIEdgeInsets, _ y: UIView.LayoutRegion, _ x: UIView.LayoutRegion? = nil
    ) -> (Float, Float, Float, Float) {
      let a = s.edgeInsets(for: y)
      let b = x.map(s.edgeInsets(for:)) ?? a
      return (e(a.top + o.top), e(b.right + o.right), e(a.bottom + o.bottom), e(b.left + o.left))
    }
    func adapt(
      _ r: (UIView.LayoutRegion.AdaptivityAxis?) -> UIView.LayoutRegion, on s: UIView? = nil
    ) -> (Float, Float, Float, Float) {
      read(s ?? view, s == nil ? d : .zero, r(.vertical), r(.horizontal))
    }
    out.present = true
    // Only the controller projection supplies safe-area corners.
    if families == 0 { out.edges.0 = adapt(UIView.LayoutRegion.safeArea, on: target ?? view) }
    if families == 0 || families & 1 != 0 { out.edges.1 = read(view, d, .margins()) }
    if families == 0 || families & 2 != 0 { out.edges.2 = adapt(UIView.LayoutRegion.margins) }
    if families == 0 || families & 4 != 0 { out.edges.3 = read(view, d, .readableContent()) }
    if families == 0 || families & 8 != 0 {
      out.edges.4 = adapt(UIView.LayoutRegion.readableContent)
    }
    return out
  }

  /// Divide `bounds` against vertical/horizontal division hinge rects in view coordinates into a
  /// canonical row-major `ExactViewportFold` (`LLP 1245.000` S1).
  static func computeFold(
    bounds: CGRect,
    divisions: [(frame: CGRect, active: Bool)],
    hingeFolded: Bool
  ) -> ExactViewportFold {
    let w = max(CGFloat(0), bounds.width)
    let h = max(CGFloat(0), bounds.height)
    guard w > 0, h > 0 else { return continuousFold() }
    var xSplit: (start: CGFloat, end: CGFloat)?
    var ySplit: (start: CGFloat, end: CGFloat)?
    var folded = hingeFolded
    // UIKit also describes the crease while flat. Only active regions divide content.
    for div in divisions where div.active {
      let f = div.frame
      guard f.origin.x.isFinite, f.origin.y.isFinite, f.width.isFinite, f.height.isFinite,
        f.size.width >= 0, f.size.height >= 0, f.width > 0 || f.height > 0
      else { continue }
      folded = true
      // The hinge can miss a child viewport. Test overlap along the band
      // separately so a zero-width crease can still cut across the view.
      let relX = f.minX - bounds.minX
      let relY = f.minY - bounds.minY
      if f.height >= f.width {
        if xSplit == nil, f.maxY > bounds.minY, f.minY < bounds.maxY,
          relX > 0, relX + f.width < w
        {
          xSplit = (relX, relX + f.width)
        }
      } else if ySplit == nil, f.maxX > bounds.minX, f.minX < bounds.maxX,
        relY > 0, relY + f.height < h
      {
        ySplit = (relY, relY + f.height)
      }
    }
    var fold = continuousFold()
    fold.posture = folded ? 1 : 0
    guard xSplit != nil || ySplit != nil else { return fold }
    fold.separating = true
    if let xSplit {
      fold.cols = 2
      fold.hinge_x = Float(xSplit.start)
      fold.hinge_w = Float(xSplit.end - xSplit.start)
    }
    if let ySplit {
      fold.rows = 2
      fold.hinge_y = Float(ySplit.start)
      fold.hinge_h = Float(ySplit.end - ySplit.start)
    }
    fold.segment_count = fold.cols * fold.rows
    func segment(_ x: CGFloat, _ y: CGFloat) -> ExactSegmentRect {
      let width = x == 0 ? xSplit?.start ?? w : w - x
      let height = y == 0 ? ySplit?.start ?? h : h - y
      return ExactSegmentRect(x: Float(x), y: Float(y), width: Float(width), height: Float(height))
    }
    fold.segments.0 = segment(0, 0)
    if let xSplit {
      fold.segments.1 = segment(xSplit.end, 0)
      if let ySplit {
        fold.segments.2 = segment(0, ySplit.end)
        fold.segments.3 = segment(xSplit.end, ySplit.end)
      }
    } else if let ySplit {
      fold.segments.1 = segment(0, ySplit.end)
    }
    return fold
  }

  func sampleFold(of view: UIView, reserved: [LocalRegion]? = nil) -> ExactViewportFold {
    let measured = reserved?.filter(\.division).map { (frame: $0.frame, active: $0.active) }
    if let divisions = measured ?? Self.divisions(of: view) {
      // UIKit can change division activity after the last hinge callback without resizing.
      if !retryPending && hinge.needsRetry(active: divisions.contains { $0.active }) {
        retryPending = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in
          guard let self else { return }
          self.retryPending = false
          self.view?.scheduleViewportUpdate()
        }
      }
      return Self.computeFold(
        bounds: view.bounds, divisions: divisions, hingeFolded: hinge.bent == true)
    }
    return Self.continuousFold()
  }

  static func sampleKeyboardHeight(of view: UIView) -> Float {
    guard let host = view.superview, let kbMinY = openKeyboardMinY(in: host),
      host.bounds.maxY.isFinite, kbMinY < host.bounds.maxY
    else { return 0 }
    return Float(max(0, host.bounds.maxY - kbMinY))
  }

  static func keyboardGap(of view: UIView, height: Float) -> Float {
    guard let host = view.superview else { return 0 }
    return min(height, Float(max(0, host.bounds.maxY - view.frame.maxY)))
  }

  private static func sameRegions(_ a: ExactLayoutRegions, _ b: ExactLayoutRegions) -> Bool {
    guard a.present == b.present else { return false }
    if !a.present { return true }
    return a.edges.0 == b.edges.0 && a.edges.1 == b.edges.1 && a.edges.2 == b.edges.2
      && a.edges.3 == b.edges.3 && a.edges.4 == b.edges.4
  }

  nonisolated static func sameSegment(_ a: ExactSegmentRect, _ b: ExactSegmentRect) -> Bool {
    a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height
  }

  private static func sameFold(_ a: ExactViewportFold, _ b: ExactViewportFold) -> Bool {
    a.posture == b.posture && a.cols == b.cols && a.rows == b.rows
      && a.separating == b.separating && a.hinge_x == b.hinge_x && a.hinge_w == b.hinge_w
      && a.hinge_y == b.hinge_y && a.hinge_h == b.hinge_h && a.segment_count == b.segment_count
      && sameSegment(a.segments.0, b.segments.0) && sameSegment(a.segments.1, b.segments.1)
      && sameSegment(a.segments.2, b.segments.2) && sameSegment(a.segments.3, b.segments.3)
  }

  func sendSample(
    session: UnsafeMutableRawPointer,
    view: SessionView,
    size: CGSize,
    font: Float,
    insets: ExactSafeAreaInsets,
    changed: Bool
  ) -> Int32? {
    var regions = ExactLayoutRegions()
    if usesDocumentRegions(view) {
      let up = sequence(first: view as UIView, next: \.superview)
      regions = Self.sampleRegions(of: up.first { $0.next is UIViewController } ?? view, in: view)
    }
    let reserved = readReserved(view, view)
    let fold = sampleFold(of: view, reserved: reserved)
    let kb = Self.sampleKeyboardHeight(of: view)
    let gap = Self.keyboardGap(of: view, height: kb)
    var sample = ExactViewportSample(
      width: Float(size.width),
      height: Float(size.height),
      font: font,
      safe_area: insets,
      regions: regions,
      keyboard_height: kb,
      fold: fold,
      preferences: viewportPreferences(view) | arrangementCapability(view) | splitPreference(view)
    )
    // Compare and publish the same native observations, including changes at fixed size.
    let unchanged =
      !changed
      && last.map {
        sample.preferences == $0.sample.preferences && kb == $0.sample.keyboard_height
          && gap == $0.keyboardGap && Self.sameRegions(regions, $0.sample.regions)
          && Self.sameFold(fold, $0.sample.fold)
      } == true
    let regionsChanged = lastReserved != reserved
    let update = documentBands(
      view, insets: insets, reserved: reserved != nil,
      matching: regionsChanged ? nil : lastDocument)
    guard !unchanged || update != nil else { return nil }
    let result =
      (update ?? lastDocument)?.withUnsafeBufferPointer { entries in
        if let reserved {
          return withReserved(reserved) { list in
            exact_session_resize_native(
              session, &sample, gap, entries.baseAddress, entries.count, list)
          }
        }
        return exact_session_resize_placed_chain(
          session, &sample, gap, entries.baseAddress, entries.count)
      } ?? exact_session_resize_placed(session, &sample, gap)
    if result >= 0 {
      if let update {
        if lastDocument != nil { refreshDocumentPresentation(view) }
        lastDocument = update
        lastReserved = reserved
        // A fold can change activity without laying out the presenting page.
        if regionsChanged { refreshMountedOwners(view) }
      }
      if kb != (last?.sample.keyboard_height ?? 0) || gap != (last?.keyboardGap ?? 0) {
        refreshOwnerKeyboards(view)
        refreshDialogKeyboards(view)
      }
      last = (sample, gap)
      if result > 0 {
        pendingSample = true
      } else if !pendingSample {
        displayed = (sample.fold, sample.width, sample.height)
      }
    }
    return result
  }

  private static func shouldAnimate(
    from previous: (fold: ExactViewportFold, width: Float, height: Float),
    to sample: ExactViewportSample
  ) -> Bool {
    guard abs(previous.width - sample.width) < 1 && abs(previous.height - sample.height) < 1 else {
      return false
    }
    return previous.fold.separating != sample.fold.separating
      || previous.fold.posture != sample.fold.posture
  }

  // Compare presented fold layouts on the same display size so coalesced updates
  // and repeated hinge samples cannot restart an animation, while display and
  // orientation transitions stay owned by UIKit.
  func present(_ sample: ExactViewportSample) -> Bool {
    let fold = sample.fold
    defer {
      displayed = (fold, sample.width, sample.height)
      pendingSample = false
    }
    guard let previous = displayed else { return false }
    return Self.shouldAnimate(from: previous, to: sample)
  }

  private func eligibleDuration(_ view: UIView, enabled: Bool) -> TimeInterval? {
    guard enabled, view.window != nil,
      !sequence(first: view, next: \.superview).contains(where: { $0.isHidden || $0.alpha <= 0 }),
      !UIAccessibility.isReduceMotionEnabled, #available(iOS 27.1, *)
    else { return nil }
    let duration = CATransaction.animationDuration()
    guard duration > 0, !CATransaction.disableActions() else { return nil }
    return duration
  }

  private static func currentUIKitTransactionDelegate() -> AnyObject? {
    let probe = UIView(frame: .zero)
    probe.center = CGPoint(x: 1, y: 0)
    return probe.layer.animationKeys()?.compactMap {
      probe.layer.animation(forKey: $0)?.delegate
    }.first
  }

  @available(iOS 27.1, *)
  private static func spring(_ keyPath: String, from: Any, duration: TimeInterval)
    -> CASpringAnimation
  {
    let animation = CASpringAnimation(perceptualDuration: duration, bounce: 0)
    animation.keyPath = keyPath
    animation.fromValue = from
    animation.duration = animation.settlingDuration
    return animation
  }

  @available(iOS 27.1, *)
  private static func scheduleComponent<T: Equatable>(
    _ layer: CALayer, keyPath: String, current: T, from: T, savedTarget: T?, savedFrom: T?,
    owned: [String: CAAnimation], duration: TimeInterval, equal: (T, T) -> Bool = (==)
  ) -> (anims: [String: CAAnimation], from: T) {
    let key = "exact.fold." + keyPath
    if let savedTarget, let savedFrom, owned.count == 1, let a = owned[key],
      equal(current, savedTarget)
    {
      return ([key: a], savedFrom)
    }
    if !equal(from, current) {
      removeVerified(owned.filter { $0.key != key }, from: layer)
      if let existing = layer.animation(forKey: key), owned[key] !== existing {
        return ([:], from)
      }
      layer.add(spring(keyPath, from: from, duration: duration), forKey: key)
      return (layer.animation(forKey: key).map { [key: $0] } ?? [:], from)
    }
    removeVerified(owned, from: layer)
    return ([:], from)
  }

  @available(iOS 27.1, *)
  private static func scheduleHorizontalOnly(
    _ layer: CALayer, fromPosition: CGPoint, fromSize: CGSize,
    existing: ActiveFoldLayer?, paintRoot: ObjectIdentifier?, duration: TimeInterval,
    hasPos: Bool = true, hasSize: Bool = true
  ) -> ActiveFoldLayer? {
    let near: (CGFloat, CGFloat) -> Bool = { abs($0 - $1) <= 0.01 }
    let startX = hasPos ? fromPosition.x : layer.position.x
    let startW = hasSize ? fromSize.width : layer.bounds.size.width
    let pos = scheduleComponent(
      layer, keyPath: "position.x", current: layer.position.x, from: startX,
      savedTarget: existing?.position.x, savedFrom: existing?.fromPosition.x,
      owned: existing.map { pruneLive($0.posAnims, on: layer) } ?? [:],
      duration: duration, equal: near)
    let size = scheduleComponent(
      layer, keyPath: "bounds.size.width", current: layer.bounds.size.width, from: startW,
      savedTarget: existing?.size.width, savedFrom: existing?.fromSize.width,
      owned: existing.map { pruneLive($0.sizeAnims, on: layer) } ?? [:],
      duration: duration, equal: near)
    guard !pos.anims.isEmpty || !size.anims.isEmpty else { return nil }
    return ActiveFoldLayer(
      layer: layer, superlayer: layer.superlayer, paintRoot: paintRoot,
      position: layer.position, size: layer.bounds.size,
      fromPosition: CGPoint(x: pos.from, y: layer.position.y),
      fromSize: CGSize(width: size.from, height: layer.bounds.size.height),
      duration: duration, posAnims: pos.anims, sizeAnims: size.anims)
  }

  private static func pruneLive(
    _ anims: [String: CAAnimation], on layer: CALayer
  ) -> [String: CAAnimation] {
    anims.filter { layer.animation(forKey: $0.key) === $0.value }
  }

  private static func removeVerified(_ anims: [String: CAAnimation], from layer: CALayer) {
    for (k, a) in anims where layer.animation(forKey: k) === a {
      layer.removeAnimation(forKey: k)
    }
  }

  func instantFrame(_ id: UInt32, _ object: UIView, _ target: UIView) -> Bool {
    guard let replaced = animatingReplaced else { return false }
    return object.superview !== target || replaced.contains(id)
  }

  func recordViewFrame(_ id: UInt32, _ view: UIView, _ apply: () -> Void) {
    guard animatingReplaced != nil else { return apply() }
    let layer = view.layer
    var before: [String: CAAnimation] = [:]
    for k in layer.animationKeys() ?? [] {
      if let a = layer.animation(forKey: k) { before[k] = a }
    }
    apply()
    guard let txDelegate = activeTxDelegate else { return }
    var posAnims: [String: CAAnimation] = [:]
    var sizeAnims: [String: CAAnimation] = [:]
    for k in layer.animationKeys() ?? [] {
      guard let a = layer.animation(forKey: k), before[k] !== a,
        let del = a.delegate, (del as AnyObject) === txDelegate
      else { continue }
      switch (a as? CAPropertyAnimation)?.keyPath {
      case "position": posAnims[k] = a
      case "bounds.size", "bounds": sizeAnims[k] = a
      default: break
      }
    }
    guard !posAnims.isEmpty || !sizeAnims.isEmpty else { return }
    let lid = ObjectIdentifier(layer)
    if let prev = framedViews[lid], prev.node == id {
      posAnims = prev.posAnims.merging(posAnims) { _, new in new }
      sizeAnims = prev.sizeAnims.merging(sizeAnims) { _, new in new }
    }
    framedViews[lid] = (id, layer, posAnims, sizeAnims)
  }

  func syncVerticalDrag(
    recognizer: AnyObject, node: UInt32, view: UIView?, active: Bool, paint: CALayer?
  ) {
    let key = ObjectIdentifier(recognizer)
    guard active, let view else {
      verticalDragHolds.removeValue(forKey: key)
      return
    }
    verticalDragHolds[key] = VerticalDragHold(view: view, node: node)
    cancelFoldAnimations(on: view.layer, verticalOnly: true)
    guard let paint, paint !== view.layer else { return }
    cancelFoldAnimations(on: paint, verticalOnly: true)
  }

  private func isVerticallyHeld(node: UInt32, view: UIView?) -> Bool {
    guard let view else { return false }
    return verticalDragHolds.values.contains { $0.node == node && $0.view === view }
  }

  private func cancelTrackedLayer(_ layer: CALayer, verticalOnly: Bool) {
    let key = ObjectIdentifier(layer)
    guard var entry = activeTargets[key] else { return }
    entry.posAnims = Self.pruneLive(entry.posAnims, on: layer)
    entry.sizeAnims = Self.pruneLive(entry.sizeAnims, on: layer)
    let hasPos = !entry.posAnims.isEmpty
    let hasSize = !entry.sizeAnims.isEmpty
    guard hasPos || hasSize else {
      activeTargets.removeValue(forKey: key)
      return
    }
    guard verticalOnly, #available(iOS 27.1, *), !UIAccessibility.isReduceMotionEnabled else {
      activeTargets.removeValue(forKey: key)
      Self.removeVerified(entry.posAnims, from: layer)
      return Self.removeVerified(entry.sizeAnims, from: layer)
    }
    let pres = layer.presentation()
    let curX = pres?.position.x ?? entry.fromPosition.x
    let curW = pres?.bounds.size.width ?? entry.fromSize.width
    activeTargets[key] = Self.scheduleHorizontalOnly(
      layer, fromPosition: CGPoint(x: curX, y: layer.position.y),
      fromSize: CGSize(width: curW, height: layer.bounds.size.height),
      existing: entry, paintRoot: entry.paintRoot, duration: entry.duration,
      hasPos: hasPos, hasSize: hasSize)
  }

  func cancelFoldAnimations(on layer: CALayer, verticalOnly: Bool) {
    let rootKey = ObjectIdentifier(layer)
    cancelTrackedLayer(layer, verticalOnly: verticalOnly)
    for sub in layer.sublayers ?? []
    where activeTargets[ObjectIdentifier(sub)]?.paintRoot == rootKey {
      cancelTrackedLayer(sub, verticalOnly: verticalOnly)
    }
  }

  func cancelPaintTree(_ layer: CALayer) {
    cancelFoldAnimations(on: layer, verticalOnly: false)
  }

  private func reconcileActiveTargets() {
    guard !activeTargets.isEmpty else { return }
    let reduceMotion = UIAccessibility.isReduceMotionEnabled
    var next: [ObjectIdentifier: ActiveFoldLayer] = [:]
    for (key, var target) in activeTargets {
      guard let layer = target.layer else { continue }
      target.posAnims = Self.pruneLive(target.posAnims, on: layer)
      target.sizeAnims = Self.pruneLive(target.sizeAnims, on: layer)
      if reduceMotion || layer.superlayer !== target.superlayer {
        Self.removeVerified(target.posAnims, from: layer)
        Self.removeVerified(target.sizeAnims, from: layer)
        continue
      }
      let posChanged =
        target.posAnims.keys.count == 1 && target.posAnims["exact.fold.position.x"] != nil
        ? layer.position.x != target.position.x : layer.position != target.position
      if posChanged {
        Self.removeVerified(target.posAnims, from: layer)
        target.posAnims.removeAll()
      }
      let sizeChanged =
        target.sizeAnims.keys.count == 1 && target.sizeAnims["exact.fold.bounds.size.width"] != nil
        ? layer.bounds.size.width != target.size.width : layer.bounds.size != target.size
      if sizeChanged {
        Self.removeVerified(target.sizeAnims, from: layer)
        target.sizeAnims.removeAll()
      }
      if !target.posAnims.isEmpty || !target.sizeAnims.isEmpty { next[key] = target }
    }
    activeTargets = next
  }

  // Capture pre-mutation layer geometry before update(id) overwrites model values.
  // Sample presentation() only while interrupting an active fold spring so the first
  // transition animates from the old model value even before a render-server commit.
  func capturePaint(
    for view: SessionView, enabled: Bool, views: [UInt32: UIView] = [:],
    layers: [UInt32: CALayer], sample: ExactViewportSample? = nil
  ) {
    capturedPaint.removeAll(keepingCapacity: false)
    guard let previous = displayed, let sample = sample ?? last?.sample,
      Self.shouldAnimate(from: previous, to: sample),
      eligibleDuration(view, enabled: enabled) != nil
    else { return }
    func record(_ node: UInt32, _ layer: CALayer) {
      let id = ObjectIdentifier(layer)
      let owned = activeTargets[id]
      let hasPos = owned.map { !Self.pruneLive($0.posAnims, on: layer).isEmpty } ?? false
      let hasSize = owned.map { !Self.pruneLive($0.sizeAnims, on: layer).isEmpty } ?? false
      let position =
        (hasPos ? (layer.presentation()?.position ?? owned?.fromPosition) : nil) ?? layer.position
      let size =
        (hasSize ? (layer.presentation()?.bounds.size ?? owned?.fromSize) : nil)
        ?? layer.bounds.size
      capturedPaint[id] = (node, position, size, layer.superlayer)
    }
    for (id, sub) in views { record(id, sub.layer) }
    for (id, paint) in layers {
      record(id, paint)
      paint.sublayers?.forEach { record(id, $0) }
    }
  }

  func applyLayout(
    _ view: SessionView, enabled: Bool, sample: ExactViewportSample? = nil,
    replaced: Set<UInt32> = [], layout: () -> Void,
    viewForNode: (UInt32) -> UIView? = { _ in nil },
    heightPolicy: (UInt32) -> Bool = { _ in false },
    paintLayers: () -> [(node: UInt32, layer: CALayer)]
  ) {
    defer { capturedPaint.removeAll(keepingCapacity: false) }
    verticalDragHolds = verticalDragHolds.filter { $0.value.view != nil }
    guard let sample = sample ?? last?.sample, present(sample),
      let duration = eligibleDuration(view, enabled: enabled), #available(iOS 27.1, *)
    else {
      layout()
      reconcileActiveTargets()
      return
    }

    let captured = capturedPaint
    animatingReplaced = replaced
    framedViews.removeAll(keepingCapacity: true)
    defer {
      animatingReplaced = nil
      framedViews.removeAll(keepingCapacity: false)
    }
    func horizontalOnly(_ node: UInt32) -> Bool {
      heightPolicy(node) || isVerticallyHeld(node: node, view: viewForNode(node))
    }
    func activeLayer(
      _ layer: CALayer, _ root: ObjectIdentifier?,
      position: (anims: [String: CAAnimation], from: CGPoint),
      size: (anims: [String: CAAnimation], from: CGSize)
    ) -> ActiveFoldLayer? {
      guard !position.anims.isEmpty || !size.anims.isEmpty else { return nil }
      return ActiveFoldLayer(
        layer: layer, superlayer: layer.superlayer, paintRoot: root,
        position: layer.position, size: layer.bounds.size, fromPosition: position.from,
        fromSize: size.from, duration: duration, posAnims: position.anims, sizeAnims: size.anims)
    }
    func schedulePaint(
      _ node: UInt32, _ layer: CALayer, paintRoot: ObjectIdentifier?, horiz: Bool
    ) -> Bool {
      let id = ObjectIdentifier(layer)
      guard let before = captured[id], before.node == node,
        layer.superlayer === before.superlayer
      else {
        cancelTrackedLayer(layer, verticalOnly: false)
        return false
      }
      let existing = activeTargets[id]
      if horiz {
        activeTargets[id] = Self.scheduleHorizontalOnly(
          layer, fromPosition: before.position, fromSize: before.size,
          existing: existing, paintRoot: paintRoot, duration: duration)
        return true
      }
      let pos = Self.scheduleComponent(
        layer, keyPath: "position", current: layer.position, from: before.position,
        savedTarget: existing?.position, savedFrom: existing?.fromPosition,
        owned: existing.map { Self.pruneLive($0.posAnims, on: layer) } ?? [:], duration: duration)
      let size = Self.scheduleComponent(
        layer, keyPath: "bounds.size", current: layer.bounds.size, from: before.size,
        savedTarget: existing?.size, savedFrom: existing?.fromSize,
        owned: existing.map { Self.pruneLive($0.sizeAnims, on: layer) } ?? [:], duration: duration)
      activeTargets[id] = activeLayer(layer, paintRoot, position: pos, size: size)
      return true
    }
    var ranAnimated = false
    animateFoldLayout(
      duration: duration,
      {
        guard let tx = Self.currentUIKitTransactionDelegate() else {
          return UIView.performWithoutAnimation(layout)
        }
        ranAnimated = true
        self.activeTxDelegate = tx
        defer { self.activeTxDelegate = nil }
        layout()
      }
    ) {
      guard ranAnimated else { return }
      for (id, framed) in framedViews {
        guard !replaced.contains(framed.node),
          let before = captured[id], before.node == framed.node,
          framed.layer.superlayer === before.superlayer
        else { continue }
        let existing =
          activeTargets[id].flatMap { $0.superlayer === framed.layer.superlayer ? $0 : nil }
        if horizontalOnly(framed.node) {
          Self.removeVerified(framed.posAnims, from: framed.layer)
          Self.removeVerified(framed.sizeAnims, from: framed.layer)
          activeTargets[id] = Self.scheduleHorizontalOnly(
            framed.layer, fromPosition: before.position, fromSize: before.size,
            existing: existing, paintRoot: nil, duration: duration)
          continue
        }
        let livePos = existing.map { Self.pruneLive($0.posAnims, on: framed.layer) } ?? [:]
        let liveSize = existing.map { Self.pruneLive($0.sizeAnims, on: framed.layer) } ?? [:]
        @MainActor func resolve<T: Equatable>(
          _ added: [String: CAAnimation], _ live: [String: CAAnimation], from start: T,
          current: @autoclosure () -> T, target: T?, prior: T?
        ) -> ([String: CAAnimation], T) {
          guard let target, let prior else { return (added, start) }
          if !added.isEmpty { return (live.merging(added) { _, new in new }, start) }
          if current() == target { return (live, prior) }
          Self.removeVerified(live, from: framed.layer)
          return (added, start)
        }
        let position = resolve(
          framed.posAnims, livePos, from: before.position, current: framed.layer.position,
          target: existing?.position, prior: existing?.fromPosition)
        let size = resolve(
          framed.sizeAnims, liveSize, from: before.size, current: framed.layer.bounds.size,
          target: existing?.size, prior: existing?.fromSize)
        activeTargets[id] = activeLayer(framed.layer, nil, position: position, size: size)
      }
      for (node, paint) in paintLayers() {
        let rootId = ObjectIdentifier(paint)
        let horiz = horizontalOnly(node)
        guard schedulePaint(node, paint, paintRoot: nil, horiz: horiz) else {
          cancelPaintTree(paint)
          continue
        }
        for sub in paint.sublayers ?? [] {
          _ = schedulePaint(node, sub, paintRoot: rootId, horiz: horiz)
        }
      }
    }
    reconcileActiveTargets()
  }

  static func columnFrames(
    session: UnsafeMutableRawPointer?,
    activeCols: [UInt32],
    height: CGFloat
  ) -> [CGRect] {
    guard let session, !activeCols.isEmpty else { return [] }
    var buffer = [ExactColumnRect](repeating: ExactColumnRect(), count: 4)
    let count = buffer.withUnsafeMutableBufferPointer { ptr in
      exact_session_column_rects(session, ptr.baseAddress, ptr.count)
    }
    guard count >= activeCols.count else { return [] }
    var byColumn: [UInt32: CGRect] = [:]
    for row in buffer.prefix(count) where row.visible {
      byColumn[row.column] = CGRect(
        x: CGFloat(row.x_px), y: 0, width: CGFloat(row.width_px), height: height
      )
    }
    let frames = activeCols.compactMap { byColumn[$0] }
    return frames.count == activeCols.count ? frames : []
  }
}

@inline(__always) private func refreshMountedOwners(_: some UIView) {}
@inline(__always) private func refreshDocumentPresentation(_: some UIView) {}

@inline(__always) private func refreshOwnerKeyboards<T: UIView>(_: T) {}

// Products with no preference reads omit the observers and UIKit queries.
@inline(__always) private func viewportPreferences<T: UIView>(_: T) -> UInt32 { 0 }
@inline(__always) private func watchDocumentEdge<T: UIView>(_: T) -> (() -> Void)? { nil }

@inline(__always) private func observeViewportPreferences<T: UIView>(_: T, active: Bool) {}

@inline(__always) private func splitPreference<T: UIView>(_: T) -> UInt32 { 0 }

@inline(__always) private func arrangementCapability<T: UIView>(_: T) -> UInt32 { 0 }

@inline(__always)
private func documentBands<T: UIView>(
  _ view: T, insets: ExactSafeAreaInsets, reserved: Bool, matching previous: [ExactNativeBand]?
)
  -> [ExactNativeBand]?
{ nil }

@available(iOS 27.1, *)
@MainActor
private func animateFoldLayout(
  duration: TimeInterval, _ layout: () -> Void, paint: () -> Void = {}
) {
  // Assign frames inside one interruptible UIKit spring so configured controls
  // animate their titles, images and backgrounds together with their bounds.
  let previous = UIView.areAnimationsEnabled
  UIView.setAnimationsEnabled(true)
  defer { UIView.setAnimationsEnabled(previous) }
  UIView.animate(
    springDuration: duration,
    options: [.beginFromCurrentState, .allowUserInteraction],
    animations: layout)
  paint()
}

@inline(__always) private func usesDocumentRegions<T: UIView>(_: T) -> Bool { false }
@inline(__always) private func usesOwnerRegions<T: UIView>(_: T) -> Bool { false }

@MainActor func ownerRegions(_ host: SessionView, _ content: UIView) -> ExactLayoutRegions? {
  usesOwnerRegions(host) ? FoldHost.sampleRegions(of: content) : nil
}

@inline(__always) private func refreshDialogKeyboards(_: some UIView) {}

struct LocalRegion: Equatable {
  let id: UInt32
  let division: Bool
  let active: Bool
  let frame: CGRect
  let margins: UIEdgeInsets
}

@inline(__always)
func readReserved(_: some UIView, _: UIView?) -> [LocalRegion]? { nil }

func withReserved(_ rows: [LocalRegion], _ send: (UnsafePointer<ExactReservedRegions>) -> Int32)
  -> Int32
{
  let native = rows.map { row in
    let f = row.frame
    let m = row.margins
    return ExactReservedRegion(
      id: row.id, kind: row.division ? 0 : 1, active: row.active ? 1 : 0,
      frame: ExactSegmentRect(
        x: Float(f.minX), y: Float(f.minY), width: Float(f.width), height: Float(f.height)),
      margins: ExactSafeAreaInsets(
        top: Float(m.top), right: Float(m.right), bottom: Float(m.bottom), left: Float(m.left)))
  }
  return native.withUnsafeBufferPointer { buffer in
    var list = ExactReservedRegions(rows: buffer.baseAddress, count: buffer.count)
    return send(&list)
  }
}
