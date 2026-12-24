// AppKit may coalesce several scene commits before updateLayer.
// Set the policy here and observe only the fill it actually paints.
@MainActor struct MacBackground {
  private var transition: BackgroundTransition?
  private var generation: UInt32?

  mutating func configure(_ snapshot: Snapshot, _ node: ExactSceneNode) {
    guard let row: ExactSceneTransform = snapshot.row(node.node, .transform),
      row.transitions & 64 != 0
    else {
      reset()
      return
    }
    if generation != node.generation {
      reset()
      generation = node.generation
      transition = BackgroundTransition()
    }
    transition?.configure(row.background_timing)
  }

  mutating func reset() {
    transition?.cancel()
    transition = nil
    generation = nil
  }

  func detach() { transition?.detach() }
  var active: Bool { transition != nil }

  func painted(_ layer: CALayer) {
    transition?.painted(layer, reduced: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
  }
}

/// Keep the old model only through the current commit. AppKit owns the
/// destination and Core Animation owns any intermediate value.
@MainActor struct MacTransitions {
  private struct Before {
    let view: NSView
    let generation: UInt32
    let row: ExactSceneTransform
    let opacity: CGFloat
    let size: CGSize
    let position: CGPoint
    let parent: NSView?
    let correction: CGPoint
    let keyframe: MacScaleSample
  }
  private let viewportChanged: Bool
  private var introduced = Set<UInt32>()
  private var prior: [UInt32: Before] = [:]

  init(_ host: SessionView, _ snapshot: Snapshot, _ revision: Revision) {
    viewportChanged = host.layoutViewport.changed(host)
    if revision.header.whole != 0 {
      guard snapshot.hasTable(.transform) else { return }
      for id in host.views.keys { capture(host, snapshot, id) }
    } else {
      let hasTransform = snapshot.hasTable(.transform)
      for row in revision.transforms {
        if hasTransform { capture(host, snapshot, row.node) }
        // A new transform can arrive on an already attached recycled row.
        if MacLayoutViewport.enabled, row.transitions & 16 != 0, prior[row.node] == nil {
          introduced.insert(row.node)
        }
      }
      guard hasTransform else { return }
      for row in revision.effects { capture(host, snapshot, row.node) }
      for removal in revision.removals
      where removal.table == SceneTable.transform.rawValue
        || removal.table == SceneTable.effect.rawValue
      {
        capture(host, snapshot, UInt32(truncatingIfNeeded: removal.key))
      }
    }
  }

  // Placement includes descendants carried by a layout-only parent.
  // The transform row is unchanged unless we handled it before the commit.
  mutating func placing(_ host: SessionView, _ snapshot: Snapshot, _ id: UInt32) {
    guard MacLayoutViewport.enabled, snapshot.hasTable(.transform),
      !introduced.contains(id), host.views[id]?.superview != nil
    else { return }
    capture(host, snapshot, id, layoutOnly: true)
  }

  private mutating func capture(
    _ host: SessionView, _ snapshot: Snapshot, _ id: UInt32, layoutOnly: Bool = false
  ) {
    guard prior[id] == nil, let view = host.views[id],
      let node = snapshot.node(id),
      let row: ExactSceneTransform = snapshot.row(id, .transform), row.transitions != 0
    else { return }
    if layoutOnly && row.transitions & 16 == 0 { return }
    let placed = CGFloat(row.scale)
    let sample =
      macScaleKeyframes && row.transitions & 17 != 0 ? host.fades.scale(id, resting: placed) : nil
    var correction = CGPoint.zero
    // A layout spring and a centred scale both add to position. Recover
    // the scale part from its own clock before replacing either animation.
    if row.transitions & 16 != 0, macScaleKeyframes || row.transitions & 1 != 0,
      let layer = view.layer
    {
      if sample != nil || layer.animation(forKey: "exact.transform.scale.x") != nil,
        let live = layer.presentation()
      {
        let delta = placed - Self.displayedScale(live, sign: sample ?? placed)
        let half = row.rotatedHalf(view.bounds.size)
        correction = CGPoint(x: half.x * delta, y: half.y * delta)
      }
    }
    prior[id] = Before(
      view: view, generation: node.generation, row: row, opacity: view.alphaValue,
      size: view.bounds.size, position: view.layer?.position ?? .zero,
      parent: view.superview, correction: correction, keyframe: MacScaleSample(value: sample))
  }

