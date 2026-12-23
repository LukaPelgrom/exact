func ordersMaterialChildren(_: SessionView.Type) -> Bool { true }

extension SessionView {
  func previousView(_ view: UIView?, in content: UIView) -> UIView? {
    view ?? glassPressTarget(in: content)
  }
}

@MainActor func orderMaterialMounts(
  _ host: SessionView, _ revision: Revision,
  _ oldChildren: inout [UInt32: [UInt32]], _ moving: inout Bool
) -> Set<Int64> {
  guard revision.header.whole == 0, let snapshot = host.snapshot else { return [] }
  var containers = Set<Int64>()
  func changed(_ id: UInt32) {
    guard snapshot.childCount(id) > 0 else { return }
    // A new mount target has no stable prefix, even if the child IDs match.
    oldChildren[id]?.removeAll()
    containers.insert(Int64(id))
    moving = true
  }
  for row in revision.materials {
    let old: ExactSceneMaterial? = snapshot.row(row.node, .material)
    if old.map({ $0.group != 0 }) != (row.group != 0) { changed(row.node) }
  }
  for row in revision.removals where row.table == SceneTable.material.rawValue {
    changed(UInt32(row.key))
  }
  return containers
}
