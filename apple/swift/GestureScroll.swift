import UIKit

extension UIScrollView {
  fileprivate var panTolerance: CGFloat { 0.5 / max(1, traitCollection.displayScale) }

  var panTop: (offset: CGFloat, reached: Bool) {
    let top = -adjustedContentInset.top
    return (top, contentOffset.y <= top + panTolerance)
  }
}

@MainActor
func gestureScrollAxes(_ scroll: UIScrollView) -> UInt32 {
  guard scroll.isScrollEnabled else { return 0 }
  let inset = scroll.adjustedContentInset
  let tolerance = scroll.panTolerance
  let size = scroll.contentSize
  let horizontal = size.width + inset.left + inset.right > scroll.bounds.width + tolerance
  let vertical = size.height + inset.top + inset.bottom > scroll.bounds.height + tolerance
  let h: UInt32 = horizontal || (scroll.bounces && scroll.alwaysBounceHorizontal) ? 1 : 0
  let v: UInt32 = vertical || (scroll.bounces && scroll.alwaysBounceVertical) ? 2 : 0
  return h | v
}

@MainActor
func sheetScroll(
  at touched: UIView?, within root: UIView?, axis: UInt32 = 2,
  where ownsPan: (UIScrollView) -> Bool = { _ in true }
) -> UIScrollView? {
  guard let root else { return nil }
  var current = touched
  while let view = current {
    if let scroll = view as? UIScrollView, gestureScrollAxes(scroll) & axis != 0, ownsPan(scroll) {
      return scroll
    }
    current = view === root ? nil : view.superview
  }
  return nil
}

@MainActor
func layoutPanCanBegin(
  _ delta: CGPoint, at hit: UIView?, within handle: UIView?, includingHandle: Bool = true
) -> Bool {
  guard let hit, let handle, hit.isDescendant(of: handle), delta != .zero else { return false }
  let horizontal = abs(delta.x) >= abs(delta.y)
  return sheetScroll(at: hit, within: handle, axis: horizontal ? 1 : 2) {
    (includingHandle || $0 !== handle) && (horizontal || delta.y < 0 || !$0.panTop.reached)
  } == nil
}

@MainActor
func sheetCanBegin(_ direction: CGPoint, at touched: UIView?, within handle: UIView?) -> Bool {
  abs(direction.y) > abs(direction.x) && layoutPanCanBegin(direction, at: touched, within: handle)
}
