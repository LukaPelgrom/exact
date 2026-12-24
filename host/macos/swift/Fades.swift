/// Keep animation time on the layer. A retained row can move or receive
/// different exit instructions without restarting its entrance.
@MainActor final class MacFades: AppleKeyframeTracks {
  /// Transform tracks add to the static transform the laid-out frame holds.
  typealias Track = (path: String, value: (MotionStopSpec) -> Double?)

  // Additive transforms would sum. Keep every clock but play only the last writer.
  struct Channels {
    var opacity, rotate, scale, translate: Int?

    init(_ specs: [MotionAnimSpec]) {
      for (i, spec) in specs.enumerated() {
        for stop in spec.stops {
          if stop.opacity != nil { opacity = i }
          if stop.rotate != nil { rotate = i }
          if macScaleKeyframes && stop.scale != nil { scale = i }
          if stop.translate != nil { translate = i }
        }
      }
    }
  }

  struct Basis: Equatable {
    let reduced: Bool, opacity, w, h, angle, x, y: Float
    var scale: Float

    /// An exit starts at the scale on screen. A negative scale and a half
    /// turn share a matrix, so take the sign from the placement.
    func shown(_ pose: CGAffineTransform) -> Basis {
      var basis = self
      basis.scale = copysign(Float(hypot(pose.a, pose.b)), scale)
      return basis
    }
  }

  typealias Clock = (start: Double, pause: Double?)

  private struct State {
    weak var layer: CALayer?
    let generation: UInt32
    let wire: String
    let enter: [MotionAnimSpec]
    let exit: [MotionAnimSpec]
    let channels: Channels
    let clocks: [Clock]
    let basis: Basis

    func clear() {
      for key in layer?.animationKeys() ?? [] where key.hasPrefix("exact.keyframe.") {
        layer?.removeAnimation(forKey: key)
      }
    }
  }

  private var states: [UInt32: State] = [:]

  // An implicit stop takes the new placement's scale at the same local time.
  func scale(_ id: UInt32, at time: Double? = nil, resting: CGFloat) -> CGFloat? {
    guard let state = states[id], let i = state.channels.scale, let layer = state.layer else {
      return nil
    }
    let now = time ?? layer.convertTime(CACurrentMediaTime(), from: nil)
    let spec = state.enter[i]
    let clock = state.clocks[i]
    guard let p = Self.directedProgress(spec, atLocalTime: clock.pause ?? (now - clock.start))
    else { return nil }
    return sampleTrack(
      spec: spec, progress: p, resting: resting, extract: { $0.scale.map { CGFloat($0) } },
      lerp: { $0 + ($1 - $0) * $2 })
  }

  func compact(floor: Int) { compactMacDict(&states, floor: floor) }

  func retire(
    _ host: SessionView, _ snapshot: Snapshot, _ removed: [UInt32], _ whole: Bool,
    _ recycled: (UInt32) -> Bool
  ) {
    guard !states.isEmpty else { return }
    let gone = whole ? host.views.keys.filter { snapshot.node($0) == nil } : removed
    guard !gone.isEmpty else { return }
    lazy var retiring = Set(gone.lazy.compactMap { host.views[$0].map(ObjectIdentifier.init) })
    lazy var reduced = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    for id in gone {
      guard let old = states.removeValue(forKey: id) else { continue }
      defer { old.clear() }
      guard !old.exit.isEmpty, !recycled(id), !reduced, let view = host.views[id],
        view.window != nil, !view.isHiddenOrHasHiddenAncestor, let layer = old.layer,
        layer === view.layer
      else { continue }
      var parent = view.superview
      while let item = parent, !retiring.contains(ObjectIdentifier(item)) {
        parent = item.superview
      }
      if parent == nil { depart(layer, old.exit, old.basis, scale: host.textScale) }
    }
  }

