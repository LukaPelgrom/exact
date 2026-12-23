import AppKit

final class SceneLinkTextView: NSView { let textView = NSView() }
func zoomMacPresentations(_ host: SessionView) {}
extension SessionView {
  func presentRefusal(_ reason: String) { preconditionFailure(reason) }
}

// A local guide can extend beyond a scroll view. AppKit clips its automatic allowance there.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 400, 300)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = window.contentView!
  let list = SceneScrollView(nodeId: 1, frame: pane.bounds)
  pane.addSubview(list)
  list.updateExtent(CGSize(width: 900, height: 800))
  let reference = NSScrollView(frame: pane.bounds)
  reference.hasVerticalScroller = true
  reference.hasHorizontalScroller = true
  reference.scrollerStyle = .overlay
  reference.autohidesScrollers = true
  reference.documentView = FlippedDocumentView(frame: list.flippedDoc.frame)
  pane.addSubview(reference)
  let zero = NSEdgeInsets()
  let track = NSEdgeInsets(top: 7, left: 5, bottom: 3, right: 2)
  func checkTracks() {
    pane.layoutSubtreeIfNeeded()
    let vertical = list.verticalScroller!.frame
    let horizontal = list.horizontalScroller!.frame
    let v = reference.verticalScroller!.frame
    let h = reference.horizontalScroller!.frame
    precondition(vertical == v, "vertical \(vertical), native \(v)")
    precondition(horizontal == h, "horizontal \(horizontal), native \(h)")
  }
  list.setNavigationInsets(primary: true, creditLimit: zero)
  for sign: CGFloat in [-1, 1] {
    let signed = NSEdgeInsets(top: sign * 17, left: sign * 9, bottom: -sign * 19, right: -sign * 11)
    list.additionalSafeAreaInsets = signed
    reference.additionalSafeAreaInsets = signed
    checkTracks()
    precondition(NSEdgeInsetsEqual(list.safeAreaInsets, signed))
    let native = reference.contentView.contentInsets
    precondition(NSEdgeInsetsEqual(list.contentView.contentInsets, native))
    // AppKit reserves corner space differently when the track carries the clearance.
    reference.automaticallyAdjustsContentInsets = false
    reference.contentInsets = zero
    reference.scrollerInsets = native
    list.setNavigationInsets(primary: true, creditLimit: native, padding: native, readsInset: true)
    pane.layoutSubtreeIfNeeded()
    precondition(
      NSEdgeInsetsEqual(list.documentCredit, native),
      "document credit \(list.documentCredit), expected \(native)")
    precondition(NSEdgeInsetsEqual(list.contentView.contentInsets, zero))
    checkTracks()
    list.setNavigationInsets(primary: true, creditLimit: zero)
    reference.automaticallyAdjustsContentInsets = true
    let fixed = NSEdgeInsets(
      top: track.top - native.top, left: track.left - native.left,
      bottom: track.bottom - native.bottom, right: track.right - native.right)
    reference.scrollerInsets = fixed
    list.setScrollPolicy(
      MacScrollPolicy(manual: false, automaticIndicators: false, content: zero, track: track))
    checkTracks()
    reference.additionalSafeAreaInsets = zero
    reference.scrollerInsets = track
    list.additionalSafeAreaInsets = zero
    checkTracks()
    reference.additionalSafeAreaInsets = signed
    reference.scrollerInsets = fixed
    list.additionalSafeAreaInsets = signed
    checkTracks()
    list.setScrollPolicy(nil)
    reference.scrollerInsets = zero
    checkTracks()
  }
  // The pane gets its new safe area before the list fills the last 80 points.
  // An explicit vertical request can choose the temporary limit itself.
  list.additionalSafeAreaInsets = zero
  reference.additionalSafeAreaInsets = zero
  pane.additionalSafeAreaInsets.bottom = 12
  let clip = list.contentView
  for axes: UInt32 in [0, 1, 2] {
    list.frame = NSMakeRect(0, 80, 400, 220)
    pane.layoutSubtreeIfNeeded()
    let start = CGPoint(x: 0, y: 509)
    clip.scroll(to: start)
    reference.contentView.scroll(to: start)
    list.updateExtent(list.flippedDoc.frame.size, paneSize: pane.bounds.size) {
      list.frame = pane.bounds
    }
    precondition(clip.bounds.minY == 500)
    if axes != 0 { list.acceptScrollRequest(axes) }
    checkTracks()
    let expected = axes == 2 ? 500 : reference.contentView.bounds.minY
    precondition(clip.bounds.minY == expected, "axis \(axes) moved the clip to \(clip.bounds.minY)")
  }
}

