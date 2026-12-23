// Exercise the responder action without touching the shared pasteboard.
private final class PasteArea: SceneTextAreaView {
  var pastes = 0

  override func pasteAsPlainText(_ sender: Any?) {
    pastes += 1
    insertText("plain 🌊", replacementRange: selectedRange())
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window or wrong owner")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() > deadline { fatalError("waiting for \(label)") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    until("mount") { find("fixed") != nil }
    guard let id = find("draft"), let scroll = host.views[id] as? SceneTextAreaScroll,
      let count = find("count"), let label = host.views[count],
      let fixed = host.views[find("fixed")!] as? SceneTextAreaScroll
    else { fatalError("missing field") }
    let area = scroll.textArea
    func press(_ name: String) {
      precondition(host.performAccessiblePress(find(name)!))
    }
    var edits = 0
    func check(_ height: CGFloat, width: CGFloat = 240) {
      window.layoutIfNeeded()
      guard scroll.frame.height == height, scroll.frame.width == width,
        label.frame.minY == scroll.frame.maxY, fixed.frame.height == 44,
        fixed.borderType == .bezelBorder, area.textContainerOrigin == NSPoint(x: 15, y: 3),
        area.textContainer?.size.width == scroll.contentSize.width - 20,
        host.snapshot?.text(count) == "Edits \(edits)"
      else {
        fatalError(
          "expected \(width) × \(height) at \(edits), got \(scroll.frame), label \(label.frame), content \(scroll.contentSize), text \(area.textContainerOrigin) \(String(describing: area.textContainer?.size)) fixed \(fixed.frame)"
        )
      }
    }
    func replace(_ text: String) {
      precondition(window.makeFirstResponder(area))
      area.insertText(text, replacementRange: NSRange(location: 0, length: area.string.utf16.count))
      edits += 1
      until("edit \(edits)") { host.snapshot?.text(count) == "Edits \(edits)" }
      precondition(host.snapshot?.text(id) == text && area.string == text)
      precondition(area.selectedRange() == NSRange(location: text.utf16.count, length: 0))
    }
    func caretVisible() -> Bool {
      let rect = area.firstRect(forCharacterRange: area.selectedRange(), actualRange: nil)
      let local = area.convert(window.convertFromScreen(rect), from: nil)
      let clip = scroll.documentVisibleRect
      return local.height > 0 && local.minY >= clip.minY && local.maxY <= clip.maxY
    }
    until("fixed editor can scroll") {
      fixed.textArea.bounds.height > fixed.contentView.bounds.height
    }
    checkFixedEditor(fixed, in: window)
    press("open")
    until("open") { find("message") != nil }
    guard let message = host.views[find("message")!] as? SceneTextAreaScroll,
      message.frame.height == 32, message.textArea.string == "A\nB",
      message.textArea.textContainerOrigin == .zero, message.borderType == .noBorder
    else {
      fatalError(
        "opening a saved draft: \(String(describing: host.views[find("message")!]?.frame))")
    }
    check(50)
    guard let prompt = area.subviews.compactMap({ $0 as? NSTextField }).first,
      !prompt.isHidden, prompt.frame.origin == area.textContainerOrigin,
      prompt.frame.width == 220, prompt.frame.height == 40
    else { fatalError("placeholder rectangle") }
    replace("One")
    check(30)
    scroll.additionalSafeAreaInsets.top = 6
    window.layoutIfNeeded()
    let clip = scroll.contentView
    let top = -clip.contentInsets.top
    precondition(top == -6 && area.minSize.height == clip.bounds.height + top)
    clip.scroll(to: NSPoint(x: 0, y: top))
    area.applyGrowingEditor(host.snapshot?.row(id, .textstyle))
    window.layoutIfNeeded()
    precondition(clip.bounds.minY == top, "restyling hid the start of the draft")
    scroll.additionalSafeAreaInsets.top = 0
    window.layoutIfNeeded()
    replace("One\n")
    check(50)
    replace("One\nTwo\nThree\nFour")
    check(90)
    guard let storage = area.textStorage,
      let line = storage.attribute(.paragraphStyle, at: 0, effectiveRange: nil)
        as? NSParagraphStyle,
      line.minimumLineHeight == 20, line.maximumLineHeight == 20
    else { fatalError("line height") }
    until("fourth line") { caretVisible() }
    press("height")
    until("fourth line after shrinking") { scroll.frame.height == 50 && caretVisible() }
    check(50)
    press("height")
    until("restore height") { scroll.frame.height == 90 && caretVisible() }
    check(90)
    // A command commits composition. Resize the native view directly
    // to exercise a geometry change while the input method is active.
    area.setMarkedText(
      "かな", selectedRange: NSRange(location: 2, length: 0),
      replacementRange: area.selectedRange())
    let mark = area.markedRange()
    let composing = area.selectedRange()
    precondition(area.hasMarkedText() && caretVisible())
    for height: CGFloat in [50, 90] {
      scroll.setFrameSize(NSSize(width: 240, height: height))
      window.layoutIfNeeded()
      precondition(scroll.frame.height == height && caretVisible())
      precondition(window.firstResponder === area && area.markedRange() == mark)
      precondition(area.selectedRange() == composing)
    }
    check(90)
    area.insertText("仮名", replacementRange: mark)
    edits += 1
    until("converted text") { host.snapshot?.text(id) == "One\nTwo\nThree\nFour仮名" }
    replace("One\nTwo\nThree\nFour\nFive\nSix")
    check(90)
    until("scroll at cap") {
      area.frame.height >= 130 && scroll.contentView.bounds.maxY >= 123
    }
    // Narrowing wraps the same draft below the height limit.
    let phrase = "One two three four five six seven eight nine ten eleven twelve"
    replace(phrase)
    until("wide caret") { caretVisible() }
    let selection = area.selectedRange()
    press("width")
    until("narrow reflow") { scroll.frame.width == 88 && scroll.frame.height == 90 }
    until("visible last line after reflow") { caretVisible() }
    precondition(window.firstResponder === area && area.selectedRange() == selection)
    press("width")
    until("wide again") { scroll.frame.width == 240 && caretVisible() }
    precondition(area.string == phrase && host.snapshot?.text(count) == "Edits \(edits)")
    // Scrolling away from the insertion point opts out of following it.
    replace(String(repeating: phrase + " ", count: 4))
    until("long draft") { scroll.frame.height == 90 && caretVisible() }
    scroll.contentView.scroll(to: .zero)
    scroll.reflectScrolledClipView(scroll.contentView)
    precondition(!caretVisible())
    press("width")
    until("reading earlier lines") { scroll.frame.width == 88 }
    guard scroll.documentVisibleRect.minY == 0, !caretVisible() else {
      fatalError("narrowing pulled the reader back to the caret")
    }
    press("width")
    until("restore earlier lines") { scroll.frame.width == 240 }
    precondition(scroll.documentVisibleRect.minY == 0)
    replace("One two three four")
    check(30)
    until("reset scroll") { scroll.contentView.bounds.minY == 0 }
    press("width")
    until("narrow") { scroll.frame.width == 88 }
    check(50, width: 88)
    press("width")
    until("wide") { scroll.frame.width == 240 }
    check(30)
    precondition(window.makeFirstResponder(area))
    area.setMarkedText(
      "あ", selectedRange: NSRange(location: 1, length: 0),
      replacementRange: NSRange(location: 0, length: area.string.utf16.count))
    precondition(area.hasMarkedText())
    check(30)
    area.insertText("愛", replacementRange: area.markedRange())
    edits += 1
    until("commit") { host.snapshot?.text(id) == "愛" }
    check(30)
    press("clear")
    until("clear") { area.string.isEmpty }
    check(50)

    let probe = PasteArea(nodeId: id, frame: NSRect(x: 0, y: 0, width: 200, height: 80))
    host.addSubview(probe)
    defer { probe.removeFromSuperview() }
    probe.string = "a draft"
    func pasteKey(_ flags: NSEvent.ModifierFlags) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: "V", charactersIgnoringModifiers: "V", isARepeat: false,
        keyCode: 9)!
    }
    let shortcut = pasteKey([.command, .shift])
    precondition(window.makeFirstResponder(area))
    precondition(!probe.performKeyEquivalent(with: shortcut))
    precondition(window.makeFirstResponder(probe))
    probe.setSelectedRange(NSRange(location: 2, length: 5))
    probe.isEditable = false
    _ = probe.performKeyEquivalent(with: shortcut)
    probe.isEditable = true
    _ = probe.performKeyEquivalent(with: pasteKey([.command, .control, .shift]))
    precondition(probe.pastes == 0)
    probe.setSelectedRange(NSRange(location: 2, length: 5))
    guard probe.performKeyEquivalent(with: shortcut), probe.pastes == 1,
      probe.string == "a plain 🌊", probe.selectedRange().location == probe.string.utf16.count
    else { fatalError("plain paste did not replace the selection") }
    until("paste undo") { probe.editorUndo.canUndo }
    probe.undo(nil)
    precondition(probe.string == "a draft")
    probe.setSelectedRange(NSRange(location: 2, length: 5))
    probe.keyDown(with: shortcut)
    precondition(probe.pastes == 2 && probe.string == "a plain 🌊")
  }
}

