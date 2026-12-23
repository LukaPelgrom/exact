import UIKit

// Custom containers forward to UIKit's own tab and navigation controllers.
class WindowScreen: LaunchScreen {
  @available(iOS 27.1, *)
  override var childForPreferredVerticalBarBehavior: UIViewController? {
    children.first { $0 is UITabBarController } ?? children.first { $0 is UINavigationController }
  }
}

@MainActor func makeTabSlot(_ host: SessionView) -> UIViewController { RouteTabSlot() }

private final class RouteTabSlot: UIViewController {
  @available(iOS 27.1, *)
  override var childForPreferredVerticalBarBehavior: UIViewController? { children.first }
}

@MainActor func makeRoutePage(_ host: SessionView) -> UIViewController { RoutePage() }

private final class RoutePage: UIViewController {
  // nil means the visit has no bar settings to restore.
  private var verticalDisabled: Bool?

  @available(iOS 27.1, *)
  override var preferredVerticalBarBehavior: UIVerticalBarBehavior {
    verticalDisabled == true ? .disabled : super.preferredVerticalBarBehavior
  }

  private static let edges: [Substring: UIRectEdge] = [
    "top": .top, "bottom": .bottom, "left": .left, "right": .right, "all": .all,
  ]

  func install(_ settings: ArrangementSettings?) {
    guard settings != nil || verticalDisabled != nil else { return }
    let wasDisabled = verticalDisabled == true
    verticalDisabled = settings.map { $0.vertical == "disabled" }
    let bar = settings ?? ArrangementSettings()
    let edges =
      bar.extended?.split(separator: " ").reduce(UIRectEdge()) {
        $0.union(Self.edges[$1] ?? [])
      } ?? .all
    let opaque = bar.underOpaque == "true"
    if edgesForExtendedLayout != edges || extendedLayoutIncludesOpaqueBars != opaque {
      edgesForExtendedLayout = edges
      extendedLayoutIncludesOpaqueBars = opaque
      navigationController?.viewIfLoaded?.setNeedsLayout()
    }
    if #available(iOS 27.0, *) { bar.apply(to: navigationItem) }
    guard #available(iOS 27.1, *) else { return }
    let preference: UIVerticalBarCompressionBehavior =
      switch bar.compression {
      case "prefers-bar-items": .prefersBarItems
      case "prefers-tab-bar": .prefersTabBar
      default: .automatic
      }
    if navigationItem.verticalBarCompressionBehavior != preference {
      navigationItem.verticalBarCompressionBehavior = preference
    }
    if wasDisabled != (verticalDisabled == true) { setNeedsUpdateOfVerticalBarConfiguration() }
  }
}

// A route's own item follows its visit. The title and the nominated
// content scroll view stay with the normal navigation projection.
@MainActor
func syncRouteBarSettings(_ host: SessionView, _ revision: Revision, _ moved: Bool) {
  guard let scene = host.snapshot else { return }
  func apply(_ node: UInt32) {
    guard let entry = host.entryByNode[node], let page = host.controllers[entry.visit] as? RoutePage
    else { return }
    let payload = stringBytes {
      exact_snapshot_side_text(scene.raw, SceneTable.nativeviewdata.rawValue, UInt64(node), $0)
    }
    page.install(ArrangementSettings.decode(payload, prefix: "navigation-bar\0"))
  }
  if moved {
    for node in host.entryByNode.keys { apply(node) }
  } else {
    for row in revision.native_views { apply(row.node) }
    for row in revision.removals where row.table == SceneTable.nativeviewdata.rawValue {
      apply(UInt32(truncatingIfNeeded: row.key))
    }
  }
}