// AppKit can start and finish a live scroll without changing the legal offset.
private enum EdgeGesture: CaseIterable {
  case still, bounce, returnToEnd, requestEnd

  var selectsEnd: Bool { self == .returnToEnd || self == .requestEnd }

  @MainActor func perform(_ scroll: SceneScrollView) {
    let center = NotificationCenter.default
    let clip = scroll.contentView
    let start = scroll.mainAxis()
    precondition(start.offset == start.maximum)
    center.post(name: NSScrollView.willStartLiveScrollNotification, object: scroll)
    precondition(scroll.isLiveScrolling)
    if self == .requestEnd {
      precondition(scriptAppScroll(scroll.host!, scroll.nodeId, start.maximum))
    } else if self != .still {
      var point = start.position
      let delta = self == .bounce ? clip.scrollPixel * 2 : -clip.scrollPixel
      if start.across { point.x += delta } else { point.y += delta }
      clip.scrollToPosition(point)
      scroll.reflectScrolledClipView(clip)
      let actual = start.across ? clip.scrollPosition.x : clip.scrollPosition.y
      precondition(abs(actual - start.offset - delta) < clip.scrollPixel / 2, "missed edge motion")
      clip.scrollToPosition(start.position)
      scroll.reflectScrolledClipView(clip)
    }
    center.post(name: NSScrollView.didEndLiveScrollNotification, object: scroll)
    precondition(!scroll.isLiveScrolling && scroll.mainAxis().offset == start.offset)
  }
}

// Check before the first frame. A restored offset can flash for one frame
// even when the animation finishes at the right destination.
@MainActor private func checkReveal(
  _ scroll: SceneScrollView, alongside native: NSScrollView, from start: CGPoint? = nil,
  to target: CGPoint, change: () -> Void
) {
  let host = scroll.host!
  let snapshot = host.snapshot!
  snapshot.parents[35] = Int(scroll.nodeId)
  snapshot.frames[35] = CGRect(origin: target, size: CGSize(width: 1, height: 1))
  defer {
    snapshot.parents[35] = nil
    snapshot.frames[35] = nil
  }
  let clip = scroll.contentView
  let plain = native.contentView
  precondition(clip.bounds == plain.bounds && clip.bounds.origin != target)
  var commands = MacReveal()
  var finished = false
  NSAnimationContext.runAnimationGroup { context in
    context.duration = 0.1
    commands.apply(host, 35, 32)
    if let start { plain.scroll(to: start) }
    plain.animator().setBoundsOrigin(target)
  } completionHandler: {
    finished = true
  }
  change()
  precondition(
    clip.bounds == plain.bounds && clip.animator().bounds.origin == target,
    "reveal to \(target) started at \(clip.bounds), AppKit at \(plain.bounds)")
  // AppKit does not advance animations while the display sleeps. Go to the end without one.
  if CGDisplayIsAsleep(CGMainDisplayID()) != 0 {
    print("The display is asleep: the reveal to \(target) was not animated.")
    NSAnimationContext.runAnimationGroup { context in
      context.duration = 0
      clip.animator().setBoundsOrigin(target)
      plain.animator().setBoundsOrigin(target)
    }
  }
  let deadline = Date().addingTimeInterval(2)
  while !finished && Date() < deadline {
    _ = RunLoop.main.run(mode: .default, before: deadline)
  }
  let destination = native.backingAlignedRect(
    CGRect(origin: target, size: plain.bounds.size), options: .alignAllEdgesNearest
  ).origin
  precondition(
    finished && clip.bounds.origin == destination && plain.bounds.origin == destination,
    "reveal to \(target) stopped at \(clip.bounds.origin), AppKit at \(plain.bounds.origin)")
}

