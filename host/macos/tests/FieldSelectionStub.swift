final class MacFieldSelection {
  var onChange: (() -> Void)?
  func selectionChanged() { onChange?() }
  func focus(_ host: SessionView?, _ id: UInt32, _ field: NSView, _ editor: NSTextView?) {}
  func refresh() {}
  func reset() {}
}
