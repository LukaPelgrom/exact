extension Snapshot {
  func subtree(_ roots: [UInt32]) -> [UInt32] { roots }
  func buttonCaption(_ ids: [UInt32]) -> (first: UInt32?, title: String) { (nil, "") }
  func buttonTitleInk(_ caption: UInt32?, button: UInt32) -> ExactSceneTextColour? { nil }
}

extension SessionView {
  func platformFont(_ id: UInt32) -> UIFont { .systemFont(ofSize: 16) }
  func mount(
    _ id: UInt32, ordering: Bool, tail: Bool, framing: Bool,
    lastView: inout [ObjectIdentifier: UIView], lastLayer: inout [ObjectIdentifier: CALayer]
  ) {}
}

func refreshGradient(_ view: UIView) {}

@main @MainActor
struct GlassScrollProbe {
  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 140, height: 80))
    let scene = host.snapshot!
    let outer = SceneScroll(frame: host.bounds)
    host.addSubview(outer)
    let scroll = SceneScroll(frame: CGRect(x: 20, y: 20, width: 100, height: 40))
    scroll.host = host
    scroll.tag = 1
    host.views[1] = scroll
    outer.addSubview(scroll)
    var node = ExactSceneNode()
    node.node = 1
    node.width = 100
    node.height = 40
    scene.nodes[1] = node
    var clip = ExactSceneClipRect()
    clip.width = 100
    clip.height = 40
    scene.clips[1] = clip
    host.style(1)

    let chip = SceneControl(frame: CGRect(x: 0, y: 8, width: 36, height: 24))
    chip.tag = 2
    host.views[2] = chip
    node.node = 2
    node.flags = SceneFlag.pressable
    scene.nodes[2] = node
    var material = ExactSceneMaterial()
    material.node = 2
    material.material = 21
    scene.materials[2] = material
    host.syncMaterialFace(2)
    scroll.addSubview(chip)
    host.syncMaterialFace(2)
    guard #available(iOS 26, *) else {
      precondition(chip.gestureRecognizers?.isEmpty ?? true, "the blur fallback observed presses")
      return
    }
    precondition(scroll.clipsToBounds && scroll.layer.mask == nil, "idle glass enlarged the clip")
    precondition(chip.gestureRecognizers?.count == 1, "reapplying glass duplicated the observer")
    let center = CGPoint(x: 18, y: 12)
    let content = host.materialMountTarget(for: chip)
    guard let target = chip.hitTest(center, with: nil) as? UIControl,
      target.isDescendant(of: content), !target.isAccessibilityElement
    else { fatalError("the touch bypassed interactive glass") }
    var taps = 0
    chip.addAction(UIAction { _ in taps += 1 }, for: .touchUpInside)
    target.sendActions(for: .touchUpInside)
    precondition(taps == 1, "the glass did not deliver one press")
    let child = UIControl(frame: chip.bounds)
    content.addSubview(child)
    precondition(chip.hitTest(center, with: nil) === child, "glass intercepted its child")
    child.removeFromSuperview()

    // Stand in for the animated pixels and a clipped sibling. Both extend beyond the port.
    let ink = SceneControl(frame: CGRect(x: -14, y: -14, width: 128, height: 68))
    ink.backgroundColor = .white
    scroll.addSubview(ink)
    func sample() -> (Int, Int) -> Bool {
      let context = CGContext(
        data: nil, width: 140, height: 80, bitsPerComponent: 8, bytesPerRow: 140,
        space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
      context.translateBy(x: 0, y: host.bounds.height)
      context.scaleBy(x: 1, y: -1)
      host.layer.render(in: context)
      return { x, y in
        context.data!.assumingMemoryBound(to: UInt8.self)[(20 + y) * 140 + 20 + x] > 127
      }
    }
    var visible = sample()
    precondition(visible(5, 20) && !visible(-4, 20), "invalid pixel control")
    func begin(_ view: UIView) -> UIGestureRecognizer {
      guard let press = view.gestureRecognizers?.first else { fatalError("missing glass press") }
      press.touchesBegan([], with: UIEvent())
      return press
    }
    let press = begin(chip)
    host.style(1)
    visible = sample()
    precondition(visible(-7, 20), "clipped the swell")
    precondition(!visible(-9, 20) && !visible(103, 20), "revealed unrelated content")
    precondition(scroll.hitTest(CGPoint(x: -4, y: 20), with: nil) == nil, "expanded hit region")
    precondition(outer.clipsToBounds && outer.layer.mask == nil, "changed the outer scroll")
    let other = SceneControl(frame: CGRect(x: 64, y: 8, width: 36, height: 24))
    other.tag = 3
    scroll.addSubview(other)
    host.views[3] = other
    node.node = 3
    scene.nodes[3] = node
    material.node = 3
    material.material = 22
    scene.materials[3] = material
    host.syncMaterialFace(3)
    _ = begin(other)
    press.reset()
    visible = sample()
    precondition(!visible(-4, 20) && visible(104, 20), "released the wrong chip")
    host.resetRecycledMaterialView(3, other)
    func restored() {
      precondition(scroll.clipsToBounds && scroll.layer.mask == nil, "kept the press mask")
    }
    restored()
    _ = begin(chip)
    scene.nodes[2]?.flags = SceneFlag.disabled
    host.syncMaterialFace(2)
    restored()
    precondition(chip.gestureRecognizers?.isEmpty ?? true, "disabled glass still observes presses")
    precondition(target.superview == nil, "disabled glass kept its touch target")
    scene.nodes[2]?.flags = SceneFlag.pressable
    for (kind, group, interactive): (UInt32, UInt32, UInt32) in [(21, 0, 1), (21, 1, 2), (1, 0, 2)]
    {
      scene.materials[2]?.material = kind
      scene.materials[2]?.group = group
      scene.materials[2]?.interactive = interactive
      host.syncMaterialFace(2)
      precondition(chip.gestureRecognizers?.isEmpty ?? true, "inactive material got room")
    }

    scene.materials[2]?.material = 21
    host.syncMaterialFace(2)
    var paint = ExactScenePaint()
    paint.top_right_x = 18
    paint.top_right_y = 12
    scene.paints[1] = paint
    host.style(1)
    _ = begin(chip)
    visible = sample()
    precondition(visible(-7, 20) && !visible(99, 1), "lost the opposite rounded corner")
    host.retireMaterialView(2, chip)
    precondition(scroll.clipsToBounds && !sample()(-4, 20), "retiring left the mask open")

    scene.paints[1] = nil
    host.style(1)
    scroll.contentSize = CGSize(width: 200, height: 40)
    scroll.contentOffset.x = 5
    chip.frame.origin.x = 5
    host.syncMaterialFace(2)
    let moving = begin(chip)
    precondition(sample()(-7, 20), "ignored the scroll origin")
    precondition(
      scroll.hitTest(CGPoint(x: 1, y: 20), with: nil) == nil, "hit outside scrolled port")
    scroll.contentOffset.x = 10
    restored()
    moving.reset()
    begin(chip).reset()
    restored()
    chip.frame.origin.x = 10
    _ = begin(chip)
    precondition(!scroll.clipsToBounds, "did not reopen at the new edge")
    host.resetRecycledMaterialView(1, scroll)
    restored()
    moving.reset()

    clip.x = 6
    clip.width = 94
    scene.clips[1] = clip
    host.style(1)
    chip.frame.origin.x = 16
    _ = begin(chip)
    visible = sample()
    precondition(visible(2, 20) && !visible(-4, 20), "ignored the inset clip")
    precondition(scroll.hitTest(CGPoint(x: 12, y: 20), with: nil) !== ink, "inset clip took a tap")
    host.detachMaterialHost()
    precondition(!sample()(2, 20) && scroll.clipsToBounds, "retained room after detach")
  }
}
