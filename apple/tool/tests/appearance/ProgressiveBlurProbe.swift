extension Snapshot {
  func subtree(_ roots: [UInt32]) -> [UInt32] { roots }
}

extension SessionView {
  func mount(
    _ id: UInt32, ordering: Bool, tail: Bool, framing: Bool,
    lastView: inout [ObjectIdentifier: UIView], lastLayer: inout [ObjectIdentifier: CALayer]
  ) {}
}

func refreshGradient(_ view: UIView) {}

@MainActor func progressiveBlurHook(_ view: UIVisualEffectView, _ radius: Float?) {
  ProgressiveBlur.set(view, radius)
}
@MainActor func layoutProgressiveBlurHook(_ view: UIVisualEffectView) {
  ProgressiveBlur.layout(view)
}

/// Counts how often the box looks at what is behind it. `shown` stands in for the place an
/// animation gives it, which only a render server reports.
final class CountingLayer: CALayer {
  nonisolated(unsafe) var drawn = 0
  nonisolated(unsafe) var shown: CountingLayer?
  override func animationKeys() -> [String]? { shown == nil ? nil : ["position"] }
  override func presentation() -> Self? { shown.map { unsafeDowncast($0, to: Self.self) } }
  override func render(in context: CGContext) {
    drawn += 1
    super.render(in: context)
  }
}

/// Black and white columns under a box that fades its blur out downward, with a red square in it.
@main @MainActor
struct ProgressiveBlurProbe {
  static let (width, height, box) = (120, 100, 80)
  /// Stands in for the system's Reduce Transparency setting.
  final class Setting { var reduced = false }
  static let system = Setting()

