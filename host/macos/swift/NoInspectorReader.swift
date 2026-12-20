struct MacInspectorReader {
  func moved(_ clip: NSClipView) {}
  func beforeInsetChange(_ scroll: SceneScrollView, to inset: NSEdgeInsets?) {}
  func beforeResize(_ scroll: SceneScrollView) -> CGFloat? { nil }
  func recover(_ scroll: SceneScrollView, from previous: CGFloat? = nil) -> CGFloat? { nil }
  func afterResize(_ clip: NSClipView, shift: CGFloat) -> CGFloat? { nil }
}
