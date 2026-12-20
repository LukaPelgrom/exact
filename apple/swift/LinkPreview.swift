import UIKit

@MainActor
func linkPreviewTarget(_ view: UIView) -> UIDragPreviewTarget? {
  guard !view.bounds.isEmpty, !view.isHidden, let window = view.window,
    var container = view.superview
  else { return nil }
  // Anchor above the scrolling strip, inside its own sheet or route.
  // UIKit can ask again after scrolling, so convert the live center and axes.
  while !(container.next is UIViewController), let next = container.superview {
    if next === window { break }
    container = next
  }
  let middle = CGPoint(x: view.bounds.midX, y: view.bounds.midY)
  let center = view.convert(middle, to: container)
  let x = view.convert(CGPoint(x: middle.x + 1, y: middle.y), to: container)
  let y = view.convert(CGPoint(x: middle.x, y: middle.y + 1), to: container)
  let transform = CGAffineTransform(
    a: x.x - center.x, b: x.y - center.y, c: y.x - center.x, d: y.y - center.y, tx: 0, ty: 0)
  let determinant = transform.a * transform.d - transform.b * transform.c
  guard determinant.isFinite, determinant != 0 else { return nil }
  return UIDragPreviewTarget(container: container, center: center, transform: transform)
}