@MainActor private func checkFixedEditor(_ scroll: SceneTextAreaScroll, in window: NSWindow) {
  let editor = scroll.textArea
  let end = NSRange(location: editor.string.utf16.count, length: 0)
  let frame = scroll.frame
  let selection = editor.selectedRange()
  editor.scrollToEndOfDocument(nil)
  for extra: CGFloat in [0, 10.5, 14, 0] {
    scroll.additionalSafeAreaInsets.bottom = extra
    window.layoutIfNeeded()
    let clip = scroll.contentView
    let rect = editor.firstRect(forCharacterRange: end, actualRange: nil)
    let local = editor.convert(window.convertFromScreen(rect), from: nil)
    let last = clip.bounds.maxY - clip.contentInsets.bottom
    guard local.height > 0, local.minY >= clip.bounds.minY,
      abs(last - local.maxY - editor.textContainerInset.height) <= 1,
      clip.bounds.minY > 0, clip.contentInsets.bottom >= extra - 1,
      scroll.frame == frame, editor.selectedRange() == selection
    else {
      fatalError("Fixed editor at \(extra) cannot reach its last line \(local) in \(clip.bounds)")
    }
  }
  let clip = scroll.contentView
  editor.scroll(NSPoint(x: 0, y: clip.bounds.minY / 2))
  let middle = clip.bounds.minY
  precondition(middle > 0 && clip.bounds.maxY < editor.bounds.maxY)
  for extra: CGFloat in [10, 0] {
    scroll.additionalSafeAreaInsets.bottom = extra
    window.layoutIfNeeded()
    precondition(clip.bounds.minY == middle && editor.selectedRange() == selection)
  }
}
