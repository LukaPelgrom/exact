import UIKit

enum SceneFlag { static let fieldSubmit: UInt32 = 1 }
@MainActor final class SessionView {
  var snapshot: SessionView? { self }
  func node(_ id: UInt32) -> SessionView? { self }
  var flags = SceneFlag.fieldSubmit
}

extension UITextField {
  @objc func submitFromAccessory() {}
}

private final class PhoneField: UITextField {
  override var traitCollection: UITraitCollection { UITraitCollection(userInterfaceIdiom: .phone) }
  override var isFirstResponder: Bool { true }
}

@main struct PadAccessory {
  @MainActor static func main() {
    let host = SessionView()
    let field = PhoneField()
    let next = CommandLine.arguments.last!
    let done = UIBarButtonItem(barButtonSystemItem: .done, target: nil, action: nil)
    for pad: UIKeyboardType in [.numberPad, .decimalPad] {
      field.keyboardType = pad
      field.textContentType = nil
      field.returnKeyType = .next
      guard host.updateFieldAccessory(field, refreshing: false),
        let toolbar = field.inputAccessoryView as? UIToolbar,
        let button = toolbar.items?.last, button.title == next, button.accessibilityLabel == next,
        button.target === field, button.action == #selector(UITextField.submitFromAccessory)
      else {
        print("missing localized Next")
        return
      }
      field.tintColor = pad == .numberPad ? .systemRed : .systemBlue
      guard !host.updateFieldAccessory(field, refreshing: true),
        toolbar.items?.last === button, toolbar.tintColor == field.tintColor
      else {
        print("unchanged hint replaced Next or lost tint")
        return
      }
      field.returnKeyType = .done
      _ = host.updateFieldAccessory(field, refreshing: true)
      guard field.inputAccessoryView === toolbar, let end = toolbar.items?.last,
        end.title == done.title, end.accessibilityLabel == done.accessibilityLabel,
        end.target === field, end.action == button.action
      else {
        print("missing focused Done")
        return
      }
      field.returnKeyType = .next
      _ = host.updateFieldAccessory(field, refreshing: true)
      guard field.inputAccessoryView === toolbar, toolbar.items?.last?.title == next,
        toolbar.items?.last?.accessibilityLabel == next
      else {
        print("missing focused Next")
        return
      }
      field.textContentType = .oneTimeCode
      _ = host.updateFieldAccessory(field, refreshing: false)
      guard field.inputAccessoryView == nil else {
        print("unexpected OTP toolbar")
        return
      }
    }
    print("accessory-ok")
  }
}
