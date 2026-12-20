import Foundation

// Keep a selection when only the decoration or destination changed.
@MainActor func replaceParagraph(
  _ text: NSAttributedString, in storage: NSMutableAttributedString,
  keeping selection: @autoclosure () -> NSRange
) -> NSRange? {
  let sameText = storage.string.utf8.elementsEqual(text.string.utf8)
  if sameText && storage.isEqual(to: text) { return nil }
  let range = sameText ? selection() : NSRange()
  storage.setAttributedString(text)
  return range
}
