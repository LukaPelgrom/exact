import ExactAppModules
import UIKit

import struct ExactModules.CallContext

// Exercise Badge's operation without linking the external cropping framework.
final class CropperModule: ExactModule {
  func edit(context: CallContext, args: LocalCropper_EditArgs) async throws -> Crop {
    try await self.context.present(context) { presenter, reply in
      let picker = UIViewController()
      picker.view.backgroundColor = .systemBackground
      let stack = UIStackView(frame: CGRect(x: 40, y: 80, width: 220, height: 60))
      picker.view.addSubview(stack)
      for title in ["Cancel", "Done"] {
        let value =
          title == "Cancel" ? Crop(token: "", size: "") : Crop(token: "crop", size: "96 px")
        let action = UIAction(title: title) { [weak picker] _ in
          picker?.dismiss(animated: false) { reply.send(value) }
        }
        let button = UIButton(type: .system)
        button.setTitle(title, for: .normal)
        button.accessibilityLabel = title
        button.addAction(action, for: .touchUpInside)
        stack.addArrangedSubview(button)
      }
      presenter.present(picker, animated: false)
      return { [weak picker] in
        picker?.dismiss(animated: false)
        precondition(!reply.send(Crop(token: "late", size: "late")))
      }
    }
  }
}
