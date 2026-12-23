import UIKit

class LinkFeedbackControl: UIControl {
  var dimsLink = false {
    didSet {
      if oldValue && !dimsLink { layer.removeAnimation(forKey: "exact.link") }
    }
  }
  override var isHighlighted: Bool {
    didSet {
      guard dimsLink else { return }
      let now = layer.convertTime(CACurrentMediaTime(), from: nil)
      let fade = CABasicAnimation(keyPath: "opacity")
      fade.isAdditive = true
      fade.fromValue = -0.35 * layer.opacity
      if isHighlighted {
        fade.toValue = fade.fromValue
        fade.beginTime = now
        fade.duration = .greatestFiniteMagnitude
      } else if oldValue, let hold = layer.animation(forKey: "exact.link") {
        // A scroller can deliver down and up together.
        fade.toValue = 0
        fade.beginTime = max(now, hold.beginTime + 0.1)
        fade.fillMode = .backwards
        fade.duration = 0.2
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
      } else {
        return layer.removeAnimation(forKey: "exact.link")
      }
      layer.add(fade, forKey: "exact.link")
    }
  }
  override func cancelTracking(with event: UIEvent?) {
    super.cancelTracking(with: event)
    if dimsLink { layer.removeAnimation(forKey: "exact.link") }
  }
}