  static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: width, height: height))
    let scroll = SceneScroll(frame: host.bounds)
    host.addSubview(scroll)
    for x in stride(from: 0, to: width * 2, by: 8) {
      let column = UIView(frame: CGRect(x: x, y: 0, width: 8, height: height))
      column.backgroundColor = x % 16 == 0 ? .black : .white
      scroll.addSubview(column)
    }

    func blur(_ id: UInt32, _ frame: CGRect) -> SceneBox {
      let view = SceneBox(frame: frame)
      view.tag = Int(id)
      host.addSubview(view)
      host.views[id] = view
      var node = ExactSceneNode()
      node.node = id
      host.snapshot!.nodes[id] = node
      var material = ExactSceneMaterial()
      material.node = id
      material.material = 37
      material.blur_radius = 8
      host.snapshot!.materials[id] = material
      host.syncMaterialFace(id)
      return view
    }
    let header = blur(2, CGRect(x: 0, y: 0, width: width, height: box))
    let label = UIView(frame: CGRect(x: 48, y: 4, width: 24, height: 24))
    label.backgroundColor = .red
    host.materialMountTarget(for: header).addSubview(label)

    func draw() -> (Int, Int) -> SIMD3<Int> {
      let context = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      context.translateBy(x: 0, y: CGFloat(height))
      context.scaleBy(x: 1, y: -1)
      host.layoutIfNeeded()
      host.layer.render(in: context)
      return { x, y in
        let at = context.data!.assumingMemoryBound(to: UInt8.self) + (y * width + x) * 4
        return SIMD3(Int(at[0]), Int(at[1]), Int(at[2]))
      }
    }
    func contrast(_ pixel: (Int, Int) -> SIMD3<Int>, _ y: Int) -> Int {
      let row = (16..<40).map { pixel($0, y).y }
      return row.max()! - row.min()!
    }
    func check(_ condition: Bool, _ message: String) {
      if !condition { fatalError(message) }
    }

    var pixel = draw()
    let rows = stride(from: 2, to: box, by: 6).map { contrast(pixel, $0) }
    check(rows[0] < 24, "the top is not blurred: \(rows)")
    check(zip(rows, rows.dropFirst()).allSatisfy { $0 <= $1 + 2 }, "the fade has a step: \(rows)")
    check(contrast(pixel, box - 1) > 240, "the bottom row is not clear")
    check(contrast(pixel, box) == 255, "the blur drew past its box")
    // The radius is a standard deviation, as in CSS `blur()`. It is 2.95 in this row, which leaves
    // 65% of the contrast of stripes 16 points apart.
    let strength = contrast(pixel, 50)
    check((150...182).contains(strength), "the blur is not as strong as its radius: \(strength)")
    check((100...155).contains(pixel(24, 2).y), "the blur is tinted: \(pixel(24, 2))")

    check(pixel(48, 16) == SIMD3(255, 0, 0), "the foreground lost its left edge")
    check(pixel(71, 16) == SIMD3(255, 0, 0), "the foreground lost its right edge")
    for x in [47, 72] {
      let beside = pixel(x, 16)
      check(beside.x == beside.y, "the foreground leaked into its backdrop: \(beside)")
    }

    // The columns move by one: black and white trade places in the same frame. The blur is slight in
    // this row, and still covers what is behind it.
    let before = pixel(4, box - 16).y
    scroll.contentOffset.x = 8
    pixel = draw()
    check(abs(before - pixel(4, box - 16).y) > 150, "the blur kept the frame before the scroll")

    // Drawing a layer lays out what needs it first, which after a scroll can include the box itself.
    func soil(_ view: UIView) {
      view.setNeedsLayout()
      view.subviews.forEach(soil)
    }
    soil(host)
    CFRunLoopRunInMode(.defaultMode, 0.1, false)

    // Other work on the main thread wakes the run loop far more often than a frame is shown.
    let counter = CountingLayer()
    counter.frame = CGRect(x: 24, y: 0, width: 8, height: 8)
    scroll.layer.addSublayer(counter)
    func pass(_ count: Int) {
      for _ in 0..<count { CFRunLoopRunInMode(.defaultMode, 0.001, false) }
    }
    let start = CACurrentMediaTime()
    pass(300)
    let most = Int((CACurrentMediaTime() - start) * 90) + 6
    check(counter.drawn > 0, "the run loop never looked behind the box")
    check(counter.drawn <= most, "\(counter.drawn) looks in the time of \(most)")
    counter.backgroundColor = UIColor.green.cgColor
    counter.bounds.size = CGSize(width: 2 * width, height: 2 * height)
    pass(60)
    let changed = draw()(24, 2)
    check(changed.y > 200 && changed.x < 60, "a change behind the box was missed: \(changed)")
    // Two boxes must not keep each other awake. Each may take its three looks once.
    let second = blur(3, CGRect(x: 24, y: 0, width: 20, height: 12))
    CFRunLoopRunInMode(.defaultMode, 0.2, false)
    counter.drawn = 0
    CFRunLoopRunInMode(.defaultMode, 0.6, false)
    check(counter.drawn <= 6, "\(counter.drawn) looks at rest")
    second.removeFromSuperview()

    // An animation moves the green from the first columns to the last ones, for as long as it runs.
    counter.bounds.size = CGSize(width: 40, height: 40)
    counter.position = CGPoint(x: 20, y: 20)
    let shown = CountingLayer()
    shown.bounds = counter.bounds
    shown.position = CGPoint(x: 100, y: 20)
    counter.shown = shown
    pass(60)
    pixel = draw()
    let (rest, moved) = (pixel(20, 2), pixel(100, 2))
    check(abs(rest.x - rest.y) < 40, "the blur kept the animation's resting place: \(rest)")
    check(moved.y > moved.x + 100, "the blur missed the animated place: \(moved)")
    CFRunLoopRunInMode(.defaultMode, 0.2, false)
    counter.drawn = 0
    CFRunLoopRunInMode(.defaultMode, 1, false)
    check((10...100).contains(counter.drawn), "\(counter.drawn) looks at an animation")
    counter.shown = nil

    // An animation moves a box to the right, away from the green that is behind its resting place.
    let slider = CountingLayer()
    slider.frame = host.bounds
    host.layer.addSublayer(slider)
    let third = blur(4, CGRect(x: 0, y: 0, width: 40, height: 40))
    slider.addSublayer(third.layer)
    let slid = CountingLayer()
    slid.bounds = slider.bounds
    slid.position = CGPoint(x: slider.position.x + 60, y: slider.position.y)
    slider.shown = slid
    host.syncMaterialFace(4)
    third.layoutIfNeeded()
    pass(60)
    let picture = third.subviews[0] as! UIVisualEffectView
    let image = picture.contentView.layer.contents as! CGImage
    var texel = [UInt8](repeating: 0, count: 4)
    CGContext(
      data: &texel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
      space: CGColorSpace(name: CGColorSpace.sRGB)!,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      .draw(image, in: CGRect(x: -20, y: -37, width: 40, height: 40))
    check(abs(Int(texel[0]) - Int(texel[1])) < 40, "the blur stayed where its box rests: \(texel)")
    slider.removeFromSuperlayer()
    counter.removeFromSuperlayer()

    // With Reduce Transparency the box is opaque, as the system's own materials are.
    system.reduced = true
    header.subviews[0].setNeedsLayout()
    pixel = draw()
    let solid = [2, box / 2, box - 1].map { contrast(pixel, $0) }
    check(solid == [0, 0, 0], "Reduce Transparency left the backdrop visible: \(solid)")
    check(pixel(48, 16) == SIMD3(255, 0, 0), "the opaque box covered its foreground")
    func radius(_ value: Float) {
      host.snapshot!.materials[2]?.blur_radius = value
      host.syncMaterialFace(2)
      pixel = draw()
    }
    radius(16)
    check(contrast(pixel, 2) == 0, "a new radius made the opaque box clear")
    radius(8)
    system.reduced = false
    header.subviews[0].setNeedsLayout()
    pixel = draw()
    check(contrast(pixel, 2) < 24, "the blur did not return after Reduce Transparency")
    check(contrast(pixel, box - 1) > 240, "the opaque ground stayed after Reduce Transparency")

    // Glass on a card under the box must not take the card out of the picture.
    guard #available(iOS 26, *) else { return print("PROGRESSIVE_BLUR_PASSED") }
    let card = UIView(frame: CGRect(x: 8, y: 0, width: width, height: height))
    card.backgroundColor = .blue
    let glass = UIGlassEffect(style: .regular)
    glass.tintColor = .green
    let badge = UIVisualEffectView(effect: glass)
    badge.frame = CGRect(x: 72, y: 24, width: 40, height: 40)
    card.addSubview(badge)
    scroll.addSubview(card)
    header.subviews[0].setNeedsLayout()
    pixel = draw()
    let blue = pixel(20, 30)
    check(blue.z > 200 && blue.x < 60, "glass hid the content around it: \(blue)")
    let green = pixel(92, 44)
    check(green.y > 150 && green.z < 120, "the blur lost the glass under it: \(green)")
    card.removeFromSuperview()

    radius(400)
    check(contrast(pixel, box - 1) == 255, "a strong blur reached the bottom row")
    radius(0)
    check(contrast(pixel, 2) == 255, "a zero radius is not clear")
    print("PROGRESSIVE_BLUR_PASSED")
  }
}
