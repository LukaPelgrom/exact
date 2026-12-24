import UIKit

extension TextAreaProbeMain {
  static func checkScrolling(_ host: SessionView, _ s: Snapshot, _ area: GrowingTextArea) {
    s.hints[2]!.content_sizing = 1
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(
      !area.isScrollEnabled && !area.alwaysBounceVertical,
      "a fitting composer must leave scrolling to its parent")
    var row = ExactSceneScrollExtent()
    row.node = 2
    row.keyboard_dismissal = 2
    func apply(_ value: ExactSceneScrollExtent?) {
      s.extent = value
      host.fieldFace(2)
      area.layoutIfNeeded()
    }
    apply(row)
    check(
      area.keyboardDismissMode == .interactive && area.alwaysBounceVertical && area.isScrollEnabled,
      "short textarea must accept a dismissal drag")
    apply(nil)
    check(
      area.keyboardDismissMode == .none && !area.alwaysBounceVertical && !area.isScrollEnabled,
      "removing dismissal must restore a fitting composer")
    area.text = Array(repeating: "line", count: 14).joined(separator: "\n")
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(area.isScrollEnabled, "an overflowing composer must scroll to keep its caret visible")
    area.contentOffset.y = 24
    area.text = ""
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(
      !area.isScrollEnabled && area.contentOffset == .zero,
      "a cleared composer must return to its origin")
    s.hints[2]!.content_sizing = 0
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(area.isScrollEnabled, "a fixed textarea keeps native scrolling")

    apply(row)
    check(
      area.keyboardDismissMode == .interactive && area.alwaysBounceVertical,
      "fixed textarea missed its dismissal mode")
    area.textInputResetRecycled()
    check(
      area.keyboardDismissMode == .none && !area.alwaysBounceVertical && area.isScrollEnabled,
      "recycled textarea kept its dismissal mode")
    apply(nil)
  }
}
