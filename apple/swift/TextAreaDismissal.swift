import UIKit

@MainActor func syncTextAreaDismissal(_ area: SceneTextArea, reset: Bool) {
  let row: ExactSceneScrollExtent? =
    reset ? nil : area.textInputHost?.snapshot?.row(UInt32(clamping: area.tag), .scrollextent)
  applyKeyboardDismissal(area, row)
}

@MainActor func needsDismissalPan(_ area: SceneTextArea) -> Bool {
  area.keyboardDismissMode != .none
}
