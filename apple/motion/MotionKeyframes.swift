import UIKit

func withoutMotionActions(_ body: () -> Void) {
  CATransaction.begin()
  CATransaction.setDisableActions(true)
  body()
  CATransaction.commit()
}

func finishMotionOnMain(_ completion: @escaping @MainActor () -> Void) {
  if Thread.isMainThread {
    MainActor.assumeIsolated { completion() }
  } else {
    DispatchQueue.main.async(execute: completion)
  }
}

final class MotionCompletionDelegate: NSObject, CAAnimationDelegate {
  weak var host: MotionHost?
  let nodeId: UInt32
  let specIndex: Int
  let runToken: UInt64

  init(host: MotionHost, nodeId: UInt32, specIndex: Int, runToken: UInt64) {
    self.host = host
    self.nodeId = nodeId
    self.specIndex = specIndex
    self.runToken = runToken
  }

  func animationDidStop(_ anim: CAAnimation, finished flag: Bool) {
    guard flag else { return }
    finishMotionOnMain {
      self.host?.handleEnterSpecCompleted(
        nodeId: self.nodeId, specIndex: self.specIndex, runToken: self.runToken)
    }
  }
}

final class MotionExitDelayDelegate: NSObject, CAAnimationDelegate {
  weak var ghost: CALayer?
  let specIndex: Int
  let opacity: Float?
  let transform: CATransform3D?
  let hasBackground: Bool
  let background: CGColor?
  let overriddenPaths: Set<String>

  init(
    ghost: CALayer, specIndex: Int, opacity: Float?, transform: CATransform3D?,
    hasBackground: Bool, background: CGColor?, overriddenPaths: Set<String>
  ) {
    self.ghost = ghost
    self.specIndex = specIndex
    self.opacity = opacity
    self.transform = transform
    self.hasBackground = hasBackground
    self.background = background
    self.overriddenPaths = overriddenPaths
  }

  func animationDidStop(_ anim: CAAnimation, finished flag: Bool) {
    guard flag else { return }
    finishMotionOnMain {
      guard let ghost = self.ghost, ghost.superlayer != nil else { return }
      withoutMotionActions {
        let prefix = "exact.keyframe.\(self.specIndex)."
        for key in ghost.animationKeys() ?? [] where key.hasPrefix(prefix) {
          ghost.removeAnimation(forKey: key)
        }
        MotionHost.pruneGhostKeys(ghost, before: self.specIndex, keyPaths: self.overriddenPaths)
        if let op = self.opacity { ghost.opacity = op }
        if let t = self.transform { ghost.transform = t }
        if self.hasBackground { ghost.backgroundColor = self.background }
      }
    }
  }
}

enum AttachSpecOutcome {
  case running([String])
  case delayedZeroActive([String])
  case completedImmediately
  case paused
  case none
}

struct MotionRestTransform: Equatable {
  var offset: CGPoint = .zero
  var depth: CGFloat = 0
  var scale: CGFloat = 1
  var angle: CGFloat = 0
  var axisX: CGFloat = 0
  var axisY: CGFloat = 0
  var axisZ: CGFloat = 1

  var zDegrees: CGFloat {
    guard axisX == 0, axisY == 0 else { return 0 }
    return axisZ < 0 ? -angle : angle
  }
}

struct KeyframeBasis {
  let size: CGSize
  let alpha: CGFloat
  let transform: MotionRestTransform
  var background: (UInt32, UInt32)?
}

extension MotionStopSpec {
  fileprivate func translation(in size: CGSize) -> CGPoint? {
    guard let t = translate else { return nil }
    return CGPoint(
      x: CGFloat(t.0) + CGFloat(t.2) * 0.01 * size.width,
      y: CGFloat(t.1) + CGFloat(t.3) * 0.01 * size.height)
  }
}

struct MotionPose {
  var opacity: Float?
  var translate: (CGPoint, CGFloat)?
  var scale: CGFloat?
  var rotateDeg: CGFloat?
  var background: (UInt32, UInt32)?

  var hasTransform: Bool { translate != nil || scale != nil || rotateDeg != nil }
  var isEmpty: Bool { opacity == nil && !hasTransform && background == nil }

  mutating func merge(_ other: MotionPose) {
    if let o = other.opacity { opacity = o }
    if let t = other.translate { translate = t }
    if let s = other.scale { scale = s }
    if let r = other.rotateDeg { rotateDeg = r }
    if let b = other.background { background = b }
  }
}

