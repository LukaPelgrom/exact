extension SessionView {
  func clip(_ id: UInt32, _ view: UIView) {}
}
private func notifyScrollRebalanceImages(_ host: SessionView) {}

private final class ResizingStrip: MountedScroll {
  enum Motion: CaseIterable { case idle, returnedToStart, moved, tracking, dragging, decelerating }
  var requestedX: [CGFloat] = []
  var originWrites: Int { requestedX.count }
  override var contentOffset: CGPoint {
    willSet { requestedX.append(newValue.x) }
  }

  func scrollBy(_ dx: Float, _ dy: Float) {
    host!.revealElement([(54, UInt32(tag)), (55, dx.bitPattern), (56, dy.bitPattern)])
  }

  func reveal(_ x: CGFloat, _ y: CGFloat) {
    host!.snapshot!.target = CGPoint(x: x, y: y)
    host!.revealElement([(16, 14)])
    FoldHostProbeMain.check(contentOffset == CGPoint(x: x, y: y), "reveal missed its target")
  }

  @available(iOS 17.4, *)
  func beginReveal(_ x: CGFloat, _ y: CGFloat) {
    host!.snapshot!.target = CGPoint(x: x, y: y)
    host!.revealElement([(32, 14)])
    FoldHostProbeMain.check(isScrollAnimating, "UIKit did not start the reveal")
  }

  // This process has no display link. Supply the bounds change while UIKit
  // owns the animation, then stop it before the next command.
  @available(iOS 17.4, *)
  func finishReveal(_ x: CGFloat, _ y: CGFloat) {
    beginReveal(x, y)
    bounds.origin = CGPoint(x: x, y: y)
    stopScrollingAndZooming()
  }

  func checkReturnToClamp(_ pixel: CGFloat, resize: (CGFloat, CGFloat, CGFloat) -> Void) {
    func roundTrip(_ action: () -> Void) -> CGFloat {
      resize(374, 565, 673)
      contentOffset.y = 69
      resize(280, 564, 597)
      action()
      motion = .idle
      resize(374, 565, 673)
      return contentOffset.y
    }
    let owner = host!
    let window = UIWindow(frame: owner.bounds)
    window.addSubview(owner)
    defer { owner.removeFromSuperview() }
    let limited = roundTrip {
      contentOffset.y += pixel
      scrollBy(0, 2)
      FoldHostProbeMain.check(contentOffset.y == 33, "command left the inspector overscrolled")
    }
    FoldHostProbeMain.check(limited == 69, "settling a bounce replaced the inspector row")
    let command = roundTrip {
      scrollBy(0, -2)
      FoldHostProbeMain.check(contentOffset.y == 31, "relative command missed the inspector")
      scrollBy(0, 2)
      FoldHostProbeMain.check(contentOffset.y == 33, "inspector did not return to the limit")
    }
    FoldHostProbeMain.check(command == 33, "relative command restored the old inspector row")
    let revealed = roundTrip {
      reveal(0, 31)
      reveal(0, 33)
    }
    FoldHostProbeMain.check(revealed == 33, "reveal restored the old inspector row")
    if #available(iOS 17.4, *), !UIAccessibility.isReduceMotionEnabled {
      print("ANIMATED_SCROLL_EXECUTED")
      _ = roundTrip {
        let request = Snapshot()
        request.publish(owner, left: 0, top: 33)
        owner.scrollInsets.beforeWindowChange[11] = .init(self)
        request.publish(owner, left: 0, top: 14, axes: 6)
        let saved = owner.scrollInsets.beforeWindowChange.removeValue(forKey: 11)
        FoldHostProbeMain.check(saved?.offset.y == 14, "window saved the start of a smooth write")
        stopScrollingAndZooming()
      }
      let smooth = roundTrip {
        finishReveal(0, 1)
        finishReveal(0, 33)
      }
      FoldHostProbeMain.check(smooth == 33, "smooth reveal restored the old inspector row")
      let active = roundTrip { beginReveal(0, 1) }
      FoldHostProbeMain.check(
        active == 33 && isScrollAnimating, "resize interrupted the row reveal")
      stopScrollingAndZooming()
    }
    let sideways = roundTrip {
      motion = .dragging
      contentOffset.x = pixel
      contentOffset.x = 0
    }
    FoldHostProbeMain.check(sideways == 69, "horizontal motion replaced the saved row")
    let bounce = roundTrip {
      motion = .dragging
      contentOffset.y += pixel
      contentOffset.y = 33
    }
    FoldHostProbeMain.check(bounce == 69, "edge bounce replaced the saved row")
    let other = roundTrip {
      let detached = ResizingStrip(frame: frame)
      detached.tag = tag
      detached.host = host
      detached.contentSize = contentSize
      detached.motion = .dragging
      detached.contentOffset.y = 14
    }
    FoldHostProbeMain.check(other == 69, "a detached list replaced the saved row")
    for state in [Motion.idle, .tracking, .dragging, .decelerating] {
      let actual = roundTrip {
        motion = state
        contentOffset.y -= pixel
        contentOffset.y = 33
      }
      let expected: CGFloat = state == .dragging || state == .decelerating ? 33 : 69
      FoldHostProbeMain.check(
        actual == expected, "returned to clamp during \(state), got \(actual)")
    }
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

