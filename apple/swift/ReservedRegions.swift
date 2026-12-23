import UIKit

@available(iOS 27.1, *)
@MainActor private final class RegionIDs {
  static let key = unsafeBitCast(RegionIDs.self, to: UnsafeRawPointer.self)
  var ids: [UIView.ReservedRegion.ID: UInt32] = [:]

  func token(_ id: UIView.ReservedRegion.ID) -> UInt32 {
    if let value = ids[id] { return value }
    let value = UInt32(ids.count + 1)
    ids[id] = value
    return value
  }
}

@MainActor func readReserved(_ host: SessionView, _ view: UIView?) -> [LocalRegion]? {
  guard #available(iOS 27.1, *), let view, view.window != nil, wantsReserved(host) else {
    return nil
  }
  let tokens: RegionIDs
  if let saved = objc_getAssociatedObject(host, RegionIDs.key) as? RegionIDs {
    tokens = saved
  } else {
    tokens = RegionIDs()
    objc_setAssociatedObject(host, RegionIDs.key, tokens, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  var rows: [LocalRegion] = []
  for kind in [UIView.ReservedRegion.Kind.division, .occlusion] {
    for item in view.reservedRegions(kind: kind, options: .includeInactive) {
      rows.append(
        LocalRegion(
          id: tokens.token(item.id), division: kind == .division,
          active: item.isActive, frame: item.frame, margins: item.margins))
    }
  }
  return rows
}