extension MotionHost: AppleKeyframeTracks {
  static func channelMask(of spec: MotionAnimSpec) -> UInt8 {
    var mask: UInt8 = 0
    for stop in spec.stops {
      if stop.opacity != nil { mask |= MotionWire.propOpacity }
      if stop.translate != nil { mask |= MotionWire.propTranslate }
      if stop.scale != nil { mask |= MotionWire.propScale }
      if stop.rotate != nil { mask |= MotionWire.propRotate }
      if stop.background != nil { mask |= MotionWire.propBackground }
      if mask == MotionWire.propValidMask { break }
    }
    return mask
  }

  static func animatedKeyPaths(of spec: MotionAnimSpec) -> Set<String> {
    let mask = channelMask(of: spec)
    var paths = Set<String>()
    if mask & MotionWire.propOpacity != 0 { paths.insert("opacity") }
    if mask & MotionWire.propTranslate != 0 {
      paths.insert("transform.translation.x")
      paths.insert("transform.translation.y")
    }
    if mask & MotionWire.propScale != 0 { paths.insert("transform.scale") }
    if mask & MotionWire.propRotate != 0 { paths.insert("transform.rotation.z") }
    if mask & MotionWire.propBackground != 0 { paths.insert("backgroundColor") }
    return paths
  }

  // UIKit can defer an animation added below a detached navigation page.
  // In that state neither animation(forKey:) nor removal sees it. Replace
  // the queued track before it can replay on the next occupant of the layer.
  func removeKeyframe(_ key: String, view: UIView?, paintLayer: CALayer?) {
    func cancel(_ layer: CALayer) {
      if view?.window == nil, layer.animation(forKey: key) == nil,
        let (_, path) = Self.parseKeyframeKey(key)
      {
        let reset = CABasicAnimation(keyPath: path == "delay" ? "zPosition" : String(path))
        reset.duration = 0.0001
        layer.add(reset, forKey: key)
      } else {
        layer.removeAnimation(forKey: key)
      }
    }
    if let view { cancel(view.layer) }
    if let paintLayer { cancel(paintLayer) }
  }

  // Removing a replacement before the transaction commits lets the deferred
  // animation replay. Only replacements use a basic animation in this namespace.
  func clearPaintAnimations(_ layer: CALayer?) {
    guard let layer, let keys = layer.animationKeys(), !keys.isEmpty else { return }
    var hasReplacement = false
    for key in keys {
      if key.hasPrefix("exact.keyframe."), layer.animation(forKey: key) is CABasicAnimation {
        hasReplacement = true
        break
      }
    }
    if !hasReplacement {
      layer.removeAllAnimations()
    } else {
      for key in keys
      where !key.hasPrefix("exact.keyframe.") || !(layer.animation(forKey: key) is CABasicAnimation)
      {
        layer.removeAnimation(forKey: key)
      }
    }
  }

  static func parseKeyframeKey(_ key: String) -> (Int, Substring)? {
    let prefix = "exact.keyframe."
    guard key.hasPrefix(prefix) else { return nil }
    let rest = key.dropFirst(prefix.count)
    guard let dot = rest.firstIndex(of: "."), let idx = Int(rest[..<dot]) else { return nil }
    return (idx, rest[rest.index(after: dot)...])
  }

  static func pruneGhostKeys(_ ghost: CALayer, before index: Int, keyPaths: Set<String>) {
    guard !keyPaths.isEmpty, let keys = ghost.animationKeys() else { return }
    for key in keys {
      if let (j, keyPath) = parseKeyframeKey(key), j < index, keyPaths.contains(String(keyPath)) {
        ghost.removeAnimation(forKey: key)
      }
    }
  }

  func restoreReleasedChannels(
    from oldPose: MotionPose, to newPose: MotionPose, for id: UInt32, view: UIView?,
    paintLayer: CALayer?, on session: SessionView
  ) {
    if oldPose.opacity != nil && newPose.opacity == nil {
      let restAlpha = restingAlpha(for: id, on: session)
      view?.alpha = restAlpha
      paintLayer?.opacity = Float(restAlpha)
    }
    if oldPose.hasTransform && !newPose.hasTransform {
      let base = baseTransform(for: id, on: session)
      view?.layer.transform = base
      paintLayer?.transform = base
      syncBoxShadowTransformHook(session, id, base)
    }
    if oldPose.background != nil && newPose.background == nil,
      let bgLayer = paintLayer ?? view?.layer
    {
      bgLayer.backgroundColor = restingBackgroundColor(for: id, view: view, on: session)
    }
  }

