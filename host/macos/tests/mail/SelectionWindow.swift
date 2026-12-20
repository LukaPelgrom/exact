extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("wrong session")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String? { find(name).flatMap { host.snapshot?.text($0) } }
    func until(_ label: String, _ ready: () -> Bool) {
      let limit = Date().addingTimeInterval(8)
      while !ready() {
        if Date() > limit {
          fatalError(
            "waiting for \(label), result \(text("result") ?? "-"), selected \(text("selected") ?? "-")"
          )
        }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func press(_ id: String) { precondition(host.performAccessiblePress(find(id)!)) }
    func command(
      _ name: String, _ range: NSRange, _ replacement: String, _ mode: UInt32,
      generation: UInt32? = nil
    ) {
      let scene = host.snapshot!
      let id = find(name)!
      let revision = scene.header.revision
      let start = UInt32(range.location)
      let end = UInt32(NSMaxRange(range))
      if mode <= 2 {
        host.applyMacHostCommands([
          (67, id), (68, generation ?? scene.node(id)!.generation),
          (69, UInt32(truncatingIfNeeded: revision)), (70, UInt32(revision >> 32)),
          (71, start), (72, end), (73, mode),
        ])
        return
      }
      var words: [(UInt32, UInt32)] = [(61, id), (62, start), (63, end)]
      words += replacement.unicodeScalars.map { (64, $0.value) }
      words.append((65, mode - 3))
      host.applyMacHostCommands(words)
    }
    func flushSelection() {
      var sampled = false
      DispatchQueue.main.async { sampled = true }
      until("selection sample") { sampled }
    }
    func inspect(_ expected: String) {
      flushSelection()
      press("inspect")
      until("range visibility \(expected)") { text("visible") == expected }
      flushSelection()
    }
    until("mount") { find("draft") != nil }
    window.layoutIfNeeded()
    let field = host.views[find("line")!] as! SceneTextField
    let secure = host.views[find("secret")!] as! SceneSecureTextField
    let scroll = host.views[find("draft")!] as! SceneTextAreaScroll
    let area = scroll.textArea
    let reader = MacParagraph.reader(host.views[find("reader")!] as! SceneTextView)!
    let wave = NSRange(location: 1, length: 2)
    // Check command-only turns before any selection listener can author another frame.
    let quiet = host.views[find("quiet")!] as! SceneTextField
    precondition(window.makeFirstResponder(quiet))
    until("focus") { quiet.activeEditor != nil && macEditsSettled(host) }
    let revision = host.snapshot!.header.revision
    let first = NSRange(location: 0, length: 1)
    quiet.activeEditor!.insertText("c", replacementRange: NSRange(location: 2, length: 0))
    until("command-only input") {
      quiet.draftText == "abc" && quiet.activeEditor?.selectedRange() == first
        && macEditsSettled(host)
    }
    command("quiet", NSRange(location: 1, length: 1), "x", 4)
    until("command-only replacement") {
      quiet.draftText == "axc" && quiet.activeEditor?.selectedRange() == first
        && macEditsSettled(host)
    }
    guard host.snapshot!.header.revision == revision else {
      FileHandle.standardError.write(Data("unexpected revision after quiet edits\n".utf8))
      fatalError("command-only edits published a frame")
    }

    press("pick")
    until("field offsets and glyphs") {
      field.activeEditor?.selectedRange() == wave && text("result") == "backward"
        && text("selected") == "a🌊!"
    }
    let outer = host.views[find("outer")!] as! NSScrollView
    inspect("yes")
    outer.contentView.scroll(to: NSPoint(x: 0, y: 80))
    inspect("no")
    outer.contentView.scroll(to: .zero)
    inspect("yes")
    press("mask")
    until("unfocused password") { secure.stringValue == "ax" }
    precondition(field.activeEditor?.selectedRange() == wave)
    let note = host.views[find("note")!] as! SceneTextField
    precondition(window.makeFirstResponder(note))
    command("note", NSRange(location: 1, length: 1), "K\r\n", 4)
    precondition(note.activeEditor?.selectedRange() == NSRange(location: 1, length: 1))
    precondition(note.draftText == "aKcde" && note.lastAuthoredValue == "abcde")
    precondition(text("visits") == "")
    precondition(window.makeFirstResponder(area))
    until("commit before blur") { text("visits") == "CB" && text("note") == "aKcde" }
    precondition(window.makeFirstResponder(note))
    precondition(window.makeFirstResponder(area))
    until("no second commit") { text("visits") == "CBB" }
    let scalar = host.views[find("scalar")!] as! SceneTextField
    precondition(window.makeFirstResponder(scalar))
    command("scalar", NSRange(location: 1, length: 1), "K\r\n", 4)
    precondition(scalar.draftText == "aKcde" && scalar.lastAuthoredValue == "abcde")
    precondition(text("visits") == "CBB")
    precondition(window.makeFirstResponder(area))
    until("scalar commit before blur") { text("visits") == "CBBSB" && text("scalar") == "aKcde" }
    press("twice")
    until("both replacements") {
      text("line") == "axy" && field.draftText == "axy" && macEditsSettled(host)
    }
    press("replace")
    until("replacement") {
      area.string == "aoéz" && area.editorUndo.canUndo && text("draft") == "aoéz"
    }
    precondition(area.selectedRange() == NSRange(location: 0, length: 1))
    until("selection after echo") { text("reported") == "aoéz" }
    area.undo(nil)
    until("undo") { area.string == "a🌊éz" && text("draft") == "a🌊éz" }
    area.setMarkedText("あ", selectedRange: NSRange(location: 1, length: 0), replacementRange: wave)
    let composing = area.string
    let marked = area.markedRange()
    precondition(area.hasMarkedText())
    command("draft", NSRange(location: 0, length: 1), "x", 4)
    precondition(area.hasMarkedText() && area.string == composing && area.markedRange() == marked)
    area.insertText("🌊", replacementRange: marked)
    precondition(area.string == "a🌊éz")
    reader.setSelectedRange(wave)
    until("read") { text("reading") == "🌊" }
    let caret = area.selectedRange()
    press("clear")
    until("clear") { reader.selectedRange().length == 0 && text("reading") == "" }
    precondition(area.selectedRange() == caret)
    press("toggle")
    until("removed") { find("draft") == nil }
    press("toggle")
    until("reused") { find("draft") != nil }
    let next = (host.views[find("draft")!] as! SceneTextAreaScroll).textArea
    let wrongGeneration = host.snapshot!.node(find("draft")!)!.generation &+ 1
    command("draft", wave, "", 2, generation: wrongGeneration)
    precondition(next.string == "a🌊éz")
    precondition(next !== area && next.selectedRange().length == 0 && !next.editorUndo.canUndo)
    let rich = (host.views[find("rich")!] as! SceneTextAreaScroll).textArea
    precondition(window.makeFirstResponder(rich) && rich.string == "🌊\u{fffc}xy")
    let source = rich.editSource
    let end = source.utf16.count - 2
    command("rich", NSRange(location: 2, length: end - 2), "", 2)
    until("source selection") { text("imageSelection") == "2:\(end):\(source)" }
    precondition(rich.selectedRange() == NSRange(location: 2, length: 1))
    command("rich", NSRange(location: end, length: 1), "\r\nK", 4)
    until("source replacement") {
      text("imageEdit") == "\(end):\(end + 2)" && text("rich") == source.dropLast(2) + "\nKy"
    }
    precondition(
      rich.string == "🌊\u{fffc}\nKy" && rich.selectedRange() == NSRange(location: 3, length: 2))
    precondition(rich.editorUndo.canUndo, "missing attachment history")
    rich.undo(nil)
    precondition(rich.editSource == source, "attachment editor undo")
    until("attachment undo") { rich.editSource == source && text("rich") == source }
  }
}
