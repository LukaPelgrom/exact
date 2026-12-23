// A recycled ancestor can still enclose its new glass group. Order its
// retained row first even when the group's spacing and effect are unchanged.
@MainActor func noteGlassContainerMove(_ snapshot: Snapshot, _ id: UInt32, _ moving: inout Bool) {
  if !moving && snapshot.childCount(id) > 0 { moving = true }
}