  func applyPose(
    _ pose: MotionPose, replacing old: MotionPose, for id: UInt32,
    view: UIView?, paintLayer: CALayer?, restTransform: MotionRestTransform,
    isDark: Bool, on session: SessionView
  ) {
    restoreReleasedChannels(
      from: old, to: pose, for: id, view: view, paintLayer: paintLayer, on: session)
    if let op = pose.opacity {
      let clamped = min(max(CGFloat(op), 0), 1)
      view?.alpha = clamped
      paintLayer?.opacity = Float(clamped)
    }
    if pose.hasTransform {
      let t = makeTransform(for: pose, restTransform: restTransform)
      view?.layer.transform = t
      paintLayer?.transform = t
      syncBoxShadowTransformHook(session, id, t)
    }
    if let bg = pose.background, let bgLayer = paintLayer ?? view?.layer {
      bgLayer.backgroundColor = packedCGColor(isDark ? bg.1 : bg.0)
    }
  }

  func applyPoseTransform(_ pose: MotionPose, for id: UInt32, on session: SessionView) {
    let view = session.views[id]
    let paintLayer = paintLayerFor(id, on: session)
    let size = targetBoundsSize(for: id, view: view, on: session)
    let t = makeTransform(
      for: pose, restTransform: restingTransform(for: id, size: size, on: session))
    withoutMotionActions {
      view?.layer.transform = t
      paintLayer?.transform = t
      syncBoxShadowTransformHook(session, id, t)
    }
  }

  func animatePressProp(
    on layer: CALayer,
    keyPath: String,
    key: String,
    from: Any,
    to: Any,
    duration: CFTimeInterval,
    timing: CAMediaTimingFunction
  ) {
    if duration <= 0 {
      layer.removeAnimation(forKey: key)
      return
    }
    let anim = CABasicAnimation(keyPath: keyPath)
    anim.fromValue = from
    anim.toValue = to
    anim.duration = duration
    anim.timingFunction = timing
    layer.add(anim, forKey: key)
  }

  // Siblings added after touch-up share the control's animation clock.
  func inheritPressRelease(from source: CALayer, to paint: CALayer?, shadows: [CALayer]) {
    func copy(_ key: String, to layer: CALayer) {
      if let curve = source.animation(forKey: key), layer.animation(forKey: key) == nil {
        layer.add(curve, forKey: key)
      }
    }
    if let paint {
      copy("exact.press.transform", to: paint)
      copy("exact.press.opacity", to: paint)
    }
    for shadow in shadows { copy("exact.press.transform", to: shadow) }
  }

  // The box presenter may already have written the new model transform. The
  // release curve still masks it until the curve reaches its old destination.
  func cancelStalePressTransform(
    _ id: UInt32, layer: CALayer, target: CATransform3D, on session: SessionView
  ) {
    let key = "exact.press.transform"
    guard let animation = layer.animation(forKey: key) as? CABasicAnimation,
      let end = animation.toValue as? NSValue,
      !CATransform3DEqualToTransform(end.caTransform3DValue, target)
    else { return }
    layer.removeAnimation(forKey: key)
    paintLayerFor(id, on: session)?.removeAnimation(forKey: key)
    clearShadowPress(id, on: session)
  }

  func cancelStalePressOpacity(
    _ id: UInt32, layer: CALayer, target: Float, on session: SessionView
  ) {
    let key = "exact.press.opacity"
    guard let animation = layer.animation(forKey: key) as? CABasicAnimation,
      let end = animation.toValue as? NSNumber, end.floatValue != target
    else { return }
    layer.removeAnimation(forKey: key)
    paintLayerFor(id, on: session)?.removeAnimation(forKey: key)
  }

  func removePressAnimations(from layer: CALayer) {
    layer.removeAnimation(forKey: "exact.press.opacity")
    layer.removeAnimation(forKey: "exact.press.transform")
    layer.removeAnimation(forKey: "exact.press.backgroundColor")
  }

  func pressedAlpha(_ rest: CGFloat, _ row: ExactScenePressFeedback?) -> CGFloat {
    guard let row, row.flags & MotionPressFlag.hasOpacity != 0 else { return rest }
    let factor: CGFloat = row.flags & MotionPressFlag.opacityAbsolute != 0 ? 1 : rest
    return min(max(CGFloat(row.opacity) * factor, 0), 1)
  }

