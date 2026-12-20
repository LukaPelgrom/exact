import UIKit

// A route's own item follows its visit. The title and the nominated
// content scroll view stay with the normal navigation projection.
@MainActor
func syncRouteBarSettings(_ host: SessionView, _ revision: Revision, _ moved: Bool) {
  guard #available(iOS 27.0, *), let scene = host.snapshot else { return }
  func apply(_ node: UInt32) {
    guard let entry = host.entryByNode[node], let controller = host.controllers[entry.visit],
      let _: ExactSceneNativeViewData = scene.row(node, .nativeviewdata)
    else { return }
    let payload = stringBytes {
      exact_snapshot_side_text(scene.raw, SceneTable.nativeviewdata.rawValue, UInt64(node), $0)
    }
    let prefix = "navigation-bar\0"
    guard payload.hasPrefix(prefix),
      let settings = try? JSONDecoder().decode(
        NavigationBarSettings.self, from: Data(payload.dropFirst(prefix.count).utf8))
    else { return }
    settings.apply(to: controller.navigationItem)
  }
  if moved {
    for node in host.entryByNode.keys { apply(node) }
  } else {
    for row in revision.native_views { apply(row.node) }
  }
}