MainActor.assumeIsolated {
  let frame = NSMakeRect(40, 40, 800, 600)
  let window = NSWindow(
    contentRect: frame, styleMask: [.titled, .resizable, .fullSizeContentView],
    backing: .buffered, defer: false)
  let host = SessionView(frame: frame)
  window.contentView = host
  let scroll = SceneScrollView(nodeId: 5, frame: host.bounds)
  scroll.host = host
  host.views[5] = scroll
  host.addSubview(scroll)
  scroll.updateExtent(CGSize(width: 2200, height: 2500))
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  host.layoutSubtreeIfNeeded()
  @MainActor func zoom(_ value: Double) {
    applyMacPageZoom(host, 74, UInt32(truncatingIfNeeded: value.bitPattern))
    applyMacPageZoom(host, 75, UInt32(value.bitPattern >> 32))
    host.layoutSubtreeIfNeeded()
  }
  @MainActor func check(_ y: CGFloat = 0, line: UInt = #line) {
    scroll.frame = host.bounds.divided(atDistance: y, from: .minYEdge).remainder
    host.layoutSubtreeIfNeeded()
    let bar = window.frame.height - window.contentLayoutRect.maxY
    let top = window.frame.height - scroll.flippedDoc.convert(CGPoint.zero, to: nil).y
    precondition(scroll.automaticallyAdjustsContentInsets && bar > 0)
    let expected = max(bar, y * host.pageZoom.factor)
    precondition(abs(top - expected) < 0.51, "row at \(top), expected \(expected)", line: line)
  }
  check()
  for factor in [2.0, 0.5, 1.25, 1.0] {
    zoom(factor)
    check()
    check(8)
    check(40)
  }

  // A full backing pixel separates an interior reader from the last card.
  // Give the row room to fit, then reserve space for a side panel.
  for factor in [0.75, 1.0, 1.25, 2.0] {
    zoom(factor)
    let pixel = 1 / (window.backingScaleFactor * factor)
    for start in [pixel, 78 - pixel, 78] {
      let strip = SceneScrollView(nodeId: 33, frame: NSMakeRect(0, 0, 300, 140))
      host.addSubview(strip)
      strip.host = host
      host.views[33] = strip
      defer {
        host.views[33] = nil
        strip.removeFromSuperview()
      }
      strip.reportAxis = 1
      strip.updateExtent(CGSize(width: 378, height: 140))
      let clip = strip.contentView
      @MainActor func move() {
        clip.scrollToPosition(CGPoint(x: start, y: 0))
        strip.reflectScrolledClipView(clip)
        precondition(abs(clip.scrollPosition.x - start) < pixel / 2)
      }
      @MainActor func resize(_ width: CGFloat, from distance: CGFloat, extra: CGFloat = 0) {
        let pane = CGSize(width: width, height: 140)
        let document = CGSize(width: max(width, 378 + extra), height: 140)
        updateAppScrollExtent(strip, document, paneSize: pane) { strip.frame.size = pane }
        strip.layoutSubtreeIfNeeded()
        let range = clip.scrollRange.width
        let expected = distance == 78 ? range : min(distance, range)
        precondition(
          abs(clip.scrollPosition.x - expected) < pixel / 2
            && strip.mainAxis().offset == clip.scrollPosition.x,
          "zoom \(factor), strip from \(distance) to \(clip.scrollPosition.x), expected \(expected) of \(range)"
        )
      }
      move()
      for width: CGFloat in [368, 384, 218, 300] { resize(width, from: start) }
      if start == 78 - pixel {
        for gesture in EdgeGesture.allCases {
          move()
          resize(368, from: start)
          gesture.perform(strip)
          resize(300, from: gesture.selectsEnd ? 78 : start)
        }
        // Relative commands can leave the edge and return without a live gesture.
        move()
        resize(368, from: start)
        var commands = MacReveal()
        for dx: Float in [-2, 2] {
          commands.apply(host, strip.nodeId, 54)
          commands.apply(host, dx.bitPattern, 55)
          commands.apply(host, Float.zero.bitPattern, 56)
          precondition(clip.scrollPosition.x == (dx < 0 ? 8 : 10) && !strip.isLiveScrolling)
        }
        resize(300, from: 78)
        // Fractional content ends between two backing pixels on any display.
        for extra in [0, 0.75 * pixel]
        where !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
          move()
          resize(368, from: start, extra: extra)
          precondition(abs(clip.scrollPosition.x - 10 - extra) < 1e-6)
          let native = NSScrollView(frame: strip.frame)
          native.automaticallyAdjustsContentInsets = false
          native.documentView = FlippedDocumentView(frame: strip.flippedDoc.frame)
          host.addSubview(native)
          native.layoutSubtreeIfNeeded()
          native.contentView.scroll(to: clip.bounds.origin)
          // Round the reference origin down at the trailing limit.
          let aligned = native.backingAlignedRect(clip.bounds, options: .alignAllEdgesOutward)
          checkReveal(strip, alongside: native, from: aligned.origin, to: CGPoint(x: 4, y: 0)) {
            native.frame.size.width = 300
            native.layoutSubtreeIfNeeded()
            resize(300, from: native.contentView.scrollPosition.x, extra: extra)
          }
          native.removeFromSuperview()
        }
      }
    }
  }

  // There is no pixel inside the horizontal range of a full-width document
  // when the list itself starts a quarter pixel from the window edge.
  if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
    zoom(1)
    let gap = 0.25 / window.backingScaleFactor
    let frame = NSMakeRect(gap, 0, 200, 120)
    let list = SceneScrollView(nodeId: 33, frame: frame)
    let native = NSScrollView(frame: frame)
    list.host = host
    host.views[33] = list
    list.updateExtent(CGSize(width: 200, height: 300))
    native.automaticallyAdjustsContentInsets = false
    native.documentView = FlippedDocumentView(frame: list.flippedDoc.frame)
    for view in [list, native] {
      host.addSubview(view)
      view.layoutSubtreeIfNeeded()
      view.contentView.scroll(to: CGPoint(x: 0, y: 40.06))
    }
    precondition(list.contentView.scrollRange.width == 0)
    checkReveal(list, alongside: native, from: CGPoint(x: -gap, y: 40), to: .zero) {}
    precondition(list.mainAxis().position == .zero)
    host.views[33] = nil
    list.removeFromSuperview()
    native.removeFromSuperview()
  }

  // A safe edge can add just one backing pixel of travel to an otherwise fitting row.
  for factor in [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] {
    zoom(factor)
    let pixel = 1 / (window.backingScaleFactor * factor)
    let rect = NSMakeRect(0, 80, 300, 200)
    let outer = SceneScrollView(nodeId: 80, frame: rect)
    host.addSubview(outer)
    defer { outer.removeFromSuperview() }
    outer.updateExtent(CGSize(width: 600, height: 800))
    let row = SceneScrollView(nodeId: 81, frame: outer.bounds)
    outer.flippedDoc.addSubview(row)
    row.updateExtent(rect.size)
    row.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
    host.layoutSubtreeIfNeeded()
    row.additionalSafeAreaInsets.right = pixel
    row.needsLayout = true
    host.layoutSubtreeIfNeeded()
    let axis = row.mainAxis()
    precondition(
      axis.across && abs(axis.maximum - pixel) < 1e-6,
      "zoom \(factor) lost horizontal travel of \(pixel)")
    func wheel(_ phase: CGScrollPhase) {
      let raw = CGEvent(
        scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0, wheel2: -1,
        wheel3: 0)!
      raw.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
      row.scrollWheel(with: NSEvent(cgEvent: raw)!)
    }
    wheel(.began)
    precondition(row.wheels.count == 1 && outer.wheels.isEmpty, "one pixel went to the parent")
    wheel(.ended)
    row.contentView.scrollToPosition(CGPoint(x: pixel, y: 0))
    wheel(.began)
    precondition(outer.wheels.count == 1, "the parent missed the end of the strip")
    wheel(.ended)

    let pane = SceneScrollView(nodeId: 82, frame: rect)
    let native = NSScrollView(frame: rect)
    native.documentView = FlippedDocumentView(frame: NSMakeRect(0, 0, 420, 320))
    native.automaticallyAdjustsContentInsets = true
    host.addSubview(native)
    host.addSubview(pane)
    defer {
      native.removeFromSuperview()
      pane.removeFromSuperview()
    }
    pane.updateExtent(native.documentView!.frame.size)
    pane.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets(), readsInset: true)
    let clip = pane.contentView
    for start in [0, pixel, 120 - pixel, 120] {
      for view in [native, pane] {
        view.additionalSafeAreaInsets = NSEdgeInsets()
        view.needsLayout = true
        view.layoutSubtreeIfNeeded()
        view.contentView.scrollToPosition(CGPoint(x: start, y: start))
        view.reflectScrolledClipView(view.contentView)
        if view === pane {
          precondition(pane.canConsumeWheel(dx: 1, dy: 0) == (start > 0))
          precondition(pane.canConsumeWheel(dx: 0, dy: -1) == (start < 120))
        }
        view.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 0, bottom: 34, right: 84)
        view.needsLayout = true
        view.layoutSubtreeIfNeeded()
      }
      let reference = native.contentView
      precondition(
        clip.scrollRange == reference.scrollRange
          && clip.scrollRange.size == CGSize(width: 204, height: 154))
      let expected = start == 120 ? CGPoint(x: 204, y: 154) : reference.scrollPosition
      precondition(
        abs(clip.scrollPosition.x - expected.x) < pixel / 2
          && abs(clip.scrollPosition.y - expected.y) < pixel / 2,
        "zoom \(factor) moved \(start) to \(clip.scrollPosition), expected \(expected)")
    }

    // The snap target is (0, 100) in resting coordinates.
    pane.host = host
    pane.snapAxis = 3
    for point in [CGPoint(x: pixel, y: 100), CGPoint(x: 0, y: 100 - pixel)] {
      clip.scrollToPosition(point)
      let start = clip.scrollPosition
      precondition(abs(start.x - point.x) < 1e-6 && abs(start.y - point.y) < 1e-6)
      pane.finishScrollSettle()
      let settled = clip.scrollPosition
      precondition(
        abs(settled.x) < pixel / 2 && abs(settled.y - 100) < pixel / 2,
        "zoom \(factor) left \(point) at \(settled) instead of (0, 100)")
    }

    // Explicit end following allows one full pixel (LLP 1172.002.001).
    let end = clip.scrollRange.height
    for steps in [1, 2] {
      clip.scrollToPosition(CGPoint(x: 0, y: end - CGFloat(steps) * pixel))
      precondition(
        pane.leavesMeasuredEnd(at: clip.scrollPosition.y) == (steps > 1),
        "zoom \(factor) misread a list \(steps) pixel steps from the end")
    }
  }

  // A fixed frame gets no resize callback on a change of zoom.
  scroll.frame = NSMakeRect(0, 8, 200, 200)
  scroll.additionalSafeAreaInsets.top = 3
  for factor in [2.0, 0.5, 1.0] {
    zoom(factor)
    let expected = host.windowInsets.top / factor - 8 + 3
    precondition(scroll.contentView.contentInsets.top == expected)
  }
  scroll.additionalSafeAreaInsets.top = 0
  zoom(2)
  window.toolbar = NSToolbar(identifier: "zoomed")
  check()
  check(8)
  window.toolbar = nil
  check()
  host.additionalSafeAreaInsets = NSEdgeInsets(top: 10, left: 32, bottom: 30, right: 24)
  scroll.frame = host.bounds.insetBy(dx: 4, dy: 6)
  host.layoutSubtreeIfNeeded()
  let clip = scroll.contentView
  let edges = clip.contentInsets
  let top = host.windowInsets.top / 2 - 6
  precondition(edges.top == top && edges.left == 12 && edges.bottom == 9 && edges.right == 8)
  let credit = NSEdgeInsets(top: 4, left: 5, bottom: 6, right: 7)
  scroll.setNavigationInsets(primary: true, creditLimit: credit, padding: credit)
  host.layoutSubtreeIfNeeded()
  precondition(!scroll.automaticallyAdjustsContentInsets)
  precondition(clip.contentInsets.top == top - 4 && clip.contentInsets.left == 7)
  precondition(clip.contentInsets.bottom == 3 && clip.contentInsets.right == 1)
  precondition(NSEdgeInsetsEqual(scroll.documentCredit, credit))
  scroll.insetWrites = 0
  scroll.needsLayout = true
  host.layoutSubtreeIfNeeded()
  precondition(scroll.insetWrites == 0)
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  host.layoutSubtreeIfNeeded()
  precondition(NSEdgeInsetsEqual(clip.contentInsets, edges))
  // AppKit can assign contentInsets on every layout. Exact must not add a write.
  let native = RecordingScrollView(frame: scroll.frame)
  native.automaticallyAdjustsContentInsets = true
  host.addSubview(native)
  host.layoutSubtreeIfNeeded()
  precondition(
    NSEdgeInsetsEqual(native.contentView.contentInsets, edges),
    "native child received \(native.contentView.contentInsets), expected \(edges)")
  native.insetWrites = 0
  scroll.insetWrites = 0
  native.needsLayout = true
  scroll.needsLayout = true
  host.layoutSubtreeIfNeeded()
  precondition(scroll.insetWrites == native.insetWrites)
  native.removeFromSuperview()

  // An embedded column adds its own edges after the window has been scaled.
  let column = NSView(frame: host.bounds)
  host.addSubview(column)
  column.additionalSafeAreaInsets = NSEdgeInsets(top: 12, left: 7, bottom: 17, right: 11)
  column.addSubview(scroll)
  scroll.frame = column.bounds.insetBy(dx: 4, dy: 6)
  host.layoutSubtreeIfNeeded()
  let nested = clip.contentInsets
  precondition(nested.top == top + 12 && nested.left == 19, "nested \(nested) from \(edges)")
  precondition(nested.bottom == 26 && nested.right == 19, "lower \(nested)")
  column.additionalSafeAreaInsets = NSEdgeInsets()
  host.layoutSubtreeIfNeeded()
  precondition(
    NSEdgeInsetsEqual(clip.contentInsets, edges),
    "restored \(clip.contentInsets), wanted \(edges), safe \(scroll.safeAreaInsets)")

  // A child extending past its container inherits at most the full edge.
  scroll.frame = column.bounds.insetBy(dx: -24, dy: -14)
  host.layoutSubtreeIfNeeded()
  precondition(
    NSEdgeInsetsEqual(clip.contentInsets, host.pageZoom.insets(host.windowInsets)),
    "overhang \(clip.contentInsets)")

  // The two scrolls occupy the same rectangle in page points. Only one
  // inherits through the inset column. A direct child misses that boundary.
  let reference = NSWindow(
    contentRect: host.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
  let root = NSView(frame: host.bounds)
  reference.contentView = root
  let parent = NSView(frame: root.bounds)
  root.addSubview(parent)
  let nestedScroll = NSScrollView(frame: parent.bounds)
  let direct = NSScrollView(frame: root.bounds)
  parent.addSubview(nestedScroll)
  root.addSubview(direct)
  func matches(_ a: NSEdgeInsets, _ b: NSEdgeInsets) -> Bool {
    abs(a.top - b.top) < 1e-9 && abs(a.left - b.left) < 1e-9
      && abs(a.bottom - b.bottom) < 1e-9 && abs(a.right - b.right) < 1e-9
  }
  for factor in [2.0, 0.5, 1.25, 1.0] {
    zoom(factor)
    reference.setContentSize(host.bounds.size)
    root.additionalSafeAreaInsets = host.pageZoom.insets(host.windowInsets)
    direct.frame = root.bounds
    for gap: CGFloat in [12, 48, 0] {
      column.frame = host.bounds.insetBy(dx: gap, dy: gap)
      parent.frame = root.bounds.insetBy(dx: gap, dy: gap)
      for offset in [CGPoint.zero, CGPoint(x: 5, y: -3)] {
        let bounds = column.bounds.insetBy(dx: -gap, dy: -gap)
        scroll.frame = bounds.offsetBy(dx: offset.x, dy: offset.y)
        nestedScroll.frame = scroll.frame
        root.layoutSubtreeIfNeeded()
        host.layoutSubtreeIfNeeded()
        precondition(matches(column.safeAreaInsets, parent.safeAreaInsets))
        let expected = nestedScroll.contentView.contentInsets
        if offset == .zero {
          precondition(
            matches(direct.contentView.contentInsets, expected) == (gap == 0),
            "an inset parent must change the native comparison")
        }
        precondition(
          matches(clip.contentInsets, expected),
          "zoom \(factor), gap \(gap), offset \(offset), got \(clip.contentInsets), expected \(expected)"
        )
      }
    }
  }

  // The child keeps its frame as the parent moves inside the zoomed band.
  zoom(0.5)
  column.frame = host.bounds
  scroll.frame = NSMakeRect(0, 0, 300, 200)
  column.frame.size = scroll.frame.size
  host.layoutSubtreeIfNeeded()
  let nativeTop = host.windowInsets.top
  for y in [nativeTop + 5, nativeTop + 20, nativeTop + 5] {
    column.frame.origin.y = y
    host.layoutSubtreeIfNeeded()
    let expected = nativeTop * 2 - y
    precondition(
      abs(clip.contentInsets.top - expected) < 1e-9,
      "parent at \(y) left \(clip.contentInsets.top), expected \(expected), safe \(scroll.safeAreaInsets.top)"
    )
  }

  scroll.setNavigationInsets(primary: true, creditLimit: credit, padding: credit)
  for remaining: CGFloat in [2, 0, 10] {
    column.frame.origin.y = nativeTop * 2 - remaining
    host.layoutSubtreeIfNeeded()
    precondition(
      scroll.documentCredit.top == min(credit.top, remaining)
        && clip.contentInsets.top == max(0, remaining - credit.top),
      "remaining \(remaining), credit \(scroll.documentCredit.top), clip \(clip.contentInsets.top)")
  }
  scroll.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())

  zoom(2)
  let sheet = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  sheet.contentView = pane
  pane.additionalSafeAreaInsets = credit
  scroll.frame = pane.bounds
  pane.addSubview(scroll)
  pane.layoutSubtreeIfNeeded()
  precondition(NSEdgeInsetsEqual(clip.contentInsets, credit))
}

