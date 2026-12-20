import AppKit

// The window and each list own separate clocks. A hit buys one pass over its slot.
@MainActor final class MacImageClockCache<Key: Hashable> {
  private typealias Slot = (key: Key, image: CGImage, reused: Bool)

  private var indices: [Key: Int] = [:]
  private var slots: [Slot?] = []
  private var vacant: [Int] = []
  private let entryLimit, byteLimit, smallLimit, smallCapacity, maxCost: Int
  private(set) var bytes = 0
  private var smallBytes = 0, next = 0, oldest = 0
  private var recent: [Int] = []
  private var trim: Timer?
  var active: Bool {
    didSet {
      if !active { return scheduleTrim() }
      trim?.invalidate()
      trim = nil
    }
  }

  init(
    active: Bool = false, entries: Int = 128, bytes: Int = 5 << 20,
    small: Int = 64 << 10, budget: Int = 2 << 20, maxCost: Int = 128 << 10
  ) {
    self.active = active
    (entryLimit, byteLimit, smallLimit, smallCapacity, self.maxCost) = (
      entries, bytes, small, budget, maxCost
    )
  }
  deinit { trim?.invalidate() }

  private func scheduleTrim() {
    guard !active, bytes > 0 else { return }
    let delay = 2.5
    if let trim {
      trim.fireDate = Date(timeIntervalSinceNow: delay)
      return
    }
    trim = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self else { return }
        self.trim = nil
        (self.indices, self.slots, self.vacant, self.recent) = ([:], [], [], [])
        (self.bytes, self.smallBytes, self.next, self.oldest) = (0, 0, 0, 0)
      }
    }
  }

  // Remember one-off previews without retaining their text or pixels.
  // A collision can admit a preview early. Only a full key can return pixels.
  private func seenRecently(_ key: Key) -> Bool {
    let fingerprint = key.hashValue
    if recent.contains(fingerprint) { return true }
    if recent.count < 64 {
      recent.append(fingerprint)
    } else {
      recent[oldest] = fingerprint
      oldest = (oldest + 1) % recent.count
    }
    return false
  }

  func image(
    for key: Key, allowPreview: Bool = true, admitLarge: @autoclosure () -> Bool = true,
    _ draw: () -> CGImage?
  ) -> CGImage? {
    if let index = indices[key] {
      slots[index]!.reused = true
      scheduleTrim()
      return slots[index]!.image
    }
    guard let image = draw() else { return nil }
    let cost = image.bytesPerRow * image.height
    guard cost <= maxCost, cost <= byteLimit else { return image }
    // Keep prefetched labels that fit an average slot. Reserve larger
    // entries for the clip unless a live scroll can reveal them at once.
    if cost > smallCapacity / entryLimit && !admitLarge() { return image }
    let small = cost <= smallLimit
    guard small || (allowPreview && seenRecently(key)) else { return image }
    let smallCost = small ? cost : 0

    // A larger image may need several smaller slots to leave. Keep the
    // clock moving across vacant slots and give repeated labels one pass.
    let smallBudget = smallCapacity - smallCost
    guard smallBudget >= 0 else { return image }
    while smallBytes > smallBudget || bytes + cost > byteLimit
      || indices.count >= entryLimit
    {
      let index = next
      next = (next + 1) % slots.count
      guard let old = slots[index] else { continue }
      let oldCost = old.image.bytesPerRow * old.image.height
      if smallBytes > smallBudget && oldCost > smallLimit { continue }
      if old.reused {
        slots[index]!.reused = false
        continue
      }
      bytes -= oldCost
      if oldCost <= smallLimit { smallBytes -= oldCost }
      indices.removeValue(forKey: old.key)
      slots[index] = nil
      vacant.append(index)
    }
    let index = vacant.popLast() ?? slots.count
    if index == slots.count { slots.append(nil) }
    slots[index] = (key, image, false)
    indices[key] = index
    bytes += cost
    smallBytes += smallCost
    scheduleTrim()
    return image
  }
}