  func makeTransform(
    for pose: MotionPose, restTransform: MotionRestTransform, press: ExactScenePressFeedback? = nil
  ) -> CATransform3D {
    let tr = pose.translate ?? (restTransform.offset, restTransform.depth)
    var t = CATransform3DMakeTranslation(tr.0.x, tr.0.y, tr.1)
    if let deg = pose.rotateDeg {
      t = CATransform3DRotate(t, deg * .pi / 180.0, 0, 0, 1)
    } else if restTransform.angle != 0 {
      t = CATransform3DRotate(
        t, restTransform.angle * .pi / 180, restTransform.axisX, restTransform.axisY,
        restTransform.axisZ)
    }
    var scale = pose.scale ?? restTransform.scale
    if let press, press.flags & MotionPressFlag.hasScale != 0 { scale *= CGFloat(press.scale) }
    return CATransform3DScale(t, scale, scale, 1)
  }

  func sampleSpec(
    _ spec: MotionAnimSpec, atProgress p: Double, basis: KeyframeBasis
  ) -> MotionPose {
    var pose = MotionPose()
    let mask = Self.channelMask(of: spec)
    guard mask != 0 else { return pose }
    if mask & MotionWire.propOpacity != 0,
      let op = sampleTrack(
        spec: spec, progress: p, resting: Float(basis.alpha), extract: { $0.opacity },
        lerp: { a, b, t in Float(Double(a) + (Double(b) - Double(a)) * t) })
    {
      pose.opacity = min(max(op, 0), 1)
    }
    if mask & MotionWire.propTranslate != 0,
      let pt = sampleTrack(
        spec: spec, progress: p, resting: basis.transform.offset,
        extract: { $0.translation(in: basis.size) },
        lerp: { a, b, t in
          CGPoint(x: a.x + (b.x - a.x) * CGFloat(t), y: a.y + (b.y - a.y) * CGFloat(t))
        })
    {
      pose.translate = (pt, basis.transform.depth)
    }
    if mask & MotionWire.propScale != 0,
      let sc = sampleTrack(
        spec: spec, progress: p, resting: basis.transform.scale,
        extract: { $0.scale.map(CGFloat.init) }, lerp: { a, b, t in a + (b - a) * CGFloat(t) })
    {
      pose.scale = sc
    }
    if mask & MotionWire.propRotate != 0,
      let deg = sampleTrack(
        spec: spec, progress: p, resting: basis.transform.zDegrees,
        extract: { $0.rotate.map(CGFloat.init) }, lerp: { a, b, t in a + (b - a) * CGFloat(t) })
    {
      pose.rotateDeg = deg
    }
    if mask & MotionWire.propBackground != 0,
      let bg = sampleTrack(
        spec: spec, progress: p, resting: basis.background ?? (0, 0), extract: { $0.background },
        lerp: { a, b, t in (Self.lerpPackedRGBA(a.0, b.0, t), Self.lerpPackedRGBA(a.1, b.1, t)) })
    {
      pose.background = bg
    }
    return pose
  }

