import UIKit

@MainActor
func watchOwnerEdge(_ content: UIView, changed: @escaping @MainActor () -> Void) {
  guard readsVerticalBarEdge else { return }
  _ = FoldHost.observeBarEdge(content, changed: changed)
}

@inline(__always) private func sampleTabSidebar<T: UIView>(_: T, _: UIViewController) -> UInt8 { 0 }

typealias TabGuide = (controller: UITabBarController, frame: CGRect)

@inline(__always) private func readAdjacentBar<T: UIViewController>(
  _: T, _: inout ExactNativeBand, guide: TabGuide?,
  captured: (UIViewController) -> ExactSafeAreaInsets?
) {}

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
  let margins = controllerMargins(controller, left, right)
  let sidebar = sampleTabSidebar(host, controller)
  let content = controller.viewIfLoaded
  let reserved = readReserved(host, content)
  func submit(_ bands: UnsafePointer<ExactNativeBand>, _ count: Int) -> Int32 {
    if let reserved {
      return withReserved(reserved) { list in
        exact_session_update_controller_native(
          session, id, sample, margins, keyboard, regions, bands, count, list)
      }
    }
    return exact_session_update_controller_chain(
      session, id, sample, margins, keyboard, regions, bands, count)
  }
  guard readsNativeHierarchy(host) else {
    var owner = ownerBand(controller.viewIfLoaded, sidebar: sidebar)
    readAdjacentBar(controller, &owner, guide: nil) { $0 === controller ? raw : nil }
    if reserved != nil { owner.available = 1 }
    return submit(&owner, 1)
  }
  let window = content?.window
  let root = window?.rootViewController
  let bands = SessionBands(
    host, window: window, insets: content === host ? raw : nil,
    rootInsets: controller === root ? raw : nil)
  func reading(_ owner: UIViewController) -> ExactNativeBand {
    if owner === root, let band = bands.root { return band }
    let view = owner.viewIfLoaded
    if view === host { return bands.session }
    return nativeBand(view, insets: owner === controller ? raw : nil)
  }
  var entries: [ExactNativeBand] = []
  var tab: (controller: UITabBarController, child: UIViewController?, index: Int)?
  var previous: UIViewController?
  for owner in sequence(first: controller, next: \.parent) {
    refreshPresentation(host, owner)
    var band = reading(owner)
    band.relation = 0
    if owner is UINavigationController { band.kinds |= 1 }
    if let tabs = owner as? UITabBarController {
      band.kinds |= 2
      if tab == nil { tab = (tabs, previous, entries.count) }
    }
    if owner is UISplitViewController { band.kinds |= 4 }
    if owner.parent is UISplitViewController { band.kinds |= 8 }
    entries.append(owner === controller ? ownerBand(content, band, sidebar: sidebar) : band)
    previous = owner
  }
  if let presenter = controller.presentingViewController {
    var entry = reading(presenter)
    entry.relation = 1
    entries.append(entry)
  }
  bands.append(to: &entries)
  var guide: TabGuide?
  if #available(iOS 26.0, tvOS 26.0, *), let tab, let view = tab.controller.viewIfLoaded {
    var entry = ExactNativeBand()
    entry.relation = 5
    let parent = entries[tab.index]
    if parent.available != 0 {
      let bounds = view.bounds
      let rect = tab.controller.contentLayoutGuide.layoutFrame
      guide = (tab.controller, rect)
      entry.available = 1
      entry.frame = parent.frame
      entry.insets = ExactSafeAreaInsets(
        top: Float(max(0, rect.minY - bounds.minY)), right: Float(max(0, bounds.maxX - rect.maxX)),
        bottom: Float(max(0, bounds.maxY - rect.maxY)), left: Float(max(0, rect.minX - bounds.minX))
      )
    }
    entries.append(entry)
  }
  var owner = entries[0]
  readAdjacentBar(controller, &owner, guide: guide) { page in
    guard let tab else { return nil }
    if page === tab.controller { return entries[tab.index].insets }
    if tab.index > 0, page === tab.child { return entries[tab.index - 1].insets }
    return nil
  }
  entries[0] = owner
  return submit(entries, entries.count)
}
