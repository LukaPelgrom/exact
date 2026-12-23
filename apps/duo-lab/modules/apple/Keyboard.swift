import UIKit

@MainActor let exactModule: ExactModule.Type = KeyboardCheck.self

@MainActor private final class KeyboardCheck: ExactModule, ExactHatchProvider {
  weak var editor: UITextField?

  func updateHatch(_ name: String, view: UIView, data: [String: String]) {
    guard name == "keyboard-field", let field = view as? UITextField,
      let request = data["focus-on-show"]
    else { return }
    if request == "editor" { editor = field }
    if let claim = field.subviews.first(where: { $0 is FocusClaim }) as? FocusClaim {
      claim.request = request
      return
    }
    let claim = FocusClaim()
    claim.owner = self
    claim.request = request
    claim.isHidden = true
    field.addSubview(claim)
  }

  func endHatch(_ name: String, view: UIView) {
    guard name == "keyboard-field" else { return }
    if editor === view { editor = nil }
    view.subviews.first { $0 is FocusClaim }?.removeFromSuperview()
  }
}

private final class FocusClaim: UIView {
  weak var owner: KeyboardCheck?
  var request = ""

  override func didMoveToWindow() {
    super.didMoveToWindow()
    guard !request.isEmpty, let window, let field = superview as? UITextField else { return }
    let chain = sequence(first: field as UIResponder, next: \.next)
    guard let page = chain.first(where: { $0 is UIViewController }) as? UIViewController else {
      return
    }
    guard let transition = page.transitionCoordinator else {
      if request == "editor", window.isKeyWindow { field.becomeFirstResponder() }
      return
    }
    guard transition.viewController(forKey: .to) === page else { return }
    let editor = owner?.editor
    var transferred = false
    var covered = false
    func restoreCover(_ field: UITextField) {
      field.isEnabled = false
      field.isUserInteractionEnabled = false
    }
    transition.animate { [weak self, weak field, weak editor] context in
      guard let self, let field, self.superview === field, field.window?.isKeyWindow == true else {
        return
      }
      if self.request == "editor" {
        field.becomeFirstResponder()
        return
      }
      guard self.request == "return", let editor, editor.isFirstResponder,
        let from = context.viewController(forKey: .from)?.viewIfLoaded,
        editor.isDescendant(of: from)
      else { return }
      // This field has no authored disabled state. Its route stays covered until Back commits.
      covered = !field.isEnabled && !field.isUserInteractionEnabled
      if covered {
        field.isEnabled = true
        field.isUserInteractionEnabled = true
      }
      transferred = field.becomeFirstResponder()
      if covered && !transferred { restoreCover(field) }
    } completion: { [weak field, weak editor] context in
      guard context.isCancelled, transferred else { return }
      if covered, let field { restoreCover(field) }
      if editor?.window?.isKeyWindow == true { editor?.becomeFirstResponder() }
    }
  }
}