  private static func barOverWideDocument() {
    for growth: CGFloat in [160, 0.125] {
      let list = ResizingStrip(frame: CGRect(x: 0, y: 0, width: 320, height: 400))
      let host = insetHost(list, size: CGSize(width: 640, height: 1000))
      list.contentOffset = CGPoint(x: 320, y: 580)
      let prior = ViewportScrollInsets.Position(list)
      // The inline header leaves before the bar returns. New columns arrive in the same update.
      list.bounds.size.height += 80
      list.contentSize.width += growth
      list.bounds.size.height -= 80
      check(
        list.contentOffset == CGPoint(x: 320, y: 520),
        "expected a vertical clamp, got \(list.contentOffset)")
      list.requestedX.removeAll()
      host.restoreBarReader(list, prior)
      host.restoreBarReader(list, prior)
      check(list.contentOffset.y == 580, "the returning bar lost the row in a wide document")
      check(
        list.requestedX == [320],
        "the returning bar followed new columns: \(list.requestedX)")
    }
  }

  static func appendedCards() {
    barOverWideDocument()
    for growth: CGFloat in [0, 80] {
      for (left, right): (CGFloat, CGFloat) in [(0, 84), (42, 42), (84, 0)] {
        let strip = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 140))
        let host = insetHost(strip, size: CGSize(width: 920, height: 140))
        let native = UIScrollView(frame: host.bounds)
        host.addSubview(native)
        native.contentSize = strip.contentSize
        strip.contentOffset.x = 600
        native.contentOffset = strip.contentOffset
        let saved = ViewportScrollInsets.Position(strip)
        native.contentSize.width += growth
        strip.contentSize.width += left + right + growth
        host.terms.overlap.left = Float(left)
        host.terms.overlap.right = Float(right)
        host.padding = host.terms.overlap
        host.applyReportedInsets([11: saved])
        let expected = native.contentOffset.x + left + (growth == 0 ? right : 0)
        check(
          strip.contentOffset.x == expected,
          "clearance followed appended cards: expected \(expected), got \(strip.contentOffset.x)")
        check(strip.contentInset == .zero, "the cards duplicated the safe area")
        check(strip.horizontalScrollIndicatorInsets.right == right, "last card hid the indicator")
        host.applyReportedInsets()
        check(strip.contentOffset.x == expected, "the repeated sample moved the strip")
      }
    }
  }

  static func standaloneStrip() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 466, height: 200))
    host.snapshot?.header.revision = 9
    let page = SceneContent(frame: host.bounds)
    page.tag = 42
    host.addSubview(page)
    let group = UIView(frame: page.bounds)
    page.addSubview(group)
    let strip = ResizingStrip(frame: CGRect(x: 0, y: 0, width: 382, height: 140))
    strip.tag = 11
    strip.contentSize = CGSize(width: 658, height: 140)
    group.addSubview(strip)
    host.views[11] = strip
    host.locateScrollInset(11, under: group)
    func sample(_ left: CGFloat, _ right: CGFloat) {
      host.applyReportedInsets()
      let inset = strip.adjustedContentInset
      check(
        strip.frame.minX == 0 && strip.frame.width == page.bounds.width,
        "standalone rail clipped to its content root")
      check(inset.left == left && inset.right == right, "standalone rail paid the wrong edge")
    }
    page.extraRight = 84
    sample(0, 84)
    // The page can narrow while the strip still has its old layout width.
    // The old right inset survives one more report on the overhanging rail.
    strip.contentSize.width = 2460
    for move in [CGFloat(0), 1] {
      strip.contentOffset.x = 2078
      page.frame.size.width = 951
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: 867, height: 140))
      sample(0, 84)
      check(strip.contentOffset.x == 1593, "opening lost the last card")
      page.frame.size.width = 466
      host.terms.overlap.right = 84
      host.applyReportedInsets()
      check(strip.contentOffset.x == 1677, "missing intermediate end")
      strip.contentOffset.x -= move
      host.applyReportedInsets()
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: 382, height: 140))
      host.terms.overlap.right = 0
      sample(0, 84)
      check(
        strip.contentOffset.x == (move == 0 ? 2078 : 1676),
        "closing lost the trailing reader: \(strip.contentOffset.x)")
    }
    // With no side bar, this can still be the only scroller on the page.
    page.extraRight = 0
    page.frame.size.width = 382
    sample(0, 0)
    strip.contentOffset.x = 2078
    for width in [CGFloat(867), 382] {
      page.frame.size.width = width
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: width, height: 140))
      sample(0, 0)
      check(strip.contentOffset.x == 2460 - width, "single rail lost the end without a bar")
    }
    page.frame.size.width = 466
    page.extraRight = 84
    sample(0, 84)
    strip.contentOffset.x = 120
    page.extraRight = 0
    page.extraLeft = 84
    strip.frame = strip.stripFrame(CGRect(x: 84, y: 0, width: 382, height: 140))
    sample(84, 0)
    check(strip.contentOffset.x == 36, "changing sides moved the reader")
    group.clipsToBounds = true
    host.applyReportedInsets()
    check(strip.frame.minX == 84 && strip.frame.width == 382, "rail escaped a clip")
    group.clipsToBounds = false
    strip.frame.size.width -= 1
    host.applyReportedInsets()
    check(strip.frame.width == 381, "a narrower rail reached the page edge")
  }

  // The phone can show every card in landscape without any side inset.
  static func compactStrip() {
    standaloneStrip()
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
    strip.host = host
    strip.tag = 11
    host.locateScrollInset(12, under: host)
    host.locateScrollInset(11, under: parent)
    host.applyReportedInsets()
    func resize(_ width: CGFloat, _ expected: CGFloat, measured: CGFloat? = nil) {
      strip.frame = strip.stripFrame(CGRect(x: 0, y: 0, width: width, height: 140))
      if let measured { strip.contentSize.width = measured }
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
      resize(667, 0, measured: 644)
      strip.contentSize.width = width
      resize(375, width == 658 ? 54 : 0)
    }
    strip.contentSize.width = 658
    // The sidebar can arrive after the window has room for every card.
    for trailing in [false, true] {
      strip.contentOffset.x = 190
      resize(382, 190)
      resize(867, 0, measured: 644)
      strip.contentSize.width = 658
      strip.chooseEnd = trailing
      resize(547, 111)
      strip.chooseEnd = nil
      resize(382, 190)
      resize(375, 190)
    }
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
    // Move one pixel from the end saved by the preceding resize.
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

    strip.contentOffset.x = 54
    resize(648, 10)
    strip.motion = .dragging
    strip.contentOffset.x += pixel
    host.applyReportedInsets()
    check(strip.contentOffset.x == 10 + pixel, "inset report interrupted an elastic drag")
    strip.contentOffset.x = 10
    strip.motion = .idle
    resize(375, 54)
    let window = UIWindow(frame: host.bounds)
    window.addSubview(host)
    defer { host.removeFromSuperview() }
    strip.contentOffset.x = 54
    resize(648, 10)
    strip.contentOffset.x += pixel
    strip.scrollBy(2, 0)
    check(strip.contentOffset.x == 10, "command left the strip overscrolled")
    resize(375, 54)
    resize(648, 10)
    strip.scrollBy(-2, 0)
    check(strip.contentOffset.x == 8, "relative command missed the strip")
    strip.scrollBy(2, 0)
    check(strip.contentOffset.x == 10, "strip did not return to the limit")
    resize(375, 283)
    if #available(iOS 17.4, *), !UIAccessibility.isReduceMotionEnabled {
      strip.contentOffset.x = 190
      resize(547, 111)
      strip.beginReveal(20, 0)
      strip.stopScrollingAndZooming()
      resize(375, 190)
      resize(547, 111)
      strip.finishReveal(20, 0)
      strip.finishReveal(111, 0)
      resize(375, 283)
      strip.contentOffset.x = 190
      resize(547, 111)
      strip.beginReveal(20, 0)
      resize(375, 111)
      check(strip.isScrollAnimating, "resize interrupted the card reveal")
      strip.stopScrollingAndZooming()
    }
    strip.contentOffset.x = 54
    resize(648, 10)
    strip.contentOffset.x += pixel
    host.snapshot!.target = CGPoint(x: 20, y: 4)
    let settled = strip.originWrites
    host.revealElement([(31, 14)])
    check(strip.originWrites == settled, "nearest interrupted a bounce over a visible card")
    strip.contentOffset.x = 10
    resize(375, 54)
    resize(648, 10)
    strip.reveal(8, 0)
    // Only ten of the requested hundred points fit in the inner strip.
    parent.contentSize = strip.contentSize
    host.snapshot!.parents[11] = 12
    host.snapshot!.target = CGPoint(x: 100, y: 0)
    host.revealElement([(16, 14)])
    check(
      strip.contentOffset.x == 10 && parent.contentOffset.x == 90, "nested reveal missed the card")
    resize(375, 283)
    // End a swipe at the same offset UIKit chose during the resize.
    for motion in [ResizingStrip.Motion.dragging, .decelerating, .tracking, .idle] {
      strip.contentOffset.x = 54
      resize(648, 10)
      strip.motion = motion
      strip.contentOffset.x -= pixel
      strip.contentOffset.x = 10
      strip.motion = .idle
      resize(375, motion == .dragging || motion == .decelerating ? 283 : 54)
    }
  }
}
