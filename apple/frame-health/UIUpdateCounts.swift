struct UIUpdateCounts {
  private(set) var updates = 0
  private(set) var late = 0
  private var lastWasLate = false
  var observerSeconds = 0.0

  mutating func commit(at finish: Double, deadline: Double, lowLatency: Bool) {
    if lowLatency {
      // A second commit replaces the first verdict for this update.
      guard updates > 0 else { return }
      if lastWasLate { late -= 1 }
    } else {
      updates += 1
    }
    lastWasLate = finish > deadline
    if lastWasLate { late += 1 }
  }

  var observerMicroseconds: Int { Int((observerSeconds * 1_000_000).rounded()) }

  var report: String {
    """
    {"source":"ui-update","updates":\(updates),"lateUpdates":\(late),"observer_us":\(observerMicroseconds)}
    """
  }
}
