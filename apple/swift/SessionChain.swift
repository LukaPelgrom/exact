import UIKit

@MainActor
func watchDocumentEdge(_ host: SessionView) -> (() -> Void)? {
  guard readsVerticalBarEdge else { return nil }
  return FoldHost.observeBarEdge(host) { [weak host] in host?.scheduleViewportUpdate() }
}

@inline(__always) private func readKeyboardGuide<T: UIView>(_: T, _: inout ExactNativeBand) {}

// The allocation alone carries chrome and keyboard readings.
@MainActor
func ownerBand(_ view: UIView?, _ reading: ExactNativeBand? = nil, sidebar: UInt8 = 0)
  -> ExactNativeBand
{
  var band = reading ?? ExactNativeBand()
  band.relation = 0
  if sidebar != 0 {
    band.available = 1
    band.sidebar_available = sidebar
  }
  if readsVerticalBarEdge, let view, view.window != nil {
    band.available = 1
    band.vertical_bar_edge = FoldHost.verticalBarEdgeCode(of: view)
  }
  if let view { readKeyboardGuide(view, &band) }
  return band
}

@MainActor
func nativeBand(
  _ view: UIView?, relation: UInt32 = 0, insets: ExactSafeAreaInsets? = nil
) -> ExactNativeBand {
  var entry = ExactNativeBand()
  entry.relation = relation
  guard let view, let window = (view as? UIWindow) ?? view.window else { return entry }
  let frame = view.convert(view.bounds, to: window)
  entry.available = 1
  entry.frame = ExactSegmentRect(
    x: Float(frame.minX), y: Float(frame.minY),
    width: Float(frame.width), height: Float(frame.height))
  if let insets {
    entry.insets = insets
    return entry
  }
  let safe = view.safeAreaInsets
  entry.insets = ExactSafeAreaInsets(
    top: Float(safe.top), right: Float(safe.right),
    bottom: Float(safe.bottom), left: Float(safe.left))
  return entry
}

// Sample each view once. An unchanged callback compares three values on
// the stack before allocating an array for a new report.
struct SessionBands {
  let session: ExactNativeBand
  let root: ExactNativeBand?
  let window: ExactNativeBand

  @MainActor init(
    _ host: SessionView, window: UIWindow?, insets: ExactSafeAreaInsets? = nil,
    rootInsets: ExactSafeAreaInsets? = nil
  ) {
    let captured = nativeBand(host, relation: 2, insets: insets)
    session = captured
    root = window?.rootViewController.map {
      let view = $0.viewIfLoaded
      guard view === host else { return nativeBand(view, relation: 3, insets: rootInsets) }
      var shared = captured
      shared.relation = 3
      return shared
    }
    self.window = nativeBand(window, relation: 4)
  }

  func append(to entries: inout [ExactNativeBand]) {
    entries.append(session)
    if let root { entries.append(root) }
    entries.append(window)
  }

  func matches(_ previous: [ExactNativeBand]) -> Bool {
    guard previous.count == (root == nil ? 3 : 4), sameBand(session, previous[1]),
      sameBand(window, previous[previous.count - 1])
    else { return false }
    return root.map { sameBand($0, previous[2]) } ?? true
  }
}

// This view can lie inside the safe rectangle even when the window has a
// large top inset. Use the session's own bounds for the numbered entry.
@MainActor
func documentBands(
  _ host: SessionView, insets: ExactSafeAreaInsets, reserved: Bool = false,
  matching previous: [ExactNativeBand]?
) -> [ExactNativeBand]? {
  let hierarchy = readsNativeHierarchy(host)
  guard hierarchy || readsOwnerBand || reserved else { return nil }
  let bands = hierarchy ? SessionBands(host, window: host.window, insets: insets) : nil
  var owner = ownerBand(host, bands?.session)
  if reserved { owner.available = 1 }
  if let previous, let first = previous.first, sameBand(first, owner),
    bands?.matches(previous) ?? true
  {
    return nil
  }
  var entries = [owner]
  bands?.append(to: &entries)
  return entries
}

private func sameBand(_ a: ExactNativeBand, _ b: ExactNativeBand) -> Bool {
  a.relation == b.relation && a.available == b.available && a.kinds == b.kinds
    && a.vertical_bar_edge == b.vertical_bar_edge && a.sidebar_available == b.sidebar_available
    && a.keyboard_kind == b.keyboard_kind && a.keyboard_tracking == b.keyboard_tracking
    && a.keyboard_near == b.keyboard_near && a.keyboard_away == b.keyboard_away
    && FoldHost.sameSegment(a.keyboard_frame, b.keyboard_frame)
    && FoldHost.sameSegment(a.frame, b.frame)
    && a.insets.top == b.insets.top && a.insets.right == b.insets.right
    && a.insets.bottom == b.insets.bottom && a.insets.left == b.insets.left
}
