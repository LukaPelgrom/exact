import QuartzCore

// Measurements and samples use the same point space as the native pointer.
@MainActor
extension GestureSessionHost {
  struct Grip: Equatable {
    let list: UInt32
    let generation: UInt32
    let owner: UInt32
    let key: String
    weak var view: AnyObject?

    static func == (a: Grip, b: Grip) -> Bool {
      a.list == b.list && a.generation == b.generation && a.owner == b.owner
        && a.view === b.view && a.key.utf8.elementsEqual(b.key.utf8)
    }
  }

  struct Mounted {
    let host: SessionView
    var handles: [(UInt32, Bool)] = []
    var enabled: [UInt32: Grip] = [:]
    var lists: Set<UInt32> = []
  }

  func syncReorder(_ host: SessionView, _ scene: Snapshot, _ now: Double, groups: Bool = true)
    -> (Mounted, Bool)
  {
    var mounted = Mounted(host: host)
    let live = withUnsafeMutablePointer(to: &mounted) { ptr in
      exact_gesture_reorder_sync_snapshot(
        raw, scene.raw, exact_snapshot_visit_reorders, now, ptr,
        { ctx, id, out in
          guard let ctx, let out else { return false }
          let p = ctx.assumingMemoryBound(to: Mounted.self)
          return MainActor.assumeIsolated {
            guard p.pointee.host.views[id] != nil else { return false }
            p.pointee.lists.insert(id)
            return p.pointee.host.measureReorder(id, out)
          }
        },
        { ctx, id, disabled in
          ctx?.assumingMemoryBound(to: Mounted.self).pointee.handles.append((id, disabled))
        })
    }
    let table = SceneTable.reorder.rawValue
    if !groups {
      for id in mounted.lists {
        var count = 0
        _ = exact_snapshot_side_text(scene.raw, table, UInt64(id), &count)
        if let list: ExactSceneReorder = scene.row(id, .reorder), list.id_len != count {
          mounted.lists.remove(id)
        }
      }
    }
    for (id, disabled) in mounted.handles where !disabled && !scene.inert(id) {
      guard let node = scene.node(id), node.flags & SceneFlag.disabled == 0,
        let grip: ExactSceneReorder = scene.row(id, .reorder),
        mounted.lists.contains(grip.parent_list),
        let generation = scene.node(grip.parent_list)?.generation, let view = host.views[id]
      else { continue }
      let key = stringBytes {
        exact_snapshot_side_text(scene.raw, table, UInt64(grip.row_node), $0)
      }
      mounted.enabled[id] = Grip(
        list: grip.parent_list, generation: generation, owner: node.generation, key: key, view: view
      )
    }
    return (mounted, live)
  }

  @discardableResult
  func refreshReorder(now: Double, inputHandle: UInt64 = .max) -> Bool {
    guard let raw, let host = sessionView else { return false }
    let valid = exact_gesture_reorder_refresh(
      raw, now, inputHandle, Unmanaged.passUnretained(host).toOpaque()
    ) { ctx, id, out in
      guard let ctx, let out else { return false }
      let host = Unmanaged<SessionView>.fromOpaque(ctx).takeUnretainedValue()
      return MainActor.assumeIsolated { host.measureReorder(id, out) }
    }
    if !valid { lostGrip() }
    return valid
  }

  func feedReorder(
    _ handle: UInt64, _ phase: UInt32, _ p: CGPoint, _ now: Double, pointer: UInt32 = 1
  ) -> UInt32 {
    guard let host = sessionView, refreshReorder(now: now, inputHandle: phase == 0 ? handle : .max)
    else { return 0 }
    var hit = handle
    defer { drainHaptics() }
    return exact_gesture_reorder_step_pointer(
      raw, pointer, phase, p.x, p.y, now, &hit, phase == 0 ? 1 : 0,
      Unmanaged.passUnretained(host).toOpaque()
    ) { ctx, id, out in
      guard let ctx, let out else { return false }
      let host = Unmanaged<SessionView>.fromOpaque(ctx).takeUnretainedValue()
      return MainActor.assumeIsolated { host.measureReorderRow(id, out) }
    }
  }

  func moveGrip(_ id: UInt32, _ kind: UInt32, _ target: UInt64 = 0) -> Bool {
    let now = CACurrentMediaTime()
    return refreshReorder(now: now, inputHandle: UInt64(id))
      && exact_gesture_reorder_step_action(raw, UInt64(id), kind, target, now)
  }

  func reorderActions<Action>(
    _ handle: UInt64, make: (String, UInt32, UInt64, String) -> Action
  ) -> [Action]? {
    var targets: [(UInt64, String)] = []
    let bits = withUnsafeMutablePointer(to: &targets) { ptr in
      exact_gesture_reorder_available_actions(raw, handle, ptr) { ctx, lid, bytes, len in
        let name = String(decoding: UnsafeBufferPointer(start: bytes, count: len), as: UTF8.self)
        ctx?.assumingMemoryBound(to: [(UInt64, String)].self).pointee.append((lid, name))
      }
    }
    var items: [Action] = []
    if bits & 1 != 0 { items.append(make("Move up", 0, 0, "Moved up")) }
    if bits & 2 != 0 { items.append(make("Move down", 1, 0, "Moved down")) }
    for (lid, id) in targets { items.append(make("Move to \(id)", 2, lid, "Moved to \(id)")) }
    return items.isEmpty ? nil : items
  }

