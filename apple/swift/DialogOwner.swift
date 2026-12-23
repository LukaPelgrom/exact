import UIKit

@MainActor func hasMeasuredDialog(_ host: SessionView) -> Bool {
  (host.dialogues.owner() as? DialogHost.ContentController)?.lastLayout != nil
}

@MainActor func bindDialogOwner(
  _ host: SessionView, _ panel: DialogHost.ContentController, _ id: UInt32
) {
  guard let generation = host.snapshot?.node(id)?.generation else { return }
  watchOwnerEdge(panel.view) { [weak panel] in panel?.scheduleReport() }
  panel.report = { [weak host] controller, resizing in
    guard let host, let session = host.session, host.dialogues.controllers[id] === controller,
      let node = host.snapshot?.node(id), node.generation == generation,
      let content = controller.viewIfLoaded
    else { return }
    let result: Int32?
    if content.window == nil {
      // A covered sheet retains its allocation until UIKit releases its presenter.
      guard controller.lastLayout != nil, controller.presentingViewController == nil else { return }
      result = exact_session_update_owner(
        session, ExactContentOwnerId(node: id, generation: generation), nil)
      controller.lastLayout = nil
    } else {
      guard controller.presentingViewController != nil, !controller.isBeingDismissed else { return }
      if resizing && (host.acknowledgement != nil || host.applyingFieldRevision) {
        return controller.scheduleReport()
      }
      controller.updateFitHeight(node.height)
      let safe = content.safeAreaInsets
      result = host.submitControllerSample(
        controller, content, id, generation, session, safe: safe, cover: false)
      if result != nil { controller.lastLayout = (content.bounds.size, safe) }
    }
    guard let result else { return }
    if result < 0 { host.refuse(host.sessionError()) }
    if result > 0 { host.take(resizingDialog: resizing) }
  }
}

@MainActor func refreshDialogKeyboards(_ host: SessionView) {
  guard usesOwnerKeyboard(host) else { return }
  for case let sheet as DialogHost.ContentController in host.dialogues.controllers.values
  where sheet.lastLayout != nil {
    sheet.scheduleReport()
  }
}

@MainActor func refreshPresentedDialog(_ child: UIViewController) {
  (child as? DialogHost.ContentController)?.scheduleReport()
}

@MainActor func dialogPresentationOwner(_ host: SessionView, _ id: UInt32)
  -> (() -> UIViewController?)?
{
  guard host.dialogues.row(id) != nil else { return nil }
  return {
    guard let panel = host.dialogues.controllers[id] as? DialogHost.ContentController,
      !host.dialogues.isRetiring(panel)
    else { return nil }
    // A painted manual popover is a subview of the session.
    if panel.viewIfLoaded?.superview === host { return host.dialogues.hostController() }
    return panel.presentingViewController == nil ? nil : panel
  }
}
