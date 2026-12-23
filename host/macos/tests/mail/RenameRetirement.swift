extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    let dialogs = MacDialogHost(background: false)
    dialogs.host = host
    host.dialogHostStorage = dialogs
    var release: (() -> Void)?
    dialogs.transitions.enqueue(on: window) { release = $0 }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > deadline { fatalError("waiting for \(label)") }
        _ = RunLoop.main.run(mode: .default, before: deadline)
      }
    }
    until("launch and held transition") { find("name") != nil && release != nil }
    let id = find("name")!
    let field = host.views[id] as! NSTextField
    let parent = field.superview!
    let order = parent.subviews
    precondition(host.performAccessiblePress(find("open")!))
    until("queued alert") { dialogs.openDialogCount == 1 }
    let alert = dialogs.openAlerts.values.first!
    if expectsWorker {
      host.teardownForTermination()
    } else {
      window.close()
    }
    guard host.retired, dialogs.openDialogCount == 0, !dialogs.isExternallyHostedDialog(id),
      field.superview === parent, parent.subviews == order
    else { fatalError("retirement left a queued alert or misplaced its field") }
    var drained = false
    precondition(dialogs.transitions.waitForDismissal { drained = true })
    release!()
    until("retired queue") { drained && host.session == nil }
    dialogs.finishAlert(alert, .alertFirstButtonReturn)
    guard window.attachedSheet == nil, field.currentEditor() == nil, field.superview === parent,
      dialogs.openDialogCount == 0
    else { fatalError("a late presentation mounted the retired editor") }
  }
}
