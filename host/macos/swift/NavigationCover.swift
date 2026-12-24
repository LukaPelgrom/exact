@MainActor func macHeaderCovered(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  let cover: ExactSceneCovered? = snapshot.row(id, .covered)
  return (cover?.whole ?? 0) != 0
}

@MainActor func restoreMacCovers(
  _ host: SessionView, _ snapshot: Snapshot, _ revision: Revision, _ inertRoots: inout [UInt32]
) {
  // Only lift a cover that hid this view. Placement reapplies zero scale.
  func uncover(_ id: UInt32) {
    if let view = host.views[id], view.isHidden, macHeaderCovered(snapshot, id) {
      view.isHidden = false
    }
  }
  if revision.header.whole != 0 {
    for id in host.views.keys { uncover(id) }
  } else {
    for row in revision.covered {
      if row.whole == 0 { uncover(row.node) }
      inertRoots.append(row.node)
    }
    for removal in revision.removals where removal.table == SceneTable.covered.rawValue {
      let id = UInt32(truncatingIfNeeded: removal.key)
      uncover(id)
      inertRoots.append(id)
    }
  }
}

extension MacToolbarHost {
  // The native header covers the authored button. Only its own cover
  // is expected. Keep the disabled and inert checks on the route to it.
  func bindBack(_ chrome: ExactSceneChrome, in snapshot: Snapshot, dialogOpen: Bool) {
    let id = chrome.back
    var at = Int64(id)
    var enabled = !dialogOpen
    while let key = UInt32(exactly: at), let node = snapshot.node(key) {
      if node.flags & SceneFlag.authoredInert != 0 { enabled = false }
      if key == id {
        let flags = SceneFlag.pressable | SceneFlag.disabled
        enabled = enabled && node.flags & flags == SceneFlag.pressable
      }
      if key == chrome.header {
        let parent = UInt32(exactly: snapshot.parent(key))
        let explicit: ExactSceneLabel? = snapshot.row(id, .label)
        let label = explicit == nil ? "" : snapshot.name(id)
        backLabel = label.allSatisfy(\.isWhitespace) ? nil : label
        back = (id, enabled && parent.map { !snapshot.inert($0) } == true)
        return
      }
      if key == chrome.node { break }
      at = snapshot.parent(key)
    }
    back = nil
  }
}
