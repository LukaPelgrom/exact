import UIKit

extension NavigationChecks {
  func sheetPicker(_ host: SessionView) {
    Task { @MainActor in
      defer { finish() }
      func ready(_ controller: UIViewController?) -> Bool {
        guard let controller, controller.viewIfLoaded?.window != nil, host.acknowledgement == nil
        else { return false }
        return controller.transitionCoordinator == nil && !controller.isBeingPresented
          && !controller.isBeingDismissed
      }
      func draft() -> String {
        guard let scene = host.snapshot else { return "" }
        return scene.all.lazy.map { scene.text($0) }.first { $0.hasPrefix("Draft ") } ?? ""
      }
      func control(_ label: String, in view: UIView) -> UIControl? {
        if let button = view as? UIControl, button.accessibilityLabel == label,
          !button.isHidden, button.alpha > 0, button.isEnabled
        {
          return button
        }
        for child in view.subviews {
          if let found = control(label, in: child) { return found }
        }
        return nil
      }
      let root = host.window?.rootViewController
      press("Banner")
      guard await waitUntil({ ready(root) && button("Pick")?.window != nil }) else {
        return check(false, "missing banner")
      }
      press("Pick")
      guard await waitUntil({ ready(root?.presentedViewController) }),
        let picker = root?.presentedViewController, let cancel = control("Cancel", in: picker.view)
      else { return check(false, "missing banner picker") }
      cancel.sendActions(for: .touchUpInside)
      guard
        await waitUntil({
          guard let scene = host.snapshot, ready(root), root?.presentedViewController == nil else {
            return false
          }
          return scene.all.contains { scene.text($0) == "cancelled" }
        })
      else { return check(false, "banner did not receive cancellation") }
      press("Banner")
      guard await waitUntil({ ready(root) && button("Pick")?.window == nil }) else {
        return check(false, "banner did not close")
      }
      press("Open form")
      guard await waitUntil({ ready(root?.presentedViewController) }),
        let form = root?.presentedViewController
      else { return check(false, "form did not settle") }
      guard
        await waitUntil({
          guard let scene = host.snapshot, ready(form) else { return false }
          return scene.all.contains { scene.text($0) == "Root refused" }
        })
      else { return check(false, "covered root did not report a refusal") }
      press("Options")
      guard await waitUntil({ ready(form.presentedViewController) }),
        let sheet = form.presentedViewController as? UINavigationController
      else { return check(false, "options did not settle") }
      press("Change")
      guard await waitUntil({ ready(sheet) && draft() == "Draft 1 new" }) else {
        return check(false, draft())
      }
      for label in ["Cancel", "Done"] {
        press("Attach")
        guard
          await waitUntil(
            timeoutMs: 5000,
            {
              ready(sheet.presentedViewController) || draft().hasSuffix("failed")
            }), let picker = sheet.presentedViewController,
          let action = control(label, in: picker.view)
        else { return check(false, "missing \(label) in picker, \(draft())") }
        action.sendActions(for: .touchUpInside)
        let returned = await waitUntil(timeoutMs: 5000) {
          ready(sheet) && sheet.presentedViewController == nil
            && (label == "Cancel" ? draft() == "Draft 1 cancelled" : draft().hasSuffix(" px"))
        }
        check(
          returned && form.presentedViewController === sheet && draft().hasPrefix("Draft 1 "),
          draft())
        geometry.append(["draft": draft(), "picker": String(describing: type(of: picker))])
      }

      guard let presentation = sheet.presentationController else {
        return check(false, "missing presentation controller")
      }
      let dragging = await cancelSwipe(sheet) {
        host.presentationControllerWillDismiss(presentation)
        button("Attach")?.sendActions(for: .touchUpInside)
      }
      check(dragging, "did not enter interactive dismissal")
      guard
        await waitUntil({
          ready(sheet) && draft() == "Draft 1 failed" && sheet.presentedViewController == nil
        })
      else { return check(false, "presented during a sheet drag, \(draft())") }
      press("Attach")
      guard
        await waitUntil({ ready(sheet.presentedViewController) && draft() == "Draft 1 pending" })
      else { return check(false, "did not recover after the drag, \(draft())") }
      // Replace the draft while the SDK covers it. The cancellation action
      // deliberately tries to send a stale result.
      button("Replace")?.sendActions(for: .touchUpInside)
      guard
        await waitUntil({
          ready(sheet) && sheet.presentedViewController == nil && draft() == "Draft 2 new"
        })
      else { return check(false, "did not retire the first draft, \(draft())") }
      press("Dialog")
      guard await waitUntil({ ready(sheet.presentedViewController) }),
        let dialog = sheet.presentedViewController
      else { return check(false, "missing dialog") }
      press("Add")
      guard await waitUntil({ ready(dialog.presentedViewController) }),
        let picker = dialog.presentedViewController, let done = control("Done", in: picker.view)
      else { return check(false, "missing dialog picker, \(draft())") }
      done.sendActions(for: .touchUpInside)
      check(
        await waitUntil {
          ready(dialog) && sheet.presentedViewController === dialog && draft().hasPrefix("Draft 2 ")
            && draft().hasSuffix(" px")
        }, "dialog did not receive its own reply")
      press("Close")
      guard await waitUntil({ ready(sheet) && sheet.presentedViewController == nil }) else {
        return check(false, "dialog did not close")
      }
      press("Leave")
      check(
        await waitUntil {
          guard let scene = host.snapshot, ready(form), form.presentedViewController == nil else {
            return false
          }
          return scene.all.contains { scene.text($0) == "busy" }
        }, "missing error for detached presenter")
    }
  }
}
