import UIKit

extension SessionView {
  func replaceTextCommand(_ words: ArraySlice<(UInt32, UInt32)>) -> Bool {
    var pending: TextReplacement?
    var focused = false
    for (kind, argument) in words {
      TextReplacement.consume(&pending, kind, argument) { edit in
        guard let field = views[edit.node] as? any TextInputView,
          field.markedTextRange == nil, textInputPermitsEdit(field),
          let window,
          (KeyboardHost.firstResponder(in: window) as? UITextInput)?.markedTextRange == nil,
          focusEditor(edit.node), field.isFirstResponder, views[edit.node] === field,
          field.markedTextRange == nil, textInputPermitsEdit(field)
        else { return }
        focused = true
        edit.normalized(singleLine: field is UITextField).apply(to: field)
      }
    }
    return focused
  }
}

extension TextReplacement {
  @MainActor func apply(to field: any TextInputView) {
    guard let selection = field.textInputSelection else { return }
    guard let edit = ranges(in: field.textInputText, selected: selection),
      let target = field.textInputRange(edit.target)
    else { return }
    if let single = field as? UITextField {
      let source = field.textInputText as NSString
      single.text = source.replacingCharacters(in: edit.target, with: text)
      single.textInputHost?.edit(single)
    } else {
      field.replace(target, withText: text)
    }
    if let next = field.textInputRange(edit.selection) { field.selectedTextRange = next }
  }
}
