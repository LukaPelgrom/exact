import AppKit

final class SceneLinkTextView: NSView { let textView = NSView() }
func zoomMacPresentations(_ host: SessionView) {}
extension SessionView {
  func presentRefusal(_ reason: String) { preconditionFailure(reason) }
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
      defer { strip.removeFromSuperview() }
      strip.reportAxis = 1
      strip.updateExtent(CGSize(width: 378, height: 140))
      let clip = strip.contentView
      clip.scrollToPosition(CGPoint(x: start, y: 0))
      strip.reflectScrolledClipView(clip)
      precondition(abs(clip.scrollPosition.x - start) < pixel / 2)
      for width: CGFloat in [368, 384, 218, 300] {
        let pane = CGSize(width: width, height: 140)
        let document = CGSize(width: max(width, 378), height: 140)
        updateAppScrollExtent(strip, document, paneSize: pane) { strip.frame.size = pane }
        strip.layoutSubtreeIfNeeded()
        let range = clip.scrollRange.width
        let expected = start == 78 ? range : min(start, range)
        precondition(
          abs(clip.scrollPosition.x - expected) < pixel / 2
            && strip.mainAxis().offset == clip.scrollPosition.x,
          "zoom \(factor), strip from \(start) to \(clip.scrollPosition.x), expected \(expected) of \(range)"
        )
      }
    }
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
    clip.scrollToPosition(.zero)
  }
}