  func apply(_ host: SessionView, _ snapshot: Snapshot, _ updates: [UInt32]) {
    guard !states.isEmpty || snapshot.hasTable(.keyframeanim) else { return }
    lazy var reduced = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    for id in updates {
      guard snapshot.row(id, .keyframeanim) as ExactSceneKeyframeAnim? != nil,
        let view = host.views[id], let layer = view.layer, let node = snapshot.node(id)
      else {
        if !states.isEmpty { states.removeValue(forKey: id)?.clear() }
        continue
      }
      let wire = snapshot.sideText(id, .keyframeanim)
      let transform: ExactSceneTransform? = snapshot.row(id, .transform)
      let r = transform ?? .init()
      let (w, h) = (Float(view.bounds.width) / 100, Float(view.bounds.height) / 100)
      let basis = Basis(
        reduced: reduced, opacity: layer.opacity, w: w, h: h,
        angle: r.axis_z < 0 ? -r.angle : r.angle, x: r.tx + r.tx_pct * w, y: r.ty + r.ty_pct * h,
        scale: transform?.scale ?? 1)
      var old = states[id]
      if old?.layer !== layer || old?.generation != node.generation {
        old?.clear()
        old = nil
      }
      var previous = old?.basis
      if old?.channels.rotate == nil, old?.channels.scale == nil,
        previous?.scale.sign == basis.scale.sign
      {
        previous?.scale = basis.scale
      }
      if let old, old.wire == wire, previous == basis { continue }
      guard let decoded = MotionWire.decode(wire) else {
        states.removeValue(forKey: id)?.clear()
        continue
      }
      // Newly mounted layers can still be waiting for AppKit to attach
      // their ancestors. Start them on the window's existing clock.
      let now = (host.layer ?? layer).convertTime(CACurrentMediaTime(), from: nil)
      let clocks = decoded.enter.enumerated().map { i, spec -> Clock in
        var elapsed = 0.0
        if let old, old.enter.indices.contains(i), Self.sameSpecIgnoringPaused(old.enter[i], spec) {
          elapsed = old.clocks[i].pause ?? (now - old.clocks[i].start)
        }
        return (now - elapsed, spec.paused ? elapsed : nil)
      }
      let channels = Channels(decoded.enter)
      if old?.enter != decoded.enter || previous != basis {
        old?.clear()
        play(decoded.enter, layer, basis, now, clocks: clocks, channels: channels)
      }
      states[id] = State(
        layer: layer, generation: node.generation, wire: wire, enter: decoded.enter,
        exit: decoded.exit, channels: channels, clocks: clocks, basis: basis)
    }
  }

  func play(
    _ specs: [MotionAnimSpec], _ layer: CALayer, _ b: Basis, _ now: Double, clocks: [Clock]? = nil,
    channels: Channels? = nil
  ) {
    let writers = channels ?? Channels(specs)
    let prefix = clocks == nil ? "exact.exit" : "exact.keyframe"
    func install(_ index: Int?, _ track: Track) {
      guard let i = index else { return }
      let elapsed = clocks.map { now - $0[i].start } ?? 0
      let key = "\(prefix).\(i).\(track.path)"
      play(specs[i], layer, key, elapsed, b.reduced, clocks == nil, now, track)
    }
    install(writers.opacity, ("opacity", { $0.opacity.map(Double.init) }))
    install(writers.rotate, ("transform", { $0.rotate.map { Double($0 - b.angle) * .pi / 180 } }))
    if macScaleKeyframes && b.scale != 0 {
      install(writers.scale, ("transform.scale", { $0.scale.map { Double($0 / b.scale) } }))
    }
    install(
      writers.translate,
      ("transform.translation.x", { $0.translate.map { Double($0.0 + $0.2 * b.w - b.x) } }))
    install(
      writers.translate,
      ("transform.translation.y", { $0.translate.map { Double($0.1 + $0.3 * b.h - b.y) } }))
  }

