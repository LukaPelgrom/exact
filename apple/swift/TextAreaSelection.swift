import UIKit

@MainActor func selectionObserver(_ input: TextInputView) -> TextAreaSelections? {
  objc_getAssociatedObject(input, TextAreaSelections.key) as? TextAreaSelections
}

@MainActor final class TextAreaSelections {
  static let key = unsafeBitCast(TextAreaSelections.self, to: UnsafeRawPointer.self)
  private var revision: UInt64 = 0

  func observe(_ input: TextInputView) {
    let id = UInt32(clamping: input.tag)
    guard let host = input.textInputHost, input.isFirstResponder, input.markedTextRange == nil,
      let scene = host.snapshot, let generation = scene.node(id)?.generation,
      let hints: ExactSceneFieldHints = scene.row(id, .fieldhints), hints.editor_events & 1 != 0,
      let range = input.textInputSelection
    else { return }
    // The search bar checks for commits after the main queue drains. Queue its held write first.
    if let field = input as? UITextField, field.delegate !== host, host.composingFields[id] != nil {
      host.textInputDidChangeSelection(field)
    }
    revision += 1
    // UIKit can report selection before the edit delegate publishes the new value.
    DispatchQueue.main.async { [weak host, weak input, revision] in
      guard let host, let input, host.textAreaSelections.revision == revision,
        host.views[id] === input, input.isFirstResponder, input.markedTextRange == nil,
        input.textInputSelection == range,
        let scene = host.snapshot, let current = scene.node(id), current.generation == generation,
        current.flags & SceneFlag.disabled == 0, !scene.fieldInert(id),
        let hints: ExactSceneFieldHints = scene.row(id, .fieldhints), hints.editor_events & 1 != 0,
        let target = scene.nativeTarget(id)
      else { return }
      let text = input.textInputIsSecure ? "" : input.textInputText
      let record = "\(range.location) \(NSMaxRange(range)) none change\n\(text)"
      host.nativeInput(target, .selectionchange, request: revision, value: record)
    }
  }
}
