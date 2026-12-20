private final class ResizingStrip: ViewportScroll {
  enum Motion: CaseIterable { case idle, returnedToStart, moved, tracking, dragging, decelerating }
  var requestedX: [CGFloat] = []
  var originWrites: Int { requestedX.count }
  override var contentOffset: CGPoint {
    willSet { requestedX.append(newValue.x) }
  }
  var motion = Motion.idle
  override var isTracking: Bool { motion == .tracking || super.isTracking }
  override var isDragging: Bool { motion == .dragging || super.isDragging }
  override var isDecelerating: Bool { motion == .decelerating || super.isDecelerating }
}

extension FoldHostProbeMain {
  static func checkEditorReveal() {
    let port = ViewportScroll(frame: CGRect(x: 0, y: 0, width: 466, height: 374))
    port.contentInsetAdjustmentBehavior = .never
    port.contentInset = UIEdgeInsets(top: 82, left: 0, bottom: 0, right: 84)
    port.contentSize = CGSize(width: 382, height: 800)
    port.contentOffset = CGPoint(x: 0, y: -82)
    let field = CGRect(x: 32, y: 93, width: 402, height: 22)
    port.scrollRectToVisible(field, animated: false)
    check(port.contentOffset.x == 0, "a stale field width shifted a fitting page")
    port.scrollRectToVisible(field.offsetBy(dx: -52, dy: 400), animated: false)
    check(port.contentOffset.x == 0 && port.contentOffset.y > 0, "vertical reveal lost its axis")
    port.contentSize.width = 700
    port.scrollRectToVisible(field, animated: false)
    check(port.contentOffset.x > 0, "a wide document lost horizontal reveal")
  }

  // The phone can show every card in landscape without any side inset.
  static func compactStrip() {
    checkEditorReveal()
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 375, height: 667))
    host.snapshot?.header.revision = 9
    let parent = UIScrollView(frame: host.bounds)
    let strip = ResizingStrip(frame: CGRect(x: 0, y: 0, width: 375, height: 140))
    host.addSubview(parent)
    parent.addSubview(strip)
    strip.contentSize = CGSize(width: 658, height: 140)
    host.views[12] = parent
    host.views[11] = strip
    host.locateScrollInset(12, under: host)
    host.locateScrollInset(11, under: parent)
    host.applyReportedInsets()
    func resize(_ width: CGFloat, _ expected: CGFloat) {
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: width, height: 140))
      host.applyReportedInsets()
      let x = strip.contentOffset.x
      check(x == expected, "compact gallery at width \(width) expected \(expected), got \(x)")
      let writes = strip.originWrites
      host.applyReportedInsets()
      check(strip.originWrites == writes, "idle compact gallery moved")
    }
    for start in [CGFloat(0), 54, 283] {
      strip.contentOffset.x = start
      resize(667, 0)
      resize(648, min(10, start))
      resize(375, start)
    }
    // Without overflow the scene measures the last card without trailing padding.
    for width in [CGFloat(658), 700] {
      strip.contentOffset.x = 54
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: 667, height: 140))
      strip.contentSize.width = 644
      host.applyReportedInsets()
      host.applyReportedInsets()
      strip.contentSize.width = width
      resize(375, width == 658 ? 54 : 0)
    }
    strip.contentSize.width = 658
    strip.contentOffset.x = 54
    resize(648, 10)
    strip.contentOffset.x = 4
    resize(667, 0)
    resize(375, 4)
    strip.contentOffset.x = 283
    resize(350, 308)
    resize(375, 283)

    // One display pixel is enough to leave the end or replace a clamped offset.
    let pixel = 1 / strip.traitCollection.displayScale
    let inside = 283 - pixel
    strip.contentOffset.x = inside
    resize(667, 0)
    resize(350, inside)
    resize(375, inside)
    for report in [false, true] {
      strip.contentOffset.x = 54
      resize(648, 10)
      strip.contentOffset.x = 10 - pixel
      if report { host.applyReportedInsets() }
      resize(667, 0)
      resize(375, 10 - pixel)
    }
  }
}