  // Rotation hides the sign of a uniform scale. Take it from the active track.
  private static func displayedScale(_ layer: CALayer, sign: CGFloat) -> CGFloat {
    let matrix = layer.affineTransform()
    let scale = hypot(matrix.a, matrix.b)
    return macScaleKeyframes ? copysign(scale, sign) : scale
  }

  private static let scaleKeys = [
    "exact.transform.scale.x", "exact.transform.scale.y", "exact.position.x", "exact.position.y",
  ]
  private static let layoutKeys: Set<String> = [
    "exact.layout.position.x", "exact.layout.position.y",
    "exact.layout.bounds.size.width", "exact.layout.bounds.size.height",
  ]
  private static let allResetKeys = layoutKeys.union(scaleKeys).union([
    "exact.transform.translation.x", "exact.transform.translation.y", "exact.opacity",
  ])

  // The old correction is expressed in the old box. Settle both channels
  // together before placing the new bounds. Other property clocks continue.
  static func settleScale(_ view: NSView) {
    // A held scale can leave only the pivot displacement running.
    guard let layer = view.layer,
      macScaleKeyframes
        ? layer.animationKeys()?.contains(where: scaleKeys.contains) == true
        : layer.animation(forKey: "exact.transform.scale.x") != nil
    else { return }
    for key in scaleKeys { layer.removeAnimation(forKey: key) }
  }

  static func clearLayout(_ layer: CALayer?) {
    guard MacLayoutViewport.enabled, let layer, let keys = layer.animationKeys() else { return }
    for key in keys where layoutKeys.contains(key) { layer.removeAnimation(forKey: key) }
  }

  static func reset(_ view: NSView) {
    guard let layer = view.layer, let keys = layer.animationKeys() else { return }
    for key in keys where allResetKeys.contains(key) { layer.removeAnimation(forKey: key) }
  }