// The nearest pixel to either end can lie outside the range. Reach every edge on both axes.
MainActor.assumeIsolated {
  let window = NSWindow(
    contentRect: NSMakeRect(40, 40, 400, 300), styleMask: [.borderless], backing: .buffered,
    defer: false)
  let native = NSScrollView(frame: NSMakeRect(0, 0, 200, 100))
  let clip = RangeClipView()
  native.contentView = clip
  let pixel = 1 / window.backingScaleFactor
  native.automaticallyAdjustsContentInsets = false
  window.contentView!.addSubview(native)
  for part in [0.25, 0.75] {
    let extra = part * pixel
    native.contentInsets = NSEdgeInsets(top: 10 + extra, left: 20 + extra, bottom: 0, right: 0)
    native.documentView = FlippedDocumentView(frame: NSMakeRect(0, 0, 300 + extra, 250 + extra))
    native.layoutSubtreeIfNeeded()
    let range = clip.scrollRange
    for x in [range.minX, range.maxX] {
      for y in [range.minY, range.maxY] {
        clip.scroll(to: CGPoint(x: x, y: y))
        clip.alignRevealStart(in: native, range: range)
        let expected = CGPoint(x: x < 0 ? -20 : 100, y: y < 0 ? -10 : 150)
        precondition(
          clip.bounds.origin == expected,
          "aligned (\(x), \(y)) to \(clip.bounds.origin), expected \(expected)")
      }
    }
    let bounce = CGPoint(x: range.maxX + 2 * pixel, y: range.minY - 2 * pixel)
    clip.scroll(to: bounce)
    precondition(clip.bounds.origin == bounce)
    clip.alignRevealStart(in: native, range: range)
    precondition(
      abs(clip.bounds.minX - bounce.x) <= pixel / 2
        && abs(clip.bounds.minY - bounce.y) <= pixel / 2,
      "alignment ended an elastic scroll at \(clip.bounds.origin)")
  }
  // Zoom makes a toolbar inset fractional. AppKit cancels the animation if aligning the start
  // again changes even its last digit. A page sized in pixels gives the same numbers on any display.
  let page = FlippedDocumentView(frame: NSMakeRect(0, 0, 800 * pixel, 600 * pixel))
  window.contentView!.addSubview(page)
  page.addSubview(native)
  for zoom in [0.67, 0.8, 1.1, 1.33] {
    page.setBoundsSize(NSSize(width: 400 / zoom, height: 300 / zoom))
    for gap in [0, 0.25, 0.5, 0.8] {
      native.frame = NSMakeRect(gap / zoom / 2, gap / zoom / 2, 200, 120)
      native.contentInsets = NSEdgeInsets(top: 52 / zoom, left: 0, bottom: 0, right: 0)
      native.documentView = FlippedDocumentView(frame: NSMakeRect(0, 0, 200, 300))
      native.layoutSubtreeIfNeeded()
      let range = clip.scrollRange
      clip.scroll(to: CGPoint(x: range.minX, y: range.maxY))
      clip.alignRevealStart(in: native, range: range)
      let start = clip.bounds.origin
      let shown = native.backingAlignedRect(clip.bounds, options: .alignAllEdgesNearest).origin
      precondition(
        start == shown, "at \(zoom) and \(gap) pixels the start \(start) aligns to \(shown)")
    }
  }
}

