import UIKit

class PanSelection: ScrollPolicyPan {
  private weak var input: UITextInput?
  var selecting: Bool { input?.selectedTextRange?.isEmpty == false }

  func captureSelection(at hit: UIView?) {
    input = hit.flatMap {
      let handle = view
      let chain = sequence(first: $0, next: \.superview).lazy.prefix { $0 !== handle }
      guard let target = chain.first(where: { $0 is UITextInput }) else { return nil }
      if let text = target as? UITextView {
        return text.isSelectable && !text.isEditable ? text : nil
      }
      let readOnly = target.interactions.contains {
        ($0 as? UITextInteraction)?.textInteractionMode == .nonEditable
      }
      return readOnly ? target as? UITextInput : nil
    }
  }
}
