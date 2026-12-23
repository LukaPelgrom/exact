import AppKit

/// A file owns its edit history and URL independently of the library that exported it.
/// NSDocument supplies coordinated saves, the unsaved-dot indicator and close review.
@objc(ExactTextDocument)
final class ExactTextDocument: NSDocument {
  private var initialText = ""
  private weak var editor: NSTextView?

  override class var autosavesInPlace: Bool { true }

  override func read(from data: Data, ofType typeName: String) throws {
    let text = try MacTextFile.read(data)
    if let editor {
      editor.string = text
    } else {
      initialText = text
    }
  }

  override func data(ofType typeName: String) throws -> Data {
    Data((editor?.string ?? initialText).utf8)
  }

  override func makeWindowControllers() {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 720, height: 580),
      styleMask: [.titled, .closable, .miniaturizable, .resizable],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.isRestorable = true
    window.tabbingMode = .automatic
    window.contentMinSize = NSSize(width: 320, height: 200)
    window.center()
    let scroll = NSTextView.scrollableTextView()
    guard let text = scroll.documentView as? NSTextView else {
      preconditionFailure("NSTextView.scrollableTextView needs an editor")
    }
    text.isRichText = false
    text.setAccessibilityLabel("Document text")
    text.allowsUndo = true
    text.usesFindPanel = true
    text.textContainerInset = NSSize(width: 18, height: 14)
    text.font = NSFont.systemFont(ofSize: NSFont.systemFontSize)
    text.string = initialText
    initialText = ""
    editor = text
    window.contentView = scroll
    window.initialFirstResponder = text
    addWindowController(NSWindowController(window: window))
  }

  static func installCommands() {
    guard Bundle.main.object(forInfoDictionaryKey: "ExactWorkspace") != nil,
      let main = NSApp.mainMenu
    else { return }
    func section(_ title: String, at index: Int) -> NSMenu {
      let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
      item.identifier = NSUserInterfaceItemIdentifier("ExactWorkspace." + title)
      let menu = NSMenu(title: title)
      item.submenu = menu
      main.insertItem(item, at: index)
      return menu
    }
    @discardableResult
    func add(_ menu: NSMenu, _ title: String, _ action: Selector, _ key: String = "") -> NSMenuItem
    {
      menu.addItem(withTitle: title, action: action, keyEquivalent: key)
    }
    let file = section("File", at: 1)
    let open = add(file, "Open…", #selector(NSDocumentController.openDocument(_:)), "o")
    open.target = NSDocumentController.shared
    add(file, "New Document from Selection", #selector(SessionView.copySelectionToDocument(_:)))
    add(file, "Save", #selector(NSDocument.save(_:)), "s")
    add(file, "Save As…", #selector(NSDocument.saveAs(_:)), "S")
    let view = section("View", at: main.items.count - 1)
    add(view, "Table View", #selector(SessionView.toggleWorkspaceTable(_:)), "2")
    add(view, "Focus Editor", #selector(SessionView.focusWorkspaceEditor(_:)), "3")
    add(view, "Reset Pane Widths", #selector(SessionView.resetWorkspacePanes(_:)))
  }
}

extension SessionView: NSMenuItemValidation {
  fileprivate var workspace: MacWorkspace? { workspaceStorage as? MacWorkspace }

  func validateMenuItem(_ item: NSMenuItem) -> Bool {
    guard let workspace, appOpenDialogsCount(self) == 0 else { return false }
    switch item.action {
    case #selector(toggleWorkspaceTable(_:)):
      item.state = workspace.showingTable ? .on : .off
      return true
    case #selector(copySelectionToDocument(_:)), #selector(focusWorkspaceEditor(_:)):
      return workspace.hasEditor
    default:
      return true
    }
  }

  @objc func resetWorkspacePanes(_ sender: Any?) {
    workspace?.resetPanes()
  }

  @objc func focusWorkspaceEditor(_ sender: Any?) {
    if let workspace { _ = workspace.focus(workspace.options.documentField) }
  }

  @objc func toggleWorkspaceTable(_ sender: Any?) {
    workspace?.toggleTable()
  }

  @objc func copySelectionToDocument(_ sender: Any?) {
    guard let workspace, let body = workspace.text(workspace.options.documentField)
    else { return NSSound.beep() }
    do {
      let controller = NSDocumentController.shared
      let document = try controller.makeUntitledDocument(ofType: "public.plain-text")
      try document.read(from: Data(body.utf8), ofType: "public.plain-text")
      if let title = workspace.text(workspace.options.documentTitle), !title.isEmpty {
        document.displayName = title
      }
      controller.addDocument(document)
      document.makeWindowControllers()
      document.updateChangeCount(.changeDone)
      document.showWindows()
    } catch {
      NSApp.presentError(error)
    }
  }
}

extension MacWorkspace: NSWindowDelegate {
  func install(in window: ExactWindow) {
    if window.delegate == nil { window.delegate = self }
    if host?.isPrimaryWindow == true
      && !ProcessInfo.processInfo.arguments.contains("--exact-background")
    {
      let frameName = "Exact Main Workspace"
      _ = window.setFrameUsingName(frameName)
      window.setFrameAutosaveName(frameName)
    }
  }

  func windowShouldClose(_ sender: NSWindow) -> Bool {
    guard let window = sender as? ExactWindow else { return true }
    let review = Self.review(windows: [window]) { [weak window] ok in
      if ok { window?.close() }
    }
    return review == .terminateNow
  }

  static func review(windows: [ExactWindow], completion: @escaping @MainActor (Bool) -> Void)
    -> NSApplication.TerminateReply
  {
    let workspaces = windows.compactMap(\.sessionView?.workspace)
    guard !workspaces.contains(where: \.waitingForReview) else { return .terminateCancel }
    return review(workspaces, deadline: .now() + 2, completion: completion)
  }

  private static func review(
    _ workspaces: [MacWorkspace], deadline: DispatchTime,
    completion: @escaping @MainActor (Bool) -> Void
  ) -> NSApplication.TerminateReply {
    // A keystroke can be in flight before the first unsaved indicator appears.
    let candidates = workspaces.compactMap(\.host).filter { $0.window != nil }
    guard candidates.allSatisfy({ $0.commitActiveFieldDraft() && macDraftReady($0) }) else {
      if DispatchTime.now() < deadline && !candidates.contains(where: macWorkspaceComposing) {
        for workspace in workspaces { workspace.waitingForReview = true }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.01) {
          for workspace in workspaces { workspace.waitingForReview = false }
          let result = review(workspaces, deadline: deadline, completion: completion)
          if result != .terminateLater { completion(result == .terminateNow) }
        }
        return .terminateLater
      }
      let warning = NSAlert()
      warning.messageText = "The edit is still in progress"
      warning.informativeText = "Finish typing and let the current save complete before closing."
      warning.runModal()
      return .terminateCancel
    }
    let hosts = candidates.filter { $0.window?.isDocumentEdited == true }
    guard !hosts.isEmpty else { return .terminateNow }
    for host in hosts { pauseMacDraft(host, true) }
    var sheets: [(NSWindow, NSPanel)] = []
    let replies = DispatchGroup()
    var success = true
    let confirmed = MacReview.confirm(
      hosts, allows: { $0.workspace?.confirmDiscard() == true },
      discard: { host in
        guard let window = host.window else { return false }
        let sheet = NSPanel(
          contentRect: NSRect(x: 0, y: 0, width: 230, height: 58),
          styleMask: [.titled], backing: .buffered, defer: false)
        let label = NSTextField(labelWithString: "Discarding changes…")
        label.frame = NSRect(x: 24, y: 18, width: 182, height: 22)
        sheet.contentView?.addSubview(label)
        sheets.append((window, sheet))
        window.beginSheet(sheet)
        replies.enter()
        discardMacDraft(host) { ok in
          if !ok { success = false }
          replies.leave()
        }
        return true
      })
    guard confirmed || !sheets.isEmpty else {
      for host in hosts { pauseMacDraft(host, false) }
      return .terminateCancel
    }
    replies.notify(queue: .main) {
      for (window, sheet) in sheets { window.endSheet(sheet) }
      if !confirmed || !success {
        for host in hosts { pauseMacDraft(host, false) }
        let warning = NSAlert()
        warning.messageText = "Couldn’t discard this draft"
        warning.informativeText = "The window will stay open. Save your changes or try again."
        warning.runModal()
      }
      completion(confirmed && success)
    }
    return .terminateLater
  }

  private func confirmDiscard() -> Bool {
    host?.window?.makeKeyAndOrderFront(nil)
    let alert = NSAlert()
    alert.messageText = "Discard unsaved changes?"
    alert.informativeText = "To keep your edits, cancel and save before closing this window."
    alert.addButton(withTitle: "Cancel")
    let discard = alert.addButton(withTitle: "Discard")
    discard.hasDestructiveAction = true
    return alert.runModal() == .alertSecondButtonReturn
  }
}

extension ExactMacAppDelegate {
  func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }

  // The primary app window already supplies a starting point for opening documents.
  func applicationShouldOpenUntitledFile(_ sender: NSApplication) -> Bool { false }
}
