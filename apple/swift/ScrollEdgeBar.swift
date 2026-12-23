import UIKit

@available(iOS 26.0, *)
@MainActor private final class ScrollEdgeBars {
  static let key = unsafeBitCast(ScrollEdgeBars.self, to: UnsafeRawPointer.self)
  var links: [UInt32: UIScrollEdgeElementContainerInteraction] = [:]

  func update(_ scene: Snapshot, _ id: UInt32) {
    let data = stringBytes {
      exact_snapshot_side_text(scene.raw, SceneTable.hatch.rawValue, UInt64(id), $0)
    }
    let prefix = "scroll-edge-bar\0"
    let edges: [String: UIRectEdge] = [
      "top": .top, "bottom": .bottom, "left": .left, "right": .right,
    ]
    guard data.hasPrefix(prefix),
      let settings = try? JSONDecoder().decode(
        [String: String].self, from: Data(data.dropFirst(prefix.count).utf8)),
      let name = settings["edge"], let edge = edges[name]
    else {
      if let old = links.removeValue(forKey: id) { old.view?.removeInteraction(old) }
      return
    }
    let link = links[id] ?? UIScrollEdgeElementContainerInteraction()
    if link.edge != edge { link.edge = edge }
    links[id] = link
  }

  func bind(_ host: SessionView, _ scene: Snapshot) {
    for (id, link) in links {
      let live = scene.row(id, .hatch) as ExactSceneHatch?
      guard live != nil, let bar = host.views[id],
        let page = sequence(first: bar, next: { $0.superview }).first(where: { $0 is SceneContent }
        ),
        let chrome = scene.row(UInt32(clamping: page.tag), .chrome) as ExactSceneChrome?,
        chrome.scroll != 0, let scroll = host.views[chrome.scroll] as? UIScrollView,
        scroll.isDescendant(of: page), !bar.isDescendant(of: scroll)
      else {
        link.view?.removeInteraction(link)
        if live == nil { links[id] = nil }
        continue
      }
      if link.scrollView !== scroll { link.scrollView = scroll }
      if link.view !== bar { bar.addInteraction(link) }
    }
  }
}

@MainActor
func syncScrollEdgeBars(_ host: SessionView, _ revision: Revision, _ changed: Bool) {
  guard #available(iOS 26.0, *), let scene = host.snapshot,
    changed || !revision.hatches.isEmpty
      || revision.removals.contains(where: { $0.table == SceneTable.hatch.rawValue })
  else { return }
  let key = ScrollEdgeBars.key
  let current = objc_getAssociatedObject(host, key) as? ScrollEdgeBars
  guard current != nil || !revision.hatches.isEmpty else { return }
  let state = current ?? ScrollEdgeBars()
  for row in revision.hatches { state.update(scene, row.node) }
  state.bind(host, scene)
  if current == nil && !state.links.isEmpty {
    objc_setAssociatedObject(host, key, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
}
