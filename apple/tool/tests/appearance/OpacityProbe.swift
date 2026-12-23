func syncBoxShadowTransformHook(_: SessionView, _: UInt32, _: CATransform3D) {}
func reapplyMotionTransformsHook(_: SessionView, _: SceneRevision) {}
@MainActor func makePolicyPan(_: UInt32, in: SessionView, node: UInt32) -> ScrollPolicyPan {
  ScrollPolicyPan(target: nil, action: nil)
}
extension Snapshot {
  func tier(_ node: ExactSceneNode) -> SceneTier {
    node.tier { $0 == .transform && transform?.node == node.node }
  }
  func inert(_ id: UInt32) -> Bool { false }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { true }
}
extension SessionView {
  func reorderPaintLayer(_ id: UInt32) -> CALayer? { independentPaint(id) }
  func isNonInteractiveTextView(_ view: UIView) -> Bool { false }
}
func nativeSearchField(_ view: UIView?) -> Bool { false }
func applyTextAreaGate(_: SessionView, _: UIView, enabled: Bool, node: ExactSceneNode) {}

@main @MainActor
struct OpacityProbe {
  static func checkBacking(_ check: (Bool, String) -> Void) {
    let frame = CGRect(x: 0, y: 0, width: 160, height: 40)
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 160, height: 140))
    host.overrideUserInterfaceStyle = .light
    host.backgroundColor = .white
    let scene = host.snapshot!
    let box = SceneControl(frame: frame)
    host.views[1] = box
    host.addSubview(box)
    let child = UIView(frame: box.bounds.insetBy(dx: 30, dy: 10))
    child.backgroundColor = .white
    box.addSubview(child)
    var node = ExactSceneNode()
    node.node = 1
    scene.childIDs[1] = [2]
    node.width = 160
    node.height = 40
    scene.nodes[1] = node
    var paint = ExactScenePaint()
    paint.node = 1
    paint.background_light = 0x0000_ffff
    paint.background_dark = paint.background_light
    var clip = ExactSceneClipRect()
    clip.width = 160
    clip.height = 40
    func update(_ alpha: Float? = nil) {
      scene.paints[1] = paint
      scene.effects[1] = alpha.map {
        ExactSceneEffect(node: 1, opacity: $0, interactive: 1, disabled_styled: 0)
      }
      host.style(1)
      host.applyNativeAppearance(1)
    }
    func red(_ x: Int, _ y: Int) -> UInt8 {
      let ctx = CGContext(
        data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      ctx.translateBy(x: CGFloat(-x), y: CGFloat(-y))
      host.layer.render(in: ctx)
      return ctx.data!.load(as: UInt8.self)
    }
    update()
    let fill = host.layers[1]!
    check(fill.superlayer === host.layer, "unfaded row lost its independent background")
    // Offscreen rendering samples model values. Apply the held additive offsets at that instant.
    let preview = ReorderPreview()
    preview.updateRows(host, nil, [1: 44])
    for layer in preview.displaced {
      let hold = layer.animation(forKey: "exact.reorder") as! CABasicAnimation
      layer.position.y += hold.toValue as! CGFloat
    }
    check(red(10, 64) == 0 && red(10, 108) == 255, "44-point reorder moved the fill twice")
    for layer in preview.displaced {
      layer.position.y -= 44
    }
    preview.updateRows(host, nil, [:])
    box.dimsLink = true
    box.isHighlighted = true
    let hold = box.layer.animation(forKey: "exact.link") as! CABasicAnimation
    box.layer.opacity += hold.fromValue as! Float
    let held = red(10, 20)
    check(held == 0 && red(80, 20) < 255, "default link hold faded the fill to \(held)")
    box.cancelTracking(with: nil)
    box.dimsLink = false
    paint.top_left_x = 20
    paint.top_left_y = 20
    paint.bottom_right_x = 4
    paint.bottom_right_y = 4
    update(1)
    let edge = red(1, 12)
    scene.clips[1] = clip
    update(1)
    check(
      edge > 0 && edge < 255 && edge == red(1, 12),
      "clip changed edge from \(edge) to \(red(1, 12))")
    scene.clips[1] = nil
    paint.top_left_x = 0
    paint.top_left_y = 0
    paint.bottom_right_x = 0
    paint.bottom_right_y = 0
    paint.top = 4
    update(0.5)
    host.style(1)
    applyFitSheetGround(host, frame, host.independentPaint(1) ?? box.layer)
    check(
      host.backgroundColor == .systemBackground,
      "translucent sheet extended its fill into the safe area")
    check(red(15, 20) == 127 && red(15, 80) == 255, "sheet fill covered its bottom band")
    host.backgroundColor = .white

    scene.clips[1] = clip
    for curve: UInt32 in [3, 5] {
      var row = ExactSceneTransform()
      row.node = 1
      row.scale = 1
      row.transitions = 66
      row.opacity_timing.duration = 4
      row.opacity_timing.curve = curve
      row.opacity_timing.mass = 1
      row.opacity_timing.stiffness = 100
      row.opacity_timing.damping = 10
      row.background_timing = row.opacity_timing
      scene.transform = row
      let presenter = TransformHost.ensure(on: host)
      paint.top = 0
      paint.background_light = 0x0000_ffff
      update(1)
      presenter.sync(1, on: host)
      presenter.finish(in: host)
      paint.background_light = 0x00ff_00ff
      update(0.5)
      presenter.finish(in: host)
      let fade = (fill.superlayer === box.layer ? box.layer : fill).animation(
        forKey: "exact.opacity")
      let color = fill.animation(forKey: "exact.backgroundColor")
      check(fade != nil && color != nil, "missing transition before clip change")
      let track = CAKeyframeAnimation(keyPath: "transform.translation.y")
      track.values = [0, 8]
      track.duration = 4
      track.beginTime = CACurrentMediaTime()
      let tracks = ["transform.translation.y", "opacity"].map { "exact.keyframe.0." + $0 }
      for (i, key) in tracks.enumerated() {
        if i == 1 {
          track.keyPath = "opacity"
          track.values = [0, 1]
        }
        box.layer.add(track, forKey: key)
        if fill.superlayer !== box.layer { fill.add(track, forKey: key) }
      }
      paint.top = 4
      update(0.5)
      presenter.finish(in: host)
      check(
        fill.animation(forKey: "exact.opacity")?.beginTime == fade?.beginTime,
        "curve \(curve) lost the fade at border 4")
      for key in tracks {
        check(
          fill.animation(forKey: key)?.beginTime == track.beginTime,
          "curve \(curve) lost \(key) at border 4")
      }
      paint.top = 0
      update(0.5)
      presenter.finish(in: host)
      check(
        fill.animation(forKey: "exact.backgroundColor")?.beginTime == color?.beginTime,
        "curve \(curve) lost the fill clock at border 0")
      for key in tracks {
        if fill.superlayer === box.layer {
          check(fill.animation(forKey: key) == nil, "nested fill played \(key) twice")
        }
        box.layer.removeAnimation(forKey: key)
        fill.removeAnimation(forKey: key)
      }
      host.retireTransform(1)
    }
  }

  private struct Block: SceneRevision {
    let position: UnsafePointer<ExactScenePosition>
    func rows(_ array: SceneArray, _ count: inout Int) -> UnsafeRawPointer? {
      guard array == .positions else { return nil }
      count = 1
      return UnsafeRawPointer(position)
    }
  }

  static func checkPositions(_ check: (Bool, String) -> Void) {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 240, height: 100))
    let frame = CGRect(x: 10, y: 10, width: 20, height: 20)
    let box = SceneBox(frame: frame)
    host.views[1] = box
    host.addSubview(box)
    let layer = box.layer
    let center = layer.position
    let mask = UInt64(1) << UInt64(SceneTable.transform.rawValue)
    var node = ExactSceneNode()
    node.node = 1
    node.kind = SceneKind.box.rawValue
    host.snapshot!.nodes[1] = node
    func move(_ dx: Float, whole: Bool = false, remount: Bool = false, id: UInt32 = 1) {
      var row = ExactSceneTransform()
      row.node = id
      row.tx = dx
      row.scale = 1
      host.snapshot!.transform = dx == 0 ? nil : row
      var p = ExactScenePosition()
      p.node = id
      p.tx = dx
      withUnsafePointer(to: &p) {
        let block = Block(position: $0)
        let moved = host.tryApplyTransformOnly(block, tables: mask, whole: whole)
        check(moved == !(whole || remount), "wrong short path at offset \(dx)")
        if remount {
          check(block.raising == [id], "remount missed position at offset \(dx)")
          check(layer.position == center, "remount moved the layout center")
          host.applyTransformDelta(block)
        }
      }
    }
    move(20)
    move(0, remount: true)
    check(box.frame == frame, "return to identity kept an offset")
    host.views[1] = nil
    move(20, remount: true)
    host.views[1] = box
    node.flags = SceneFlag.focusable
    host.snapshot!.nodes[1] = node
    move(20)
    move(0)
    check(box.frame == frame && host.views[1] === box, "zero moved a retained view")
    check(TransformHost.attached(to: host)?.release(1) == false, "zero kept an active transform")
    layer.transform = CATransform3DMakeTranslation(2, 0, 0)
    move(40)
    move(60)
    check(box.frame == frame.offsetBy(dx: 60, dy: 0), "offset compounded")
    check(layer.position == center && layer.transform.m41 == 60, "move changed the center")
    check(box.convert(box.bounds, to: host) == box.frame, "converted frame missed the move")
    check(host.hitTest(CGPoint(x: 80, y: 20), with: nil) === box, "hit test missed the move")
    move(60, whole: true)
    check(layer.position == center && layer.transform.m41 == 60, "layout lost the model")
    move(30)
    host.resetRecycledTransformView(1, box)
    check(box.frame == frame, "reuse kept the offset")
    move(30)
    box.center.y = 40
    move(50)
    check(box.frame == frame.offsetBy(dx: 50, dy: 20), "vertical pin doubled the horizontal offset")
    box.center.y = center.y

    let animation = CABasicAnimation(keyPath: "position.x")
    animation.fromValue = center.x
    animation.toValue = center.x + 30
    animation.duration = 10
    layer.add(animation, forKey: "position")
    move(20)
    check(layer.animation(forKey: "position") != nil, "move removed an external animation")
    layer.removeAnimation(forKey: "position")
    check(box.frame == frame.offsetBy(dx: 20, dy: 0), "cancellation lost the model transform")
    move(10)
    check(box.frame == frame.offsetBy(dx: 10, dy: 0), "move after cancellation used a stale offset")
    host.detachTransformHost()
    check(box.frame == frame, "detach kept the offset")

    host.views[1] = nil
    host.views[UInt32.max] = box
    move(25, id: .max)
    check(box.frame == frame.offsetBy(dx: 25, dy: 0), "sparse node did not move")
    host.detachTransformHost()
    check(box.frame == frame, "detach missed a sparse node")
  }

  static func main() {
    var failures: [String] = []
    checkPositions { if !$0 { failures.append($1) } }
    checkBacking { if !$0 { failures.append($1) } }
    precondition(failures.isEmpty, failures.joined(separator: ", "))
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 96, height: 24))
    host.backgroundColor = .white
    let scene = host.snapshot!
    let boxes: [UIView] = [SceneBox(), SceneBox(), SceneControl()]
    for (index, box) in boxes.enumerated() {
      let id = UInt32(index + 1)
      var node = ExactSceneNode()
      node.node = id
      scene.childIDs[id] = [id + 3]
      node.x = Float(index * 32)
      node.width = 32
      node.height = 24
      scene.nodes[id] = node
      var paint = ExactScenePaint()
      paint.node = id
      paint.background_light = 0x0000_00ff
      paint.background_dark = paint.background_light
      if index == 1 {
        paint.top_left_x = 8
        paint.top_left_y = 8
        paint.bottom_right_x = 2
        paint.bottom_right_y = 2
      }
      scene.paints[id] = paint
      box.frame = node.frame
      host.views[id] = box
      host.addSubview(box)
      let child = UIView(frame: box.bounds.insetBy(dx: 10, dy: 6))
      child.backgroundColor = .white
      box.addSubview(child)
      host.style(id)
    }

    for alpha: Float in [0.5, 1, 0.25] {
      for id in host.views.keys {
        if alpha == 0.25 {
          var clip = ExactSceneClipRect()
          clip.width = 32
          clip.height = 24
          scene.clips[id] = clip
        }
        var effect = ExactSceneEffect()
        effect.opacity = alpha
        scene.effects[id] = effect
        host.style(id)
        host.applyNativeAppearance(id)
      }
      let context = CGContext(
        data: nil, width: 96, height: 24, bitsPerComponent: 8, bytesPerRow: 96,
        space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
      host.layer.render(in: context)
      let row = context.data!.assumingMemoryBound(to: UInt8.self) + 12 * 96
      let fills = boxes.indices.map { row[32 * $0 + 4] }
      let ink = boxes.indices.map { row[32 * $0 + 16] }
      precondition(fills.allSatisfy { abs(Float($0) - 255 * (1 - alpha)) <= 1 }, "fills \(fills)")
      precondition(ink == [255, 255, 255], "white children at \(alpha) opacity: \(ink)")
    }
  }
}