  /// Premultiplied sRGB RGBA linear interpolation matching `motion/src/property.rs` (CSS Color 4).
  static func lerpPackedRGBA(_ a: UInt32, _ b: UInt32, _ t: Double) -> UInt32 {
    let aa = Double(a & 0xff) / 255.0
    let ba = Double(b & 0xff) / 255.0
    let pa = min(max(aa + (ba - aa) * t, 0.0), 1.0)
    if pa <= 0.0 { return 0 }
    func ch(_ shift: UInt32) -> UInt32 {
      let av = Double((a >> shift) & 0xff) / 255.0 * aa
      let bv = Double((b >> shift) & 0xff) / 255.0 * ba
      return UInt32(min(max(round(((av + (bv - av) * t) / pa) * 255.0), 0.0), 255.0))
    }
    let qa = UInt32(min(max(round(pa * 255.0), 0.0), 255.0))
    return (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | qa
  }

  func makeExitDelayDelegate(
    _ spec: MotionAnimSpec, index idx: Int, ghost: CALayer, basis: KeyframeBasis,
    restingTransform: CATransform3D, restingBg: CGColor?, isDark: Bool
  ) -> CAAnimationDelegate? {
    guard !spec.stops.isEmpty, !spec.paused, spec.activeDuration == 0, spec.delayMs > 0 else {
      return nil
    }
    if spec.fillsAfter {
      let afterPose = sampleSpec(
        spec, atProgress: Self.finalDirectedProgress(spec), basis: basis)
      guard !afterPose.isEmpty else { return nil }
      return MotionExitDelayDelegate(
        ghost: ghost, specIndex: idx,
        opacity: afterPose.opacity.map { Float(min(max(CGFloat($0), 0), 1)) },
        transform: afterPose.hasTransform
          ? makeTransform(for: afterPose, restTransform: basis.transform) : nil,
        hasBackground: afterPose.background != nil,
        background: afterPose.background.map { packedCGColor(isDark ? $0.1 : $0.0) },
        overriddenPaths: Self.animatedKeyPaths(of: spec))
    }
    if spec.fillMode == 2 {
      let beforePose = sampleSpec(spec, atProgress: spec.initialProgress, basis: basis)
      guard !beforePose.isEmpty else { return nil }
      return MotionExitDelayDelegate(
        ghost: ghost, specIndex: idx,
        opacity: beforePose.opacity != nil ? Float(basis.alpha) : nil,
        transform: beforePose.hasTransform ? restingTransform : nil,
        hasBackground: beforePose.background != nil, background: restingBg, overriddenPaths: [])
    }
    return nil
  }

  func attachSingleKeyframeSpec(
    _ spec: MotionAnimSpec, index idx: Int, initialLocalTime: Double, nodeId: UInt32,
    runToken: UInt64, layers: [CALayer], bgLayer: CALayer, basis: KeyframeBasis,
    restingBg: CGColor?, isDark: Bool, isExit: Bool, exitDelayDelegate: CAAnimationDelegate? = nil
  ) -> AttachSpecOutcome {
    if spec.stops.isEmpty { return .none }
    if spec.paused { return .paused }

    let effectiveDelay = Double(spec.delayMs) / 1000 - initialLocalTime
    let totalActive = spec.activeDuration
    if totalActive == 0 {
      if effectiveDelay <= 0.0 {
        return .completedImmediately
      }
      guard isExit || spec.fillsBefore || spec.fillsAfter, let target = layers.first else {
        return .none
      }
      var delayedKeys: [String] = []
      if spec.fillsBefore {
        // Delay holds use transparent black for a missing background stop.
        var hold = basis
        hold.background = nil
        let beforePose = sampleSpec(spec, atProgress: spec.initialProgress, basis: hold)
        let keepHold = (spec.fillMode == 3)
        func addHold(_ keyPath: String, value: Any, to targets: [CALayer] = layers) {
          let holdKey = "exact.keyframe.\(idx).\(keyPath)"
          for layer in targets {
            let hold = CAKeyframeAnimation(keyPath: keyPath)
            hold.keyTimes = [0, 1]
            hold.values = [value, value]
            hold.duration = effectiveDelay
            hold.fillMode = keepHold ? .forwards : .removed
            hold.isRemovedOnCompletion = !keepHold
            layer.add(hold, forKey: holdKey)
          }
          if !targets.isEmpty { delayedKeys.append(holdKey) }
        }
        if let op = beforePose.opacity { addHold("opacity", value: op) }
        if let (pt, _) = beforePose.translate {
          addHold("transform.translation.x", value: pt.x)
          addHold("transform.translation.y", value: pt.y)
        }
        if let sc = beforePose.scale { addHold("transform.scale", value: sc) }
        if let rot = beforePose.rotateDeg {
          addHold("transform.rotation.z", value: CGFloat(rot) * .pi / 180.0)
        }
        if let bgPair = beforePose.background {
          addHold(
            "backgroundColor", value: packedCGColor(isDark ? bgPair.1 : bgPair.0), to: [bgLayer])
        } else if spec.stops.contains(where: { $0.background != nil }) {
          addHold("backgroundColor", value: restingBg ?? UIColor.clear.cgColor, to: [bgLayer])
        }
      }
      let anim = CAKeyframeAnimation(keyPath: "zPosition")
      anim.keyTimes = [0, 1]
      anim.values = [target.zPosition, target.zPosition]
      anim.duration = 0.0001
      anim.beginTime = target.convertTime(CACurrentMediaTime(), from: nil) + effectiveDelay
      anim.isRemovedOnCompletion = true
      if !isExit {
        anim.delegate = MotionCompletionDelegate(
          host: self, nodeId: nodeId, specIndex: idx, runToken: runToken)
      } else if let exitDelayDelegate {
        anim.delegate = exitDelayDelegate
      }
      let key = "exact.keyframe.\(idx).delay"
      target.add(anim, forKey: key)
      delayedKeys.append(key)
      return .delayedZeroActive(delayedKeys)
    }

    if !spec.infinite && effectiveDelay <= -totalActive {
      return .completedImmediately
    }

    let mask = Self.channelMask(of: spec)
    guard mask != 0 else { return .none }
    let rev = spec.direction == 1 || spec.direction == 3
    var addedKeys: [String] = []
    let mediaNow = effectiveDelay != 0 ? CACurrentMediaTime() : 0
    let now0 =
      (effectiveDelay != 0 && !layers.isEmpty) ? layers[0].convertTime(mediaNow, from: nil) : nil
    let now1 =
      (effectiveDelay != 0 && layers.count > 1) ? layers[1].convertTime(mediaNow, from: nil) : nil
    func attach(
      _ path: String, times: [NSNumber], values: [Any], timings: [CAMediaTimingFunction],
      to targets: [CALayer] = layers, cachedNows: Bool = true
    ) {
      let key = "exact.keyframe.\(idx).\(path)"
      for (li, target) in targets.enumerated() {
        let now = cachedNows ? (li == 0 ? now0 : (li == 1 ? now1 : nil)) : nil
        let (anim, commit) = makeAppleKeyframe(
          spec, path, times, values, timings, target, effectiveDelay, isExit, now: now)
        if commit && li == 0 {
          anim.delegate = MotionCompletionDelegate(
            host: self, nodeId: nodeId, specIndex: idx, runToken: runToken)
        }
        target.add(anim, forKey: key)
      }
      if !targets.isEmpty { addedKeys.append(key) }
    }

    if mask & MotionWire.propOpacity != 0,
      let tr = buildTrack(
        spec: spec, reverse: rev, resting: Float(basis.alpha), extract: \.opacity)
    {
      attach("opacity", times: tr.times, values: tr.values, timings: tr.timings)
    }
    if mask & MotionWire.propTranslate != 0,
      let tr = buildTrack(
        spec: spec, reverse: rev, resting: basis.transform.offset,
        extract: { $0.translation(in: basis.size) })
    {
      let animX = tr.values.contains { $0.x != basis.transform.offset.x }
      let animY = tr.values.contains { $0.y != basis.transform.offset.y } || !animX
      if animX {
        attach(
          "transform.translation.x", times: tr.times, values: tr.values.map(\.x),
          timings: tr.timings)
      }
      if animY {
        attach(
          "transform.translation.y", times: tr.times, values: tr.values.map(\.y),
          timings: tr.timings)
      }
    }
    if mask & MotionWire.propScale != 0,
      let tr = buildTrack(
        spec: spec, reverse: rev, resting: basis.transform.scale,
        extract: { $0.scale.map(CGFloat.init) })
    {
      attach("transform.scale", times: tr.times, values: tr.values, timings: tr.timings)
    }
    if mask & MotionWire.propRotate != 0,
      let tr = buildTrack(
        spec: spec, reverse: rev, resting: basis.transform.zDegrees * .pi / 180,
        extract: { $0.rotate.map { CGFloat($0) * .pi / 180 } })
    {
      attach("transform.rotation.z", times: tr.times, values: tr.values, timings: tr.timings)
    }
    if mask & MotionWire.propBackground != 0,
      let tr = buildTrack(
        spec: spec, reverse: rev, resting: restingBg ?? UIColor.clear.cgColor,
        extract: { $0.background.map { packedCGColor(isDark ? $0.1 : $0.0) } })
    {
      attach(
        "backgroundColor", times: tr.times, values: tr.values, timings: tr.timings,
        to: [bgLayer], cachedNows: layers.first === bgLayer)
    }

    return addedKeys.isEmpty ? .none : .running(addedKeys)
  }

  // MARK: - Helpers

  func displayScale(for view: UIView?, on session: SessionView) -> CGFloat {
    let scale =
      view?.window?.windowScene?.screen.scale
      ?? session.window?.windowScene?.screen.scale
      ?? view?.traitCollection.displayScale
      ?? session.traitCollection.displayScale
    return scale > 0 ? scale : 1.0
  }

  func paintLayerFor(_ id: UInt32, on session: SessionView) -> CALayer? {
    #if APPEARANCE
      return session.layers[id]
    #else
      return nil
    #endif
  }

  func restingAlpha(for id: UInt32, on session: SessionView) -> CGFloat {
    guard let effect: ExactSceneEffect = session.snapshot?.row(id, .effect) else { return 1.0 }
    return min(max(CGFloat(effect.opacity), 0), 1)
  }

  func targetBoundsSize(for id: UInt32, view: UIView?, on session: SessionView) -> CGSize {
    if let view, view.bounds.size != .zero {
      return view.bounds.size
    }
    if let n = session.snapshot?.node(id) {
      return CGSize(width: CGFloat(n.width), height: CGFloat(n.height))
    }
    return .zero
  }

  // A spring sample is a presentation value. Only a change to its authored
  // target can supersede a completed keyframe on the same channel.
  func authoredTransform(
    for id: UInt32, size: CGSize, on session: SessionView
  ) -> MotionRestTransform {
    guard var box = boxTransform(for: id, size: size, on: session) else {
      return gestureMotionTarget(session, id) ?? MotionRestTransform()
    }
    // A gesture encodes a planar rotation as signed degrees around positive z.
    if box.axisX == 0 && box.axisY == 0 {
      box.angle = box.zDegrees
      box.axisZ = 1
    }
    return box
  }

  func restingTransform(
    for id: UInt32, size: CGSize, on session: SessionView
  ) -> MotionRestTransform {
    boxTransform(for: id, size: size, on: session)
      ?? gestureMotionPose(session, id)?.transform ?? MotionRestTransform()
  }

  private func boxTransform(
    for id: UInt32, size: CGSize, on session: SessionView
  ) -> MotionRestTransform? {
    guard let tr: ExactSceneTransform = session.snapshot?.row(id, .transform) else { return nil }
    let dx = CGFloat(tr.tx) + CGFloat(tr.tx_pct) * 0.01 * size.width
    let dy = CGFloat(tr.ty) + CGFloat(tr.ty_pct) * 0.01 * size.height
    return MotionRestTransform(
      offset: CGPoint(x: dx, y: dy), depth: CGFloat(tr.tz), scale: CGFloat(tr.scale),
      angle: CGFloat(tr.angle), axisX: CGFloat(tr.axis_x), axisY: CGFloat(tr.axis_y),
      axisZ: CGFloat(tr.axis_z))
  }

  func baseTransform(for id: UInt32, on session: SessionView) -> CATransform3D {
    let size = targetBoundsSize(for: id, view: session.views[id], on: session)
    let rest = restingTransform(for: id, size: size, on: session)
    return makeTransform(for: MotionPose(), restTransform: rest)
  }

  func isDarkScheme(for view: UIView?, on session: SessionView) -> Bool {
    var cur = view
    while let v = cur, v !== session {
      if v.overrideUserInterfaceStyle != .unspecified {
        return v.overrideUserInterfaceStyle == .dark
      }
      cur = v.superview
    }
    if session.overrideUserInterfaceStyle != .unspecified {
      return session.overrideUserInterfaceStyle == .dark
    }
    return session.traitCollection.userInterfaceStyle == .dark
  }

  private func packedColor(_ n: UInt32) -> UIColor {
    UIColor(
      red: CGFloat((n >> 24) & 255) / 255, green: CGFloat((n >> 16) & 255) / 255,
      blue: CGFloat((n >> 8) & 255) / 255, alpha: CGFloat(n & 255) / 255)
  }

  func packedCGColor(_ n: UInt32) -> CGColor { packedColor(n).cgColor }

  func resolvePackedColor(
    _ light: UInt32, _ dark: UInt32, for view: UIView?, on session: SessionView
  ) -> UIColor {
    packedColor(isDarkScheme(for: view, on: session) ? dark : light)
  }

  func restingBackgroundPair(for id: UInt32, on session: SessionView) -> (UInt32, UInt32)? {
    guard let p: ExactScenePaint = session.snapshot?.row(id, .paint) else { return nil }
    return (p.background_light, p.background_dark)
  }

  func restingBackgroundColor(
    for id: UInt32, view: UIView?, on session: SessionView
  ) -> CGColor? {
    guard let p: ExactScenePaint = session.snapshot?.row(id, .paint) else { return nil }
    return resolvePackedColor(p.background_light, p.background_dark, for: view, on: session).cgColor
  }
}