  func apply(_ host: SessionView, _ snapshot: Snapshot) {
    guard !prior.isEmpty else { return }
    let reduced = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    let time = CACurrentMediaTime()
    for (id, old) in prior {
      let view = old.view
      // Outer shadows are siblings. Reuse the box's presentation sample and clock.
      func fadeShadows(_ fade: CAAnimation?) {
        for shadow in appOuterShadowCarriers(host, id) {
          if let fade {
            shadow.layer?.add(fade, forKey: "exact.opacity")
          } else {
            shadow.layer?.removeAnimation(forKey: "exact.opacity")
          }
        }
      }
      guard !reduced, host.views[id] === view, let layer = view.layer,
        snapshot.node(id)?.generation == old.generation,
        let row: ExactSceneTransform = snapshot.row(id, .transform),
        row.transitions == old.row.transitions, row.scale > 0, old.row.scale > 0
      else {
        Self.reset(view)
        if old.row.transitions & 2 != 0 { fadeShadows(nil) }
        continue
      }
      let now = layer.convertTime(time, from: nil)
      func update(
        _ key: String, _ from: CGFloat, _ to: CGFloat, _ timing: ExactSceneTransitionTiming,
        relativeTo base: CGFloat? = nil, layout: Bool = false, correction: CGFloat? = nil
      ) {
        let name = (layout ? "exact.layout." : "exact.") + key
        if timing.duration + timing.delay <= 0 {
          layer.removeAnimation(forKey: name)
          if key == "opacity" { fadeShadows(nil) }
          return
        }
        guard from != to else { return }
        var start = from
        if layer.animation(forKey: name) != nil,
          let live = layer.presentation()?.value(forKeyPath: key) as? NSNumber
        {
          let displayed = CGFloat(live.doubleValue)
          if let correction {
            start = from + correction
          } else {
            start = base.map { from + displayed - $0 } ?? displayed
          }
        }
        let animation = timing.animation(key, from: start, to: to, now: now)
        animation.isAdditive = base != nil
        layer.add(animation, forKey: name)
        if key == "opacity" { fadeShadows(animation) }
      }
      if row.transitions & 2 != 0 {
        update("opacity", old.opacity, view.alphaValue, row.opacity_timing)
      }
      // Keep the scale correction and authored translation on separate
      // channels. Both add offsets to the new model, so the window or split
      // may move without the presentation fighting its layout.
      let size = view.bounds.size
      let layout = MacLayoutViewport.enabled && row.transitions & 16 != 0
      let timing = row.layout_timing
      let movingBox =
        layout && !viewportChanged && view.superview === old.parent
        && timing.duration + timing.delay > 0
      if layout {
        if !movingBox {
          Self.clearLayout(layer)
        } else {
          // Layout is the box before the authored transform. Moving an
          // ancestor changes neither these local coordinates nor their clock.
          let before = old.row.offset(old.size)
          let after = row.offset(old.size)
          let x = old.position.x - layer.position.x - before.x + after.x
          let y = old.position.y - layer.position.y - before.y + after.y
          update(
            "position.x", x, 0, timing, relativeTo: old.position.x + old.correction.x, layout: true)
          update(
            "position.y", y, 0, timing, relativeTo: old.position.y + old.correction.y, layout: true)
          update("bounds.size.width", old.size.width, size.width, timing, layout: true)
          update("bounds.size.height", old.size.height, size.height, timing, layout: true)
        }
      }
      if row.transitions & 1 != 0, size == old.size {
        let timing = row.scale_timing
        if old.row.scale != row.scale || timing.duration + timing.delay <= 0 {
          var from = CGFloat(old.row.scale)
          var to = CGFloat(row.scale)
          var base: CGFloat?
          let half = row.rotatedHalf(size)
          let pivot = row.transitions & 32 != 0
          var move = CGPoint.zero
          if pivot {
            let before = old.row.offset(size)
            let after = row.offset(size)
            move = CGPoint(x: before.x - after.x, y: before.y - after.y)
          }
          // The keyframe already places its scale and centre. Animate just
          // the difference between that sample and the displayed pose.
          let incoming = macScaleKeyframes ? host.fades.scale(id, at: now, resting: to) : nil
          if old.keyframe.value != nil || incoming != nil, let live = layer.presentation() {
            let target = incoming ?? to
            // The pivot moves the placed centre even when a keyframe holds
            // the scale. Subtract the new keyframe's share of the position.
            if pivot {
              move.x += live.position.x - old.position.x - half.x * (to - target)
              move.y += live.position.y - old.position.y - half.y * (to - target)
            }
            from = Self.displayedScale(live, sign: old.keyframe.value ?? from) - target
            to = 0
            base = 0
            Self.settleScale(view)
          }
          // Core Animation adds to the magnitude of a negative scale.
          let start = macScaleKeyframes && (incoming ?? 0) < 0 ? -from : from
          update("transform.scale.x", start, to, timing, relativeTo: base)
          update("transform.scale.y", start, to, timing, relativeTo: base)
          if !pivot {
            move = CGPoint(x: half.x * (to - from), y: half.y * (to - from))
          }
          update(
            "position.x", move.x, 0, timing, relativeTo: old.position.x,
            correction: layout ? old.correction.x : nil)
          update(
            "position.y", move.y, 0, timing, relativeTo: old.position.y,
            correction: layout ? old.correction.y : nil)
        }
      }
      if row.transitions & 4 != 0 {
        // The box clock already accounts for the new percentage applied
        // to the change in size. Only the percentage itself changes here.
        let reference = movingBox ? old.size : size
        let x =
          CGFloat(old.row.tx - row.tx) + CGFloat(old.row.tx_pct - row.tx_pct) * 0.01
          * reference.width
        let y =
          CGFloat(old.row.ty - row.ty) + CGFloat(old.row.ty_pct - row.ty_pct) * 0.01
          * reference.height
        update("transform.translation.x", x, 0, row.translate_timing, relativeTo: 0)
        update("transform.translation.y", y, 0, row.translate_timing, relativeTo: 0)
      }
    }
  }
}
