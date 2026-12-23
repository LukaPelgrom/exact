import UIKit

// Links.swift checks this type when deciding which recognizers belong to Exact.
final class ExactReorderRecognizer: UIGestureRecognizer {}

struct ReorderState {
  var isEmpty: Bool { true }
}

extension GestureSessionHost {
  func tickReorder(_ now: Double) -> Bool { false }
  func applyReorderVisuals(now: Double) -> Bool { false }
  func closeReorder() {}
  func rejectReorderHold() {}
  func resetGrip(on view: UIView) {}
  func syncGrips(in sv: SessionView) {}
}