  @discardableResult
  func applyReorderVisuals(now: Double, frameDelta: Double = 0) -> Bool {
    guard let raw, let sv = sessionView else { return false }
    var (list, axis, speed) = (UInt64(0), UInt32(0), 0.0)
    let moving = exact_gesture_reorder_autoscroll(raw, &list, &axis, &speed) && abs(speed) > 0.5
    let next = moving ? UInt32(list) : nil
    if next != nil || preview.scrolling != nil {
      scrollReorder(sv, next, speed * frameDelta, now)
      preview.scrolling = next
    }
    var nodes = [UInt64](repeating: 0, count: 4)
    var v = [Double](repeating: 0, count: 9)
    let lifted = exact_gesture_reorder_lifted(raw, now, &nodes, &v)
    let previous = CATransaction.disableActions()
    CATransaction.setDisableActions(true)
    defer { CATransaction.setDisableActions(previous) }
    if lifted {
      let rect = CGRect(x: v[0], y: v[1], width: v[2], height: v[3])
      if preview.overlay == nil || preview.row != nodes[0] {
        preview.clear()
        if let layer = reorderImage(UInt32(nodes[0]), rect.size, in: sv) {
          layer.zPosition = 10_000
          layer.bounds = CGRect(origin: .zero, size: rect.size)
          layer.position = CGPoint(x: rect.midX, y: rect.midY)
          layer.shadowOffset = CGSize(width: 0, height: 6)
          layer.shadowPath = CGPath(rect: layer.bounds, transform: nil)
          sv.reorderRoot?.addSublayer(layer)
          preview.overlay = layer
          preview.row = nodes[0]
        }
      }
      if let layer = preview.overlay {
        layer.setAffineTransform(
          CGAffineTransform(translationX: v[4], y: v[5]).scaledBy(x: v[6], y: v[6]))
        layer.opacity = Float(min(1, max(0, v[8])))
        layer.shadowOpacity = Float(0.22 * v[7])
        layer.shadowRadius = 12 * v[7]
      }
    } else {
      preview.clear()
    }
    var offsets: [UInt32: Double] = [:]
    let active = withUnsafeMutablePointer(to: &offsets) { ptr in
      exact_gesture_reorder_sibling_offsets(raw, now, ptr) { ctx, row, dy in
        ctx?.assumingMemoryBound(to: [UInt32: Double].self).pointee[UInt32(row)] = dy
      }
    }
    let hidden = lifted && nodes[2] != 0 && preview.overlay != nil ? UInt32(nodes[2]) : nil
    preview.updateRows(sv, hidden, offsets)
    return lifted || moving || (active && !offsets.isEmpty)
  }
}

@MainActor final class ReorderPreview {
  var overlay: CALayer?
  var row: UInt64 = 0
  var scrolling: UInt32?
  var last = 0.0
  var displaced: Set<CALayer> = []

  func clear() {
    overlay?.removeFromSuperlayer()
    overlay = nil
  }

  func updateRows(_ host: SessionView, _ hidden: UInt32?, _ offsets: [UInt32: Double]) {
    let key = "exact.reorder"
    var next: Set<CALayer> = []
    func apply(_ id: UInt32, offset: CGFloat?) {
      let path = offset == nil ? "opacity" : "position.y"
      for case let layer? in [host.views[id]?.layer, host.reorderPaintLayer(id)] {
        next.insert(layer)
        if let old = layer.animation(forKey: key) as? CABasicAnimation, old.keyPath == path,
          old.toValue as? CGFloat == (offset ?? 0)
        {
          continue
        }
        let effect = CABasicAnimation(keyPath: path)
        effect.isAdditive = offset != nil
        effect.fromValue = offset ?? 0
        effect.toValue = effect.fromValue
        effect.duration = 1
        effect.speed = 0
        effect.isRemovedOnCompletion = false
        effect.fillMode = .both
        layer.add(effect, forKey: key)
      }
    }
    if let hidden { apply(hidden, offset: nil) }
    for (id, offset) in offsets where abs(offset) > 0.01 { apply(id, offset: offset) }
    for layer in displaced where !next.contains(layer) { layer.removeAnimation(forKey: key) }
    displaced = next
  }

  func cancel(_ session: GestureSessionHost) {
    exact_gesture_reorder_cancel(session.raw, CACurrentMediaTime())
    last = 0
    clear()
    guard let host = session.sessionView else { return }
    updateRows(host, nil, [:])
    if scrolling != nil { session.scrollReorder(host, nil, 0, 0) }
    scrolling = nil
  }

  func start(_ host: GestureSessionHost, _ now: Double) -> Bool {
    guard host.applyReorderVisuals(now: now), last == 0 else { return false }
    last = now
    return true
  }

  func tick(_ host: GestureSessionHost, _ now: Double) -> Bool {
    guard last != 0 else { return false }
    if overlay != nil {
      host.refreshReorder(now: now)
      guard last != 0 else { return false }
      host.drainHaptics()
    }
    let active = host.applyReorderVisuals(now: now, frameDelta: min(0.032, max(0, now - last)))
    last = active ? now : 0
    return active
  }
}
