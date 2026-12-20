import UIKit

@MainActor func bindDialogOwner(
  _ host: SessionView, _ sheet: DialogHost.SheetController, _ id: UInt32, _ generation: UInt32
) {
  watchOwnerEdge(sheet.view) { [weak sheet] in sheet?.scheduleReport() }
  sheet.report = { [weak host] controller in
    guard let host, let session = host.session, host.dialogues.controllers[id] === controller,
      let node = host.snapshot?.node(id), node.generation == generation,
      let content = controller.viewIfLoaded
    else { return }
    let result: Int32
    if content.window == nil {
      // A covered sheet retains its allocation until UIKit releases its presenter.
      guard controller.measured, controller.presentingViewController == nil else { return }
      result = exact_session_update_owner(
        session, ExactContentOwnerId(node: id, generation: generation), nil)
      controller.measured = false
    } else {
      guard controller.presentingViewController != nil, !controller.isBeingDismissed else { return }
      controller.updateFitHeight(CGFloat(node.height))
      guard
        let change = host.submitControllerSample(
          controller, content, id, generation, session, cover: false)
      else { return }
      controller.measured = true
      result = change
    }
    if result < 0 { host.refuse(host.sessionError()) }
    if result > 0 { host.take() }
  }
}

@MainActor func refreshDialogKeyboards(_ host: SessionView) {
  guard usesOwnerKeyboard(host) else { return }
  for case let sheet as DialogHost.SheetController in host.dialogues.controllers.values
  where sheet.measured {
    sheet.scheduleReport()
  }
}

@MainActor func refreshPresentedDialog(_ child: UIViewController) {
  (child as? DialogHost.SheetController)?.scheduleReport()
}
