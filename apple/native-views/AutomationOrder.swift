import UIKit

private func nativeAutomationSurfaces<T>(_: T) -> [UIView] { [] }

// UIKit searches explicit automation lists in order. A scrolled label or a
// native surface can cover the button that the window actually hits.
@MainActor
func nativeViewAutomation(_ publisher: UIView, _ elements: [Any], candidates: [Any]) -> [Any] {
  guard elements.count > 1, let window = publisher.window else { return elements }
  let surfaces = nativeAutomationSurfaces(candidates) + elements.compactMap { $0 as? UIScrollView }
  guard !surfaces.isEmpty else { return elements }
  let exposed = Set(elements.compactMap { ($0 as? UIView).map(ObjectIdentifier.init) })
  func entry(_ view: UIView) -> UIView? {
    sequence(first: view, next: { $0.superview }).first { exposed.contains(ObjectIdentifier($0)) }
  }
  var owners = Set<ObjectIdentifier>()
  let visible = surfaces.filter { surface in
    guard surface.window === window, !surface.isHidden, !surface.accessibilityElementsHidden,
      let owner = entry(surface)
    else { return false }
    owners.insert(ObjectIdentifier(owner))
    return true
  }
  guard !visible.isEmpty else { return elements }
  var overlays = Set<ObjectIdentifier>()
  for case let control as UIControl in candidates where control.window === window {
    guard let branch = entry(control), !owners.contains(ObjectIdentifier(branch)),
      !overlays.contains(ObjectIdentifier(branch))
    else { continue }
    let center = CGPoint(x: control.bounds.midX, y: control.bounds.midY)
    let point = control.convert(center, to: window)
    guard
      visible.contains(where: {
        !$0.isDescendant(of: branch) && !branch.isDescendant(of: $0)
          && $0.bounds.contains($0.convert(point, from: window))
      }),
      let hit = window.hitTest(point, with: nil), hit.isDescendant(of: control)
    else { continue }
    overlays.insert(ObjectIdentifier(branch))
  }
  guard !overlays.isEmpty else { return elements }
  // Move each existing group intact. Leave reading order to accessibilityElements.
  func overlay(_ entry: Any) -> Bool {
    guard let view = entry as? UIView else { return false }
    return overlays.contains(ObjectIdentifier(view))
  }
  return elements.filter(overlay) + elements.filter { !overlay($0) }
}
