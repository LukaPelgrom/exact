import UIKit

@MainActor private final class RouteAdjustment {
  static let key = unsafeBitCast(RouteAdjustment.self, to: UnsafeRawPointer.self)
}
@MainActor
func applyControllerMinimum(_ host: SessionView, _ node: UInt32, _ controller: UIViewController)
  -> Bool
{
  let policy: ExactSceneControllerMargins? = host.snapshot?.row(node, .controllermargins)
  let respects = policy?.minimum != 2
  let changed = controller.viewRespectsSystemMinimumLayoutMargins != respects
  if changed { controller.viewRespectsSystemMinimumLayoutMargins = respects }
  let key = RouteAdjustment.key
  let old = (objc_getAssociatedObject(controller, key) as? NSValue)?.uiEdgeInsetsValue ?? .zero
  let next = UIEdgeInsets(
    top: CGFloat(policy?.additional_top ?? 0), left: CGFloat(policy?.additional_left ?? 0),
    bottom: CGFloat(policy?.additional_bottom ?? 0), right: CGFloat(policy?.additional_right ?? 0))
  guard old != next else { return changed }
  // Keep changes by the presenter, even when the measured safe area clipped to zero.
  var total = controller.additionalSafeAreaInsets
  total.top += next.top - old.top
  total.left += next.left - old.left
  total.bottom += next.bottom - old.bottom
  total.right += next.right - old.right
  objc_setAssociatedObject(
    controller, key, next == .zero ? nil : NSValue(uiEdgeInsets: next),
    .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  controller.additionalSafeAreaInsets = total
  return true
}

@MainActor
func syncControllerMargins(_ host: SessionView, _ revision: Revision, _ moved: Bool) {
  guard
    moved || !revision.controller_margins.isEmpty
      || revision.removals.contains(where: { $0.table == SceneTable.controllermargins.rawValue })
  else { return }
  syncSearchMinimums(host)
  for (node, entry) in host.entryByNode {
    guard let controller = host.controllers[entry.visit],
      applyControllerMinimum(host, node, controller),
      let content = controller.viewIfLoaded as? SceneContent
    else { continue }
    // A larger safe area can mask a change to the minimum in the margin callback.
    sceneContentDidLayoutHook(host, content)
  }
}

@inline(__always) private func syncSearchMinimums(_: some UIView) {}
@inline(__always) private func sceneContentDidLayoutHook<T: UIView>(_: T, _: UIView) {}