MainActor.assumeIsolated {
  // Removing the top inset shortens the inspector's travel at fixed size.
  let frame = NSMakeRect(40, 40, 600, 400)
  let window = NSWindow(
    contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
  let host = SessionView(frame: frame)
  window.contentView = host
  host.snapshot?.entries = [InspectorEntry()]
  applyMacPageZoom(host, 74, 0)
  applyMacPageZoom(host, 75, UInt32(2.0.bitPattern >> 32))
  let list = SceneScrollView(nodeId: 8, frame: host.bounds)
  let clip = list.contentView
  list.host = host
  host.views[8] = list
  host.addSubview(list)
  list.updateExtent(CGSize(width: host.bounds.width, height: 900))
  list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
  let fixed = MacScrollPolicy(
    manual: false, automaticIndicators: false, content: NSEdgeInsets(),
    track: NSEdgeInsets(top: 5, left: 7, bottom: 9, right: 11))
  func toolbar(_ height: CGFloat) {
    host.additionalSafeAreaInsets.top = height
    host.layoutSubtreeIfNeeded()
    precondition(clip.contentInsets.top == height / 2)
  }
  for policy in [fixed, nil] {
    list.setScrollPolicy(policy)
    toolbar(80)
    // Count host reads before AppKit tiles its own scrollers.
    let start = clip.scrollRange.height - 12
    for distance: CGFloat in [60, 0, start] {
      clip.scrollToPosition(CGPoint(x: 0, y: distance))
      host.layoutSubtreeIfNeeded()
      list.safeReads = 0
      list.readsBeforeTiling = -1
      list.layout()
      let expected = policy != nil || distance == start ? 1 : 0
      precondition(
        list.readsBeforeTiling == expected,
        "safe area reads \(list.readsBeforeTiling), expected \(expected) at \(distance)")
      precondition(clip.scrollPosition.y == distance && clip.contentInsets.top == 40)
    }
    toolbar(0)
    precondition(clip.scrollPosition.y == start - 28, "did not clamp to the shorter range")
    toolbar(80)
    precondition(clip.scrollPosition.y == start, "lost inspector row when the toolbar returned")
    for gesture in EdgeGesture.allCases {
      clip.scrollToPosition(CGPoint(x: 0, y: start))
      toolbar(0)
      let limit = clip.scrollRange.height
      gesture.perform(list)
      toolbar(80)
      let expected = gesture.selectsEnd ? limit : start
      precondition(
        clip.scrollPosition.y == expected,
        "inspector after \(gesture) expected \(expected), got \(clip.scrollPosition.y)")
    }
    // If the toolbar returns during the gesture, let AppKit position the clip.
    let native = NSScrollView(frame: list.frame)
    native.documentView = FlippedDocumentView(frame: list.flippedDoc.frame)
    host.addSubview(native)
    host.layoutSubtreeIfNeeded()
    let center = NotificationCenter.default
    func clampBoth() {
      for view in [native, list] {
        view.contentView.scrollToPosition(CGPoint(x: 0, y: start))
        view.reflectScrolledClipView(view.contentView)
      }
      toolbar(0)
      precondition(native.contentView.scrollPosition == clip.scrollPosition)
    }
    clampBoth()
    for view in [native, list] {
      center.post(name: NSScrollView.willStartLiveScrollNotification, object: view)
    }
    toolbar(80)
    precondition(
      native.contentView.scrollPosition == clip.scrollPosition,
      "toolbar during live scroll expected \(native.contentView.scrollPosition), got \(clip.scrollPosition)"
    )
    for view in [native, list] {
      center.post(name: NSScrollView.didEndLiveScrollNotification, object: view)
    }
    list.layout()
    precondition(native.contentView.scrollPosition == clip.scrollPosition, "late toolbar recovery")
    if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
      clampBoth()
      checkReveal(list, alongside: native, to: CGPoint(x: 0, y: 650)) { toolbar(80) }
      clampBoth()
      host.snapshot!.entries[0].presentation = 0
      host.snapshot!.entries[0].modal_group = 1
      checkReveal(list, alongside: native, to: CGPoint(x: 0, y: 660)) {
        let pane = CGSize(width: list.bounds.width, height: 160)
        native.frame.size = pane
        list.updateExtent(list.flippedDoc.frame.size, paneSize: pane) { list.frame.size = pane }
        list.setNavigationInsets(primary: true, creditLimit: NSEdgeInsets())
        host.layoutSubtreeIfNeeded()
      }
      host.snapshot!.entries[0] = InspectorEntry()
      list.frame = host.bounds
    }
    native.removeFromSuperview()
    clip.scrollToPosition(.zero)
  }
}

