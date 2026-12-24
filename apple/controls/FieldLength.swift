import UIKit

// UIKit can ask about the first replacement before it installs the mark.
// Keep only the extents outside the edit, never a copy of the field's text.
private struct FieldReplacement {
  static let key = unsafeBitCast(FieldReplacement.self, to: UnsafeRawPointer.self)
  let start: Int
  let tail: Int
  let removed: Int
  var observer: CFRunLoopObserver?
  var correcting = false
}

extension SessionView {
  func acceptFieldLength(_ input: TextInputView, _ proposal: (NSRange, String)?) -> Bool {
    let id = UInt32(clamping: input.tag)
    let key = FieldReplacement.key
    let edit = objc_getAssociatedObject(input, key) as? FieldReplacement
    if edit?.correcting == true { return proposal != nil }
    func remember(_ change: FieldReplacement?) { rememberReplacement(input, change) }
    let row: ExactSceneFieldHints? = snapshot?.row(id, .fieldhints)
    let limit = Int(row?.max_length_plus_one ?? 0) - 1
    guard limit >= 0 else {
      if edit != nil { remember(nil) }
      return true
    }
    if let (range, text) = proposal {
      // Unmark and the following space can arrive in the same turn.
      var range = range
      if edit?.observer != nil, input.textInputText.utf16.count > limit {
        textInputDidEdit(input)
        range = input.textInputSelection ?? range
      }
      let start = range.location
      let tail = input.textInputText.utf16.count - NSMaxRange(range)
      if !text.isEmpty && start + tail + text.utf16.count > limit {
        remember(FieldReplacement(start: start, tail: tail, removed: range.length))
      } else if edit != nil {
        remember(nil)
      }
      return true
    }
    if let mark = input.markedTextRange {
      let start = input.offset(from: input.beginningOfDocument, to: mark.start)
      let tail = input.offset(from: mark.end, to: input.endOfDocument)
      // Removing a mark alone may produce neither a change nor a selection callback.
      let generation = snapshot?.node(id)?.generation
      let observer = CFRunLoopObserverCreateWithHandler(
        nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 0
      ) { [weak self, weak input] observer, _ in
        if let self, let input, self.views[id] === input,
          self.snapshot?.node(id)?.generation == generation
        {
          guard input.markedTextRange == nil else { return }
          self.textInputDidEdit(input)
        }
        CFRunLoopObserverInvalidate(observer)
      }
      remember(FieldReplacement(start: start, tail: tail, removed: 0, observer: observer))
      CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
      return true
    }
    guard var edit else { return true }
    defer { remember(nil) }
    let value = input.textInputText as NSString
    let end = value.length - edit.tail
    var cut = max(edit.start, limit - edit.tail)
    guard cut < end else { return true }
    if cut > edit.start && (0xDC00...0xDFFF).contains(value.character(at: cut)) { cut -= 1 }
    guard let range = input.textInputRange(NSRange(location: cut, length: end - cut)) else {
      return false
    }
    edit.correcting = true
    remember(edit)
    input.replace(range, withText: "")
    return edit.observer != nil || edit.removed > 0 || cut > edit.start
  }

  private func rememberReplacement(_ input: TextInputView, _ change: FieldReplacement?) {
    let key = FieldReplacement.key
    let edit = objc_getAssociatedObject(input, key) as? FieldReplacement
    edit?.observer.map(CFRunLoopObserverInvalidate)
    objc_setAssociatedObject(input, key, change, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  // Return or the end of editing can come before the run loop settles an unmarked composition.
  func settleFieldLength(_ input: TextInputView) {
    let edit = objc_getAssociatedObject(input, FieldReplacement.key) as? FieldReplacement
    guard edit?.observer != nil, input.markedTextRange == nil,
      let node = snapshot?.node(UInt32(clamping: input.tag))
    else { return }
    // The change event reads the field. An input handler needs the corrected text.
    if textInputIsChangeOnly(node.flags) {
      _ = acceptFieldLength(input, nil)
    } else {
      textInputDidEdit(input)
    }
  }

  // The limit does not apply to a value that the app assigns.
  func forgetFieldLength(_ input: TextInputView) { rememberReplacement(input, nil) }
}