  private func play(
    _ spec: MotionAnimSpec, _ layer: CALayer, _ key: String, _ elapsed: Double,
    _ reduced: Bool, _ exit: Bool, _ now: Double, _ track: Track
  ) {
    let scaling = track.path == "transform.scale"
    let path = scaling ? "transform" : track.path
    let resting = path == "opacity" ? Double(layer.opacity) : (scaling ? 1 : 0)
    // AppKit anchors the layer at its origin. Measure the centre through the
    // transform it holds: its placement, and on exit the entry it interrupted.
    func add(_ anim: CAKeyframeAnimation) {
      anim.isAdditive = path != "opacity"
      guard path == "transform" else { return layer.add(anim, forKey: key) }
      let c = CGPoint(x: layer.bounds.width / 2, y: layer.bounds.height / 2)
        .applying(layer.affineTransform())
      if scaling {
        // Apply scale after rotation. Move the origin on the same clock so
        // the presentation layer and the rendered image agree on the centre.
        let move = anim.copy() as! CAKeyframeAnimation
        move.keyPath = "position"
        move.values = (anim.values as! [Double]).map { s in
          NSValue(point: CGPoint(x: (1 - s) * c.x, y: (1 - s) * c.y))
        }
        layer.add(move, forKey: "\(key).position")
        for (axis, function) in [("x", CAValueFunctionName.scaleX), ("y", .scaleY)] {
          anim.valueFunction = CAValueFunction(name: function)
          layer.add(anim, forKey: "\(key).\(axis)")
        }
        return
      }
      // The window server applies each additive matrix after the last.
      anim.valueFunction = CAValueFunction(name: .rotateZ)
      for sign: CGFloat in [-1, 0, 1] {
        let pin = sign == 0 ? anim : anim.copy() as! CAKeyframeAnimation
        let move = NSValue(caTransform3D: CATransform3DMakeTranslation(sign * c.x, sign * c.y, 0))
        if sign != 0 { (pin.valueFunction, pin.values) = (nil, anim.values?.map { _ in move }) }
        layer.add(pin, forKey: sign == 0 ? key : "\(key).\(sign)")
      }
    }
    let delay = Double(spec.delayMs) / 1000 - elapsed
    let duration = Double(spec.durationMs) / 1000
    let active =
      duration == 0 ? 0 : (spec.infinite ? Double.infinity : duration * Double(spec.iterations))
    func sample(_ progress: Double) -> Double {
      sampleTrack(
        spec: spec, progress: progress, resting: resting, extract: track.value,
        lerp: { $0 + ($1 - $0) * $2 }) ?? resting
    }

    if spec.paused || reduced || active == 0 || delay + active <= 0 {
      let forward = spec.fillMode == 1 || spec.fillMode == 3
      let final = Self.finalDirectedProgress(
        direction: spec.direction, iterations: spec.iterations, infinite: spec.infinite)
      let held = CAKeyframeAnimation(keyPath: path)
      (held.duration, held.fillMode, held.isRemovedOnCompletion) = (0.0001, .both, false)
      if spec.paused {
        guard let p = Self.directedProgress(spec, atLocalTime: elapsed) else { return }
        held.values = Array(repeating: sample(p), count: 2)
      } else if !reduced && active == 0 && delay > 0 {
        let before = Self.directedProgress(spec, atLocalTime: elapsed).map(sample) ?? resting
        (held.calculationMode, held.keyTimes) = (.discrete, [0, 1])
        held.values = [before, forward ? sample(final) : resting]
        (held.duration, held.beginTime, held.isRemovedOnCompletion) = (delay, now, !forward)
      } else {
        guard forward && active.isFinite else { return }
        let value = sample(final)
        guard value != resting else { return }
        held.values = [value, value]
      }
      return add(held)
    }
    guard
      let frames = buildTrack(
        spec: spec, reverse: spec.direction == 1 || spec.direction == 3, resting: resting,
        extract: track.value)
    else { return }
    let (anim, _) = makeAppleKeyframe(
      spec, path, frames.times, frames.values, frames.timings, layer, delay, exit, now: now)
    if delay == 0 { anim.beginTime = now }
    add(anim)
  }

  // Only the image outlives the view. An exiting card neither receives
  // events nor remains in AppKit's accessibility tree.
  private func depart(_ source: CALayer, _ specs: [MotionAnimSpec], _ b: Basis, scale: CGFloat) {
    let visible = specs.contains {
      Double($0.durationMs) * Double($0.iterations) + Double($0.delayMs) > 0
    }
    let live = source.presentation() ?? source
    let bounds = source.bounds
    guard visible, let parent = source.superlayer, !bounds.isEmpty else { return }
    let factor = min(scale, 2048 / max(bounds.width, bounds.height))
    guard
      let context = macBitmapContext(
        Int(ceil(bounds.width * factor)), Int(ceil(bounds.height * factor)))
    else { return }
    let ghost = CALayer()
    ghost.name = "exact.exit"
    ghost.position = live.position
    ghost.anchorPoint = live.anchorPoint
    ghost.bounds = live.bounds
    ghost.transform = live.transform
    ghost.zPosition = live.zPosition
    ghost.opacity = live.opacity
    ghost.contentsScale = factor
    // AppKit can flip an ancestor alone. Match the source's effective
    // coordinates when drawing into the bottom-up bitmap context.
    let flipped = source.contentsAreFlipped()
    if flipped { context.translateBy(x: 0, y: CGFloat(context.height)) }
    context.scaleBy(x: factor, y: flipped ? -factor : factor)
    context.translateBy(x: -bounds.origin.x, y: -bounds.origin.y)
    let alpha = source.opacity
    source.opacity = 1
    source.render(in: context)
    source.opacity = alpha
    guard let image = context.makeImage() else { return }
    ghost.contents = image
    parent.insertSublayer(ghost, above: source)
    CATransaction.begin()
    CATransaction.setCompletionBlock { [weak ghost] in ghost?.removeFromSuperlayer() }
    let now = parent.convertTime(CACurrentMediaTime(), from: nil)
    play(specs, ghost, b.shown(live.affineTransform()), now)
    CATransaction.commit()
  }
}
