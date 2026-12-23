@MainActor func noteMountMove(
  _ host: SessionView, _ child: UInt32, _ parent: Int64, _ moving: inout Bool
) {
  guard !moving else { return }
  // A negative parent denotes either a new child or a former root.
  if parent >= 0 || host.mountedRoots.first == child {
    moving = true
  } else if host.mountedRoots.count > 1 {
    moving = host.snapshot?.node(child) != nil
  }
}
@MainActor func movingMountRoots(
  _ host: SessionView, _ ids: [UInt32], _ moving: Bool, _ movingRoot: Bool
) -> [UInt32] {
  guard moving || movingRoot, let snapshot = host.snapshot else { return ids }
  // A recycled container can still enclose its new parent. Let the usual
  // paint traversal reach each scheduled descendant from its outermost root.
  var covered = [UInt32: Bool]()
  let unique = ids.filter { covered.updateValue(true, forKey: $0) == nil }
  var path = [UInt32]()
  return unique.filter { id in
    var at = snapshot.parent(id)
    while at >= 0, covered[UInt32(at)] == nil {
      path.append(UInt32(at))
      at = snapshot.parent(at)
    }
    let nested = at >= 0 && covered[UInt32(at)] == true
    for ancestor in path { covered[ancestor] = nested }
    path.removeAll(keepingCapacity: true)
    return !nested
  }
}
