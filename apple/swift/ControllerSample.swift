import UIKit

extension SessionView {
  private func ownerKeyboardDepth(_ content: UIView) -> CGFloat {
    // Test docking against the window host before intersecting a narrow pane.
    guard let window = content.window else { return 0 }
    let host = superview.flatMap { $0.window === window ? $0 : nil } ?? window
    guard let rect = dockedKeyboardFrame(in: host) else { return 0 }
    return content.bounds.intersection(content.convert(rect, from: host)).height
  }

  func submitControllerSample(
    _ controller: UIViewController, _ content: UIView, _ node: UInt32, _ generation: UInt32,
    _ session: UnsafeMutableRawPointer, safe: UIEdgeInsets, guide: CGRect? = nil, cover: Bool
  ) -> Int32? {
    let bounds = content.bounds
    guard safe.top + safe.bottom < bounds.height, safe.left + safe.right < bounds.width else {
      return nil
    }
    let id = ExactContentOwnerId(node: node, generation: generation)
    let raw = ExactSafeAreaInsets(
      top: Float(safe.top), right: Float(safe.right), bottom: Float(safe.bottom),
      left: Float(safe.left))
    var report = ExactOwnerSample(
      width: Float(bounds.width), height: Float(bounds.height), safe_area: raw, cover: cover ? 1 : 0
    )
    if let rect = guide?.intersection(bounds) {
      guard !rect.isEmpty else { return nil }
      report.safe_area = ExactSafeAreaInsets(
        top: Float(rect.minY - bounds.minY), right: Float(bounds.maxX - rect.maxX),
        bottom: Float(bounds.maxY - rect.maxY), left: Float(rect.minX - bounds.minX))
    }
    // The root view’s layout margins already include safe-area clearance.
    let minimum =
      controller.viewRespectsSystemMinimumLayoutMargins
      ? controller.systemMinimumLayoutMargins : .zero
    let rtl = content.effectiveUserInterfaceLayoutDirection == .rightToLeft
    let left = Float(rtl ? minimum.trailing : minimum.leading)
    let right = Float(rtl ? minimum.leading : minimum.trailing)
    func submit(_ keyboard: UnsafePointer<Float>?) -> Int32 {
      if var regions = ownerRegions(self, content) {
        return reportController(
          self, controller, session, id, &report, left, right, keyboard, &regions, raw)
      }
      return reportController(
        self, controller, session, id, &report, left, right, keyboard, nil, raw)
    }
    guard usesOwnerKeyboard(self) else { return submit(nil) }
    var depth = Float(ownerKeyboardDepth(content))
    return submit(&depth)
  }
}

@MainActor
func controllerMargins(_ controller: UIViewController, _ left: Float, _ right: Float)
  -> ExactControllerMargins
{
  var margins = ExactControllerMargins(left: left, right: right, first_section_top: 0)
  guard readsFirstSectionTop else { return margins }
  // A sidebar starts at the list origin, even with its title hidden (LLP 1263 R115).
  if let nav = controller.navigationController {
    if let split = nav.splitViewController, !split.isCollapsed,
      split.viewController(for: .primary) === nav
    {
      return margins
    }
    if !nav.isNavigationBarHidden {
      if #available(iOS 27.1, *), controller.traitCollection.verticalBarEdge != .unspecified {
        return margins
      }
      if nav.navigationBar.prefersLargeTitles,
        nav.navigationBar.traitCollection.verticalSizeClass != .compact
      {
        let item = controller.navigationItem
        var mode = item.largeTitleDisplayMode
        // Automatic items inherit the preceding request, even across several pushes.
        if mode == .automatic, let items = nav.navigationBar.items,
          let index = items.lastIndex(of: item)
        {
          mode =
            items[..<index].last { $0.largeTitleDisplayMode != .automatic }?.largeTitleDisplayMode
            ?? .automatic
        }
        if mode != .never { return margins }
      }
    }
  }
  margins.first_section_top = 35
  return margins
}

@MainActor
private func reportController<T: UIView>(
  _ host: T, _ controller: UIViewController, _ session: UnsafeMutableRawPointer,
  _ id: ExactContentOwnerId, _ sample: UnsafePointer<ExactOwnerSample>, _ left: Float,
  _ right: Float,
  _ keyboard: UnsafePointer<Float>?, _ regions: UnsafePointer<ExactLayoutRegions>?,
  _ raw: ExactSafeAreaInsets? = nil
) -> Int32 {
  let margins = controllerMargins(controller, left, right)
  if let regions {
    return exact_session_update_controller_regions(
      session, id, sample, margins, keyboard, regions)
  }
  return exact_session_update_controller(session, id, sample, margins, keyboard)
}

@inline(__always) func usesOwnerKeyboard<T: UIView>(_: T) -> Bool { false }
@inline(__always) private func ownerRegions<T: UIView>(_: T, _: UIView) -> ExactLayoutRegions? {
  nil
}

@inline(__always) func watchOwnerEdge<T: UIView>(_: T, changed: @escaping @MainActor () -> Void) {}
