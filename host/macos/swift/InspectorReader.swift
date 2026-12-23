// A sheet can be sized to the whole window before the split gets its column.
// Keep only travel that AppKit removed from the named inspector list.
struct MacInspectorReader {
  private var held:
    (route: UInt32, visit: UInt64, generation: UInt32, distance: CGFloat, expected: CGFloat)?

  // AppKit rounds the clip and document edges separately. At the limit
  // they can differ by one backing pixel, even at fractional page zoom.
  @MainActor private func matches(_ clip: NSClipView, _ delta: CGFloat, pixels: CGFloat = 1) -> Bool
  {
    delta == 0 || abs(delta) <= (pixels + 1e-6) * clip.scrollPixel
  }

  @MainActor mutating func moved(_ clip: NSClipView) {
    guard let held else { return }
    if !matches(clip, clip.scrollPosition.y - held.expected, pixels: 0.5) { self.held = nil }
  }

  // Removing both insets is the most travel the clip can lose at fixed size.
  @MainActor mutating func beforeInsetChange(_ scroll: SceneScrollView, to inset: NSEdgeInsets?) {
    guard held == nil, !scroll.isLiveScrolling else { return }
    let clip = scroll.contentView
    let current = clip.contentInsets
    let band = current.top + current.bottom
    guard band > 0 else { return }
    if let inset, inset.top + inset.bottom >= band { return }
    let metrics = clip.scrollMetrics(insets: current)
    let y = metrics.position.y
    guard y > 0, y + band >= metrics.range.height else { return }
    let next = inset ?? scroll.scrollClearance
    let loss = band - (next.top + next.bottom)
    if loss > 0, y + loss >= metrics.range.height { _ = beforeResize(scroll) }
  }

  @MainActor mutating func beforeResize(_ scroll: SceneScrollView, leaving: Bool = false)
    -> CGFloat?
  {
    let prior = held
    held = nil
    let clip = scroll.contentView
    let distance = clip.scrollPosition.y
    guard !scroll.isLiveScrolling, prior != nil || distance > 0,
      let snapshot = scroll.host?.snapshot,
      let entry = snapshot.entries.first(where: { entry in
        guard entry.presentation == ScenePresentation.inspector.rawValue || entry.modal_group != 0,
          let chrome: ExactSceneChrome = snapshot.row(entry.node, .chrome)
        else { return false }
        return chrome.scroll == scroll.nodeId
      }),
      let generation = snapshot.node(scroll.nodeId)?.generation,
      clip.animator().bounds.minY == clip.bounds.minY
    else { return nil }
    let limit = clip.scrollRange.height
    let saved = prior.flatMap { reader in
      reader.visit == entry.visit && reader.generation == generation
        && matches(clip, distance - min(reader.expected, limit)) ? reader.distance : nil
    }
    guard leaving || entry.presentation == ScenePresentation.inspector.rawValue else {
      return saved
    }
    let y = saved ?? min(distance, limit)
    guard y > 0 else { return saved }
    held = (entry.node, entry.visit, generation, y, min(distance, limit))
    // Placement can still count both native clearance and new padding.
    // Keep the current row until navigation supplies the final range.
    return saved == nil ? nil : distance
  }

  @MainActor mutating func afterResize(_ clip: NSClipView, shift: CGFloat) -> CGFloat? {
    held?.distance += shift
    guard let held else { return nil }
    let y = clip.scrollPosition.y
    let shortfall = max(held.distance - clip.scrollRange.height, abs(y - held.distance))
    if matches(clip, shortfall, pixels: 0.5) {
      self.held = nil
      return nil
    }
    self.held?.expected = y
    return y
  }

  // An inset can expose travel without a width change. AppKit can keep the
  // old origin or constrain it to the new end. Any other position is a move.
  @MainActor mutating func recover(_ scroll: SceneScrollView, from previous: CGFloat? = nil)
    -> CGFloat?
  {
    guard let held else { return nil }
    let clip = scroll.contentView
    let limit = clip.scrollRange.height
    let next = min(limit, held.distance)
    guard previous != nil || next != held.expected else { return nil }
    let y = previous ?? clip.scrollPosition.y
    guard !scroll.isLiveScrolling, matches(clip, min(abs(y - held.expected), abs(y - limit))),
      clip.animator().bounds.minY == clip.bounds.minY
    else {
      self.held = nil
      return nil
    }
    // A larger bottom inset can arrive before the pane sheds its old
    // top inset. The extra travel between those samples is temporary.
    if next > held.expected, scroll.host?.routeOwners.topInsetChanged(held.route) == true {
      return held.expected
    }
    self.held?.expected = next
    return next
  }
}

// Removing the pane can withdraw its safe area before the sheet gets a width.
@MainActor func saveMacInspectorReader(_ host: SessionView, _ id: ExactContentOwnerId) {
  guard let snapshot = host.snapshot, snapshot.node(id.node)?.generation == id.generation,
    let chrome: ExactSceneChrome = snapshot.row(id.node, .chrome),
    let scroll = host.views[chrome.scroll] as? SceneScrollView
  else { return }
  _ = scroll.inspectorReader.beforeResize(scroll, leaving: true)
}
