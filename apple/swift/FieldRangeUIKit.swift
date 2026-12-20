import UIKit

extension SessionView {
  func selectRange(_ words: ArraySlice<(UInt32, UInt32)>) {
    guard words.lazy.map({ $0.0 }).elementsEqual(67...73), words.last?.1 == 0 else { return }
    let i = words.startIndex
    let id = words[i].1
    guard snapshot?.header.revision == (UInt64(words[i + 2].1) | UInt64(words[i + 3].1) << 32),
      snapshot?.node(id)?.generation == words[i + 1].1,
      let field = views[id] as? any TextInputView, field.isFirstResponder,
      field.markedTextRange == nil, focusEditor(id)
    else { return }
    let text = field.textInputText as NSString
    func point(_ offset: UInt32) -> UITextPosition? {
      var n = min(Int(offset), text.length)
      if n > 0 && n < text.length && UTF16.isTrailSurrogate(text.character(at: n)) { n -= 1 }
      return field.position(from: field.beginningOfDocument, offset: n)
    }
    let end = words[i + 5].1
    guard let a = point(min(words[i + 4].1, end)), let b = point(end) else { return }
    if let range = field.textRange(from: a, to: b) { field.selectedTextRange = range }
  }
}
