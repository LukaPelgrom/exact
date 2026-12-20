import AppKit

@MainActor final class MacHistoryInput {
  private var cancelTracking: (() -> Void)?

  func cancel() {
    cancelTracking?()
    cancelTracking = nil
  }

  func begin(_ event: NSEvent, _ send: @escaping (String) -> Void) -> Bool {
    guard event.hasPreciseScrollingDeltas, NSEvent.isSwipeTrackingFromScrollEventsEnabled,
      event.phase == .began || event.phase == .changed
    else { return false }
    cancel()
    let back = event.scrollingDeltaX > 0
    var last: CGFloat?
    var stopped = false
    func report(_ phase: String, _ amount: CGFloat) {
      if last == nil && phase != "began" { report("began", amount) }
      if phase == "began" && last != nil || phase == "changed" && last == amount { return }
      last = amount
      send("\(amount),\(phase),\(back ? "back" : "forward")")
    }
    cancelTracking = {
      stopped = true
      report("cancelled", 0)
    }
    event.trackSwipeEvent(
      options: [.lockDirection, .clampGestureAmount],
      dampenAmountThresholdMin: back ? 0 : -1, max: back ? 1 : 0
    ) { [weak self] amount, phase, complete, stop in
      guard let self, !stopped else {
        stop.pointee = true
        return
      }
      // AppKit keeps sending animation frames after the physical release.
      let progress = max(0, min(1, back ? amount : -amount))
      if phase == .cancelled || phase == .ended || complete {
        stopped = true
        report(phase == .ended && progress > 0 ? "ended" : "cancelled", progress)
        self.cancelTracking = nil
      } else if phase == .began || phase == .changed {
        report(phase == .began ? "began" : "changed", progress)
      }
    }
    return true
  }
}
