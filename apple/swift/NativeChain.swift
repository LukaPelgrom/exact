import UIKit

@MainActor
func watchOwnerEdge(_ content: UIView, changed: @escaping @MainActor () -> Void) {
  guard readsVerticalBarEdge else { return }
  _ = FoldHost.observeBarEdge(content, changed: changed)
}

@inline(__always) private func sampleTabSidebar<T: UIView>(_: T, _: UIViewController) -> UInt8 { 0 }

@inline(__always) private func readAdjacentBar<T: UIViewController>(_: T, _: inout ExactNativeBand)
{}

@inline(__always) private func refreshPresentedRoute<T: UIView>(_: T, _: UINavigationController) {}

@inline(__always) private func refreshPresentedDialog<T: UIViewController>(_: T) {}

@MainActor func refreshDocumentPresentation(_ host: SessionView) {
  guard readsNativeHierarchy(host), let root = host.window?.rootViewController else { return }
  refreshPresentation(host, root)
}

// UIKit can change a presenter’s safe area without laying out its sheet again.
@MainActor private func refreshPresentation(_ host: SessionView, _ owner: UIViewController) {
  guard let child = owner.presentedViewController, child.presentingViewController === owner,
    !child.isBeingDismissed
  else { return }
  if let nav = child as? UINavigationController {
    refreshPresentedRoute(host, nav)
  } else {
    refreshPresentedDialog(child)
  }
}

// Snapshot the hierarchy with the allocation, without loading offscreen controllers.
@MainActor
func reportController(
  _ host: SessionView, _ controller: UIViewController, _ session: UnsafeMutableRawPointer,
  _ id: ExactContentOwnerId, _ sample: UnsafePointer<ExactOwnerSample>, _ left: Float,
  _ right: Float,
  _ keyboard: UnsafePointer<Float>?, _ regions: UnsafePointer<ExactLayoutRegions>?,
  _ raw: ExactSafeAreaInsets? = nil
) -> Int32 {
  let sidebar = sampleTabSidebar(host, controller)
  guard readsNativeHierarchy(host) else {
    var owner = ownerBand(controller.viewIfLoaded, sidebar: sidebar)
    readAdjacentBar(controller, &owner)
    return exact_session_update_controller_chain(
      session, id, sample, left, right, keyboard, regions, &owner, 1)
  }
  let window = controller.viewIfLoaded?.window
  let root = window?.rootViewController
  let bands = SessionBands(host, window: window, rootInsets: controller === root ? raw : nil)
  var entries: [ExactNativeBand] = []
  var tab: UITabBarController?
  for owner in sequence(first: controller, next: \.parent) {
    refreshPresentation(host, owner)
    let view = owner.viewIfLoaded
    let shared = owner === root ? bands.root : nil
    var band = shared ?? nativeBand(view, insets: owner === controller ? raw : nil)
    band.relation = 0
    if owner is UINavigationController { band.kinds |= 1 }
    if let tabs = owner as? UITabBarController {
      band.kinds |= 2
      if tab == nil { tab = tabs }
    }
    if owner is UISplitViewController { band.kinds |= 4 }
    if owner.parent is UISplitViewController { band.kinds |= 8 }
    entries.append(owner === controller ? ownerBand(view, band, sidebar: sidebar) : band)
  }
  readAdjacentBar(controller, &entries[0])
  if let presenter = controller.presentingViewController {
    var entry = (presenter === root ? bands.root : nil) ?? nativeBand(presenter.viewIfLoaded)
    entry.relation = 1
    entries.append(entry)
  }
  bands.append(to: &entries)
  if #available(iOS 26.0, tvOS 26.0, *), let tab, let view = tab.viewIfLoaded {
    let bounds = view.bounds
    let rect = tab.contentLayoutGuide.layoutFrame
    let insets = ExactSafeAreaInsets(
      top: Float(max(0, rect.minY - bounds.minY)), right: Float(max(0, bounds.maxX - rect.maxX)),
      bottom: Float(max(0, bounds.maxY - rect.maxY)), left: Float(max(0, rect.minX - bounds.minX)))
    entries.append(nativeBand(view, relation: 5, insets: insets))
  }
  return exact_session_update_controller_chain(
    session, id, sample, left, right, keyboard, regions, entries, entries.count)
}
