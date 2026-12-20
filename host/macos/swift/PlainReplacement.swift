extension TextReplacement {
  @MainActor func replaceSaved(_ host: SessionView, _ field: NSView) -> Bool { false }
  @MainActor func replaceFocused(_ host: SessionView, _ field: NSView, _ editor: NSTextView) {
    apply(to: editor)
  }
}
