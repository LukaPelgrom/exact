import AppKit
import QuartzCore

/// Virtualized list row subtree view recycling driven by `revision.replaces` (`LLP 1251.000`,
/// `LLP 1252` Slice 1b). Disabled automatically while VoiceOver or Switch Control is active
/// (`Exact2 Trap 9`), and bumps a monotonic `incarnation` on every adopted view so stale async
/// callbacks never act on the entering row.
typealias MacRowRecyclePlan = [(old: UInt32, new: UInt32)]
typealias MacRecycledViews = [(new: UInt32, view: NSView)]

private struct MacRowShape: Hashable {
  let kind: UInt32
  let tier: SceneTier
  let flags: UInt32

  init?(_ row: ExactSceneNode) {
    guard let type = SceneKind(rawValue: row.kind), type != .field else { return nil }
    (kind, tier) = (row.kind, type.tier(row.flags))
    flags =
      row.flags
      & (SceneFlag.pressable | SceneFlag.scrolls | SceneFlag.nativeHover | SceneFlag.fieldMultiline)
  }
}

extension SessionView {
  func prepareMacRowRecycle(_ snapshot: Snapshot, _ revision: Revision, _ removed: [UInt32])
    -> MacRowRecyclePlan
  {
    let pairs = revision.replaces
    guard !pairs.isEmpty, !removed.isEmpty, revision.header.whole == 0, rowRecycleAllowed
    else { return [] }
    return macRowRecyclePlan(
      revision.nodes, revision.children, pairs, removed, node: snapshot.node,
      withOldChildren: snapshot.withChildren)
  }

  func macRowRecyclePlan(
    _ nodes: UnsafeBufferPointer<ExactSceneNode>, _ children: UnsafeBufferPointer<UInt32>,
    _ pairs: UnsafeBufferPointer<ExactSceneReplace>, _ removed: [UInt32],
    node: (UInt32) -> ExactSceneNode?,
    withOldChildren: (UInt32, (UnsafeBufferPointer<UInt32>) -> Void) -> Void
  ) -> MacRowRecyclePlan {
    let gone = Set(removed)
    var rows: [UInt32: Int] = [:]
    rows.reserveCapacity(nodes.count)
    for idx in nodes.indices where rows.updateValue(idx, forKey: nodes[idx].node) != nil {
      return []
    }
    let cap = min(gone.count, rows.count)
    var (seenOld, seenNew) = (Set<UInt32>(minimumCapacity: cap), Set<UInt32>(minimumCapacity: cap))
    var result: MacRowRecyclePlan = []
    result.reserveCapacity(cap)
    var scratch: [UInt32] = []
    scratch.reserveCapacity(32)

    func departing(_ id: UInt32) -> MacRowShape? {
      guard gone.contains(id), !seenOld.contains(id), let n = node(id) else { return nil }
      return MacRowShape(n)
    }

    func entering(_ id: UInt32) -> (ExactSceneNode, MacRowShape)? {
      guard !seenNew.contains(id), let idx = rows[id] else { return nil }
      let n = nodes[idx]
      guard let shape = MacRowShape(n) else { return nil }
      if let held = node(id), !(gone.contains(id) && held.generation != n.generation) { return nil }
      return (n, shape)
    }

    func adopt(_ old: UInt32, _ new: ExactSceneNode) {
      let start = Int(new.children_offset)
      let end = start + Int(new.children_count)
      guard end <= children.count else { return }
      seenOld.insert(old)
      seenNew.insert(new.node)
      result.append((old, new.node))
      guard start < end else { return }
      // Nested matches append their children after the current sibling range.
      let base = scratch.count
      withOldChildren(old) { scratch.append(contentsOf: $0) }
      let count = scratch.count - base
      defer { scratch.removeLast(count) }
      var (cursor, indexed) = (0, false)
      var positions: [MacRowShape: [Int]] = [:]
      for id in children[start..<end] {
        guard cursor < count else { break }
        guard let (child, shape) = entering(id) else { continue }
        if !indexed {
          let prev = scratch[base + cursor]
          if departing(prev) == shape {
            adopt(prev, child)
            cursor += 1
            continue
          }
          // Index only mismatched siblings and pop them in order.
          for i in (cursor..<count).reversed() {
            if let key = departing(scratch[base + i]) { positions[key, default: []].append(i) }
          }
          indexed = true
        }
        while let i = positions[shape]?.popLast() {
          let prev = scratch[base + i]
          if i >= cursor && !seenOld.contains(prev) {
            adopt(prev, child)
            cursor = i + 1
            break
          }
        }
      }
    }

    for pair in pairs {
      if let (row, shape) = entering(pair.node), departing(pair.from) == shape {
        adopt(pair.from, row)
      }
    }
    return result
  }

