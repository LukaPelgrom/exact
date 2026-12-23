import UIKit

// A fitted detent belongs to the root visit even when the stack pushes another page.
@MainActor private final class RouteFit {
  static let key = unsafeBitCast(RouteFit.self, to: UnsafeRawPointer.self)
  let visit: UInt64
  private(set) var height: CGFloat?

  init(_ visit: UInt64) {
    self.visit = visit
  }

  @discardableResult
  func measure(_ host: SessionView, _ page: UIViewController) -> Bool {
    guard let content = page.viewIfLoaded, let id = UInt32(exactly: content.tag),
      let frame = host.snapshot?.node(id)?.frame, frame.height > 0,
      let nav = page.navigationController
    else { return false }
    // The route origin includes the top clearance it consumes. UIKit adds
    // the system bottom band to an edge-attached detent.
    let system =
      (nav.viewIfLoaded?.safeAreaInsets.bottom ?? 0) - nav.additionalSafeAreaInsets.bottom
    let policy: ExactSceneControllerMargins? = host.snapshot?.row(id, .controllermargins)
    let bottom = policy?.ignores_bottom == 1 ? 0 : max(0, content.safeAreaInsets.bottom - system)
    let next = (frame.maxY + bottom).rounded(.up)
    guard height != next else { return false }
    height = next
    return true
  }
}

@MainActor private func fittedRouteDetent(
  _ host: SessionView, _ visit: UInt64, _ id: UISheetPresentationController.Detent.Identifier
) -> UISheetPresentationController.Detent {
  let fit = RouteFit(visit)
  if let page = host.controllers[visit],
    let sheet = page.navigationController?.sheetPresentationController
  {
    fit.measure(host, page)
    objc_setAssociatedObject(sheet, RouteFit.key, fit, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  return .custom(identifier: id) { context in
    let maximum = context.maximumDetentValue
    return min(max(1, fit.height ?? maximum), maximum)
  }
}