// The scroller policy arrives before the document's new toolbar padding.
MainActor.assumeIsolated {
  let frame = NSMakeRect(0, 0, 400, 300)
  let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
  let pane = NSView(frame: frame)
  window.contentView = pane
  let fixed = MacScrollPolicy(
    manual: false, automaticIndicators: false, content: NSEdgeInsets(),
    track: NSEdgeInsets(top: 7, left: 5, bottom: 3, right: 2))
  for cap: CGFloat in [14, 90] {
    for changed in [false, true] {
      let list = SceneScrollView(nodeId: 1, frame: pane.bounds)
      pane.addSubview(list)
      defer { list.removeFromSuperview() }
      let clip = list.contentView
      @MainActor func place(_ depth: CGFloat, _ policy: MacScrollPolicy?) {
        let amount = min(cap, depth)
        let paid = NSEdgeInsets(top: amount, left: amount, bottom: 0, right: 0)
        pane.additionalSafeAreaInsets = NSEdgeInsets(top: depth, left: depth, bottom: 0, right: 0)
        let writes = list.insetWrites
        list.setScrollPolicy(policy, placing: true)
        if changed && list.primary {
          list.layout()
          precondition(list.insetWrites == writes, "applied a track with the previous padding")
        }
        updateAppScrollExtent(list, CGSize(width: 900 + amount, height: 800 + amount))
        list.setNavigationInsets(primary: true, creditLimit: paid, padding: paid, readsInset: true)
        pane.layoutSubtreeIfNeeded()
        let remaining = depth - amount
        precondition(clip.contentInsets.top == remaining && clip.contentInsets.left == remaining)
        let tracks = list.scrollerInsets
        precondition(tracks.top + remaining == (policy?.track.top ?? depth))
        precondition(tracks.left + remaining == (policy?.track.left ?? depth))
      }
      place(50, nil)
      let start = min(cap, 50)
      clip.scroll(to: CGPoint(x: 100 + start, y: 120 + start))
      for depth: CGFloat in [90, 50] {
        place(depth, changed && depth == 90 ? fixed : nil)
        let amount = min(cap, depth)
        let expected = CGPoint(x: 100 + amount, y: 120 + amount)
        precondition(
          clip.bounds.origin == expected,
          "scroller change \(changed) moved the row to \(clip.bounds.origin), expected \(expected)")
      }
    }
  }
}