  func detachMacRecycledViews(_ plan: MacRowRecyclePlan) -> MacRecycledViews {
    guard !plan.isEmpty else { return [] }
    var detached: MacRecycledViews = []
    detached.reserveCapacity(plan.count)
    for (old, new) in plan {
      if hoveredNode == old { hoveredNode = nil }
      if fieldFocus?.node == old { fieldFocus = nil }
      guard let view = views.removeValue(forKey: old) else { continue }
      resetRecycledMacView(view, oldId: old, newId: new)
      detached.append((new, view))
    }
    return detached
  }

  func adoptMacRecycledViews(_ detached: MacRecycledViews) {
    for (new, view) in detached { views[new] = view }
    recycledViewCount += detached.count
  }

  private func resetRecycledMacView(_ view: NSView, oldId: UInt32, newId: UInt32) {
    MacTransitions.reset(view)
    if view.alphaValue != 1 { view.alphaValue = 1 }
    if view.isHidden { view.isHidden = false }
    switch view {
    case let box as SceneBoxView: box.resetForRecycle(newId: newId)
    case let text as SceneTextView: text.resetForRecycle(live: true)
    case _ where isMacGlyphTextView(view): resetRecycledMacGlyphText(view, snapshot, newId)
    case _ where isMacImageView(view): resetRecycledMacImage(view, newId: newId, in: snapshot)
    case _ where isMacVectorView(view): resetRecycledMacVector(view)
    case _ where isMacVideoView(view): resetRecycledMacVideo(view, newId: newId)
    case let scroll as SceneScrollView:
      scroll.resetForRecycle(oldId: oldId, newId: newId, host: self)
    default:
      // Only the container changes identity. Drop the child and invalidate its callbacks.
      retireMacNativeView(view)
      // The typed resets above clear appearance and accessibility on direct reuse too.
      view.appearance = nil
      view.setAccessibilityIdentifier("")
      resetRecycledMacFormControl(view, newId: newId)
    }
  }
}

struct MacTextImageKey: Hashable {
  let label: MacLabel
  let ink: CGColor
  let size: CGSize
  let scale: CGFloat
  let space: CGColorSpace
  var inlineDark = false, centered = false
}

typealias MacRowImages = MacImageClockCache<MacTextImageKey>

@MainActor func appRowImage(
  _ view: NSView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat, _ space: CGColorSpace,
  _ draw: () -> CGImage?, centered: Bool = false
) -> CGImage? {
  let utf8Count = label.text.utf8.count
  guard utf8Count <= 256 else { return draw() }
  func makeKey() -> MacTextImageKey {
    MacTextImageKey(
      label: label, ink: ink, size: view.bounds.size, scale: scale, space: space,
      inlineDark: label.runs.joined != nil && macViewIsDark(view), centered: centered)
  }
  if macCoreOffMain, !centered, let list = view.enclosingScrollView as? SceneScrollView {
    guard utf8Count <= 64 else { return draw() }
    let images = list.rowImages ?? MacRowImages(active: list.isLiveScrolling)
    if list.rowImages == nil { list.rowImages = images }
    return images.image(
      for: makeKey(), allowPreview: scale >= 2,
      admitLarge: list.isLiveScrolling
        || list.contentView.bounds.intersects(view.convert(view.bounds, to: list.contentView)), draw
    )
  }
  guard let host = view.window?.contentView as? SessionView else { return draw() }
  let reports = host.scrollReports
  let images =
    reports.textImages
    ?? MacRowImages(
      entries: 192, bytes: 6 << 20, small: 32 << 10, budget: 6 << 20, maxCost: 640 << 10)
  if reports.textImages == nil { reports.textImages = images }
  return images.image(for: makeKey(), draw)
}
