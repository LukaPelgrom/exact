@MainActor var fixtureActive = false
@MainActor private var panels = 0
private let folder = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
  .appendingPathComponent("Exports", isDirectory: true)

@MainActor func fixturePanel() -> NSSavePanel {
  panels += 1
  let panel = NSSavePanel()
  panel.directoryURL = folder
  return panel
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    func fail(_ message: String) -> Never {
      FileHandle.standardError.write(Data((message + "\n").utf8))
      exit(1)
    }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        if Date() >= deadline { fail("Timed out waiting for \(label), \(panels) panels") }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    let files = FileManager.default
    try! files.createDirectory(at: folder, withIntermediateDirectories: false)
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker,
      macOrderedKeys == expectsWorker
    else {
      fail("wrong session owner")
    }
    window.orderFront(nil)
    host.isWindowKey = true
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func press(_ id: String, shortcut: Bool = false) {
      guard let node = find(id), host.performAccessiblePress(node, shortcut: shortcut)
      else { fail("refused press \(id)") }
    }
    func attempts(_ number: Int) {
      until("attempt \(number)") {
        find("attempts").flatMap { host.snapshot?.text($0) } == String(number)
      }
    }
    func panel(_ name: String = "Table.tsv") -> NSSavePanel {
      until("owned save panel") { (window.attachedSheet as? NSSavePanel)?.isVisible == true }
      let panel = window.attachedSheet as! NSSavePanel
      guard panel.sheetParent === window, panel.nameFieldStringValue == name else {
        fail("wrong panel owner or name")
      }
      guard panel.delegate === host.editorData.textExport else { fail("missing export delegate") }
      guard !panel.showsTagField else { fail("the panel offers tags the export cannot preserve") }
      return panel
    }
    func choose(_ panel: NSSavePanel, _ name: String) -> URL {
      let target = folder.appendingPathComponent(name)
      until("selected URL") { panel.url?.standardizedFileURL == target.standardizedFileURL }
      try! host.editorData.textExport.panel(panel, validate: target)
      return target
    }
    until("mounted fields") { window.isVisible && find("draft") != nil && find("export") != nil }
    guard let editor = (host.views[find("draft")!] as? SceneTextAreaScroll)?.textArea else {
      fail("missing editor")
    }
    press("export")
    attempts(1)
    guard panels == 0 else { fail("background press opened the picker") }
    fixtureActive = true
    let name = "Stale.txt".unicodeScalars.map { (UInt32(77), $0.value) }
    for (event, regain, sender) in [
      (NSWindow.didResignKeyNotification, NSWindow.didBecomeKeyNotification, window as Any),
      (
        NSApplication.willResignActiveNotification, NSApplication.didBecomeActiveNotification,
        NSApplication.shared as Any
      ),
    ] {
      let stale = UInt32(host.editorData.textExport.activation(host))
      NotificationCenter.default.post(name: event, object: sender)
      NotificationCenter.default.post(name: regain, object: sender)
      host.applyMacHostCommands([(76, stale)] + name + [(79, 0)])
      guard stale != 0, panels == 0 else { fail("activation survived \(event)") }
    }
    let current = UInt32(host.editorData.textExport.activation(host))
    let start = [(UInt32(76), current)] + name
    host.applyMacHostCommands(start)
    host.applyMacHostCommands([(79, 0)])
    host.applyMacHostCommands(start + [(78, 65), (79, 5)])
    host.applyMacHostCommands(start + [(57, 0), (79, 0)])
    guard panels == 0 else { fail("an incomplete command opened a picker") }

    let draft = "tea\t茶\r\n🍵\te\u{301}"
    guard window.makeFirstResponder(editor) else { fail("cannot focus draft") }
    editor.insertText(draft, replacementRange: NSRange(location: 0, length: 0))
    press("export", shortcut: true)
    let cancel = panel()
    attempts(2)
    cancel.cancel(nil)
    until("cancel and release queued keys") {
      window.attachedSheet == nil && !host.shortcutInput.hasPendingKey
    }
    guard (try! files.contentsOfDirectory(atPath: folder.path)).isEmpty, editor.string == draft
    else { fail("cancellation changed the draft or destination") }

    host.applyMacHostCommands(start + [(79, 0)])
    guard panels == 1 else { fail("a cancelled picker left a reusable activation") }
    press("export")
    let collision = panel()
    let original = Data("keep".utf8)
    let existing = choose(collision, "Table.tsv")
    try! original.write(to: existing)
    do {
      try host.editorData.textExport.panel(collision, validate: existing)
      fail("the picker accepted an existing file")
    } catch {}
    window.endSheet(collision, returnCode: .OK)
    until("failed write alert") {
      window.attachedSheet != nil && window.attachedSheet !== collision
    }
    guard (try! Data(contentsOf: existing)) == original, editor.string == draft
    else { fail("collision changed the existing file or draft") }
    window.endSheet(window.attachedSheet!, returnCode: .alertFirstButtonReturn)
    until("alert dismissal") { window.attachedSheet == nil }

    guard window.makeFirstResponder(editor) else { fail("cannot refocus draft") }
    editor.insertText("!", replacementRange: NSRange(location: 0, length: 0))
    press("retry")
    let retry = panel("Retry.tsv")
    let copy = choose(retry, "Retry.tsv")
    window.endSheet(retry, returnCode: .OK)
    until("new file") { files.fileExists(atPath: copy.path) }
    guard (try! Data(contentsOf: copy)) == Data(("!" + draft).utf8),
      editor.string == "!" + draft, panels == 3,
      (try! files.contentsOfDirectory(atPath: folder.path)).sorted() == [
        "Retry.tsv", "Table.tsv",
      ]
    else { fail("wrong UTF-8 bytes, duplicate panel or lost edits") }
  }
}
