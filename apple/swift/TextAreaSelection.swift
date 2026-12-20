import UIKit

@MainActor final class TextAreaSelections {
  private var revision: UInt64 = 0

  func observe(_ area: SceneTextArea) {
    let id = UInt32(clamping: area.tag)
    guard let host = area.textInputHost, area.isFirstResponder, area.markedTextRange == nil,
      let scene = host.snapshot, let node = scene.node(id),
      let hints: ExactSceneFieldHints = scene.row(id, .fieldhints), hints.selection_change != 0
    else { return }
    let generation = node.generation
    let range = area.selectedRange
    revision += 1
    // UIKit can report selection before the edit delegate publishes the new value.
    DispatchQueue.main.async { [weak host, weak area, revision] in
      guard let host, let area, host.textAreaSelections.revision == revision,
        host.views[id] === area, area.isFirstResponder, area.markedTextRange == nil,
        area.selectedRange == range, range.location != NSNotFound,
        let scene = host.snapshot, let current = scene.node(id), current.generation == generation,
        current.flags & SceneFlag.disabled == 0, !scene.fieldInert(id),
        let hints: ExactSceneFieldHints = scene.row(id, .fieldhints), hints.selection_change != 0,
        let target = scene.nativeTarget(id)
      else { return }
      let record = "\(range.location) \(NSMaxRange(range)) none change\n\(area.textInputText)"
      host.nativeInput(target, .selectionchange, request: revision, value: record)
    }
  }
}
