import UIKit

/// Opt-in UIKit element hatch provider protocol (`LLP 1075.003.000`, `P9`).
/// Compiled alongside `modules/apple/*.swift` so legacy modules serving both
/// custom views and element hatches remain valid even when no hatch is active.
@MainActor
protocol ExactHatchProvider: AnyObject {
  func updateHatch(_ name: String, view: UIView, data: [String: String])
  func frameHatch(_ name: String, view: UIView, previous: CGRect)
  func endHatch(_ name: String, view: UIView)
}

extension ExactHatchProvider {
  func frameHatch(_ name: String, view: UIView, previous: CGRect) {}
  func endHatch(_ name: String, view: UIView) {}
}
