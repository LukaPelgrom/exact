extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window or wrong engine placement")
    }
    func id(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func view(_ name: String) -> NSView? { id(name).flatMap { host.views[$0] } }
    func wait(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() >= deadline { fatalError(label) }
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func resize(_ width: CGFloat) {
      window.setContentSize(NSSize(width: width, height: 520))
    }
    func press(_ name: String) {
      precondition(host.performAccessiblePress(id(name)!), name)
    }
    func layout(_ wide: Bool) -> Bool {
      host.snapshot?.text(id("layout")!) == (wide ? "Shortcuts" : "List")
    }
    resize(640)
    wait("home") { view("open")?.window === window && host.bounds.width == 640 && layout(false) }
    press("open")
    wait("covered list") {
      host.snapshot?.entries.map(\.column) == [0, 0] && view("row-50") != nil
    }
    let list = view("rows") as! SceneScrollView
    let row = view("row-50")!
    let clip = list.contentView
    let frame = list.frame
    let range = clip.scrollRange
    host.flushMacScrollReports()
    precondition(
      host.snapshot?.inert(list.nodeId) == true
        && host.deferredWrites[list] != nil)
    precondition(clip.scrollPosition.y == 0 && range.height == 8640)
    let before = host.scrollReports.postedCount
    resize(1000)
    wait("split") {
      layout(true) && host.snapshot?.entries.map(\.column) == [0, 1]
        && host.snapshot?.inert(list.nodeId) == false
    }
    host.flushMacScrollReports()
    precondition(view("rows") === list && view("row-50") === row)
    precondition(list.frame == frame && clip.scrollRange == range)
    guard clip.scrollPosition.y == 4500, host.deferredWrites[list] == nil,
      host.scrollReports.postedCount == before + 1, host.scrollReports.pending[list.nodeId] == nil
    else {
      fatalError(
        "split at \(clip.scrollPosition.y), deferred \(host.deferredWrites[list] != nil), reports \(host.scrollReports.postedCount - before)"
      )
    }
    precondition(row.isDescendant(of: list.flippedDoc) && !row.isHiddenOrHasHiddenAncestor)
    precondition(row.convert(row.bounds, to: list.flippedDoc).intersects(clip.documentVisibleRect))

    let filter = view("filter") as! SceneTextField
    let title = view("title") as! SceneTextField
    let detailFrame = title.frame
    for hidden in [true, false] {
      press("toggle")
      wait("sidebar visibility") { filter.isHiddenOrHasHiddenAncestor == hidden }
      precondition(view("title") === title && !title.isHiddenOrHasHiddenAncestor)
      precondition(title.frame == detailFrame && host.bounds.width == 1000)
      precondition(host.snapshot?.text(id("columns")!) == "Two" && layout(true))
    }
    func edit(_ field: SceneTextField, _ text: String, _ range: NSRange) {
      precondition(window.makeFirstResponder(field))
      let editor = field.activeEditor!
      editor.insertText(text, replacementRange: editor.selectedRange())
      editor.setSelectedRange(range)
      precondition(editor.string == text && editor.selectedRange() == range)
    }
    func split(_ wide: Bool) {
      resize(wide ? 1000 : 640)
      wait("split width") {
        host.snapshot?.entries.map(\.column) == [0, wide ? 1 : 0]
          && filter.isHiddenOrHasHiddenAncestor == !wide && layout(wide)
      }
    }
    func check(_ field: SceneTextField, _ range: NSRange) {
      guard field.isEnabled, field.acceptsFirstResponder, field.cell!.isAccessibilityElement(),
        field.cell!.isAccessibilityEnabled()
      else {
        fatalError("disabled field \(field.nodeId)")
      }
      guard let editor = field.activeEditor, window.firstResponder === editor else {
        fatalError("lost focus on \(field.nodeId)")
      }
      guard editor.selectedRange() == range else {
        fatalError("expected \(range), selected \(editor.selectedRange())")
      }
    }
    let blue = NSRange(4..<8)
    edit(filter, "red blue", blue)
    split(false)
    precondition(filter.activeEditor == nil)
    split(true)
    precondition(filter.stringValue == "red blue")
    check(filter, blue)

    let caret = NSRange(1..<1)
    filter.activeEditor!.setSelectedRange(caret)
    split(false)
    split(true)
    check(filter, caret)

    split(false)
    edit(title, "Note", NSRange(2..<2))
    split(true)
    check(title, NSRange(2..<2))

    let detail = title.activeEditor!
    detail.setMarkedText("海", selectedRange: caret, replacementRange: detail.selectedRange())
    let mark = detail.markedRange()
    precondition(detail.hasMarkedText())
    for wide in [false, true] {
      split(wide)
      precondition(window.firstResponder === detail && title.activeEditor === detail)
      precondition(detail.hasMarkedText() && detail.markedRange() == mark)
    }
    detail.unmarkText()

    let draft = view("draft") as! SceneTextField
    edit(draft, "red blue", blue)
    split(false)
    split(true)
    check(draft, blue)
    let editor = draft.activeEditor!
    editor.setMarkedText("海", selectedRange: caret, replacementRange: blue)
    precondition(draft.changeOnly && editor.hasMarkedText() && editor.string == "red 海")
    split(false)
    split(true)
    guard draft.activeEditor?.string == "red 海", !draft.isComposing else {
      fatalError("lost marked draft: \(draft.draftText)")
    }
    precondition(host.snapshot?.text(draft.nodeId) == "" && host.commitActiveFieldDraft())
    wait("draft committed after return") { host.snapshot?.text(draft.nodeId) == "red 海" }

    // A fixed field can be absent from both layout deltas.
    let fixed = view("fixed") as! SceneTextField
    func checkReturn() {
      check(fixed, blue)
      precondition(fixed.stringValue == "red blue")
    }
    edit(fixed, "red blue", blue)
    split(false)
    split(true)
    checkReturn()
    // A worker update or an appearance change can configure the field while it is inert.
    split(false)
    host.refreshAppearances(in: [fixed.nodeId])
    split(true)
    checkReturn()
    split(false)
    press("back")
    wait("detail popped") { !fixed.isHiddenOrHasHiddenAncestor }
    checkReturn()
    func dismissPreview(_ action: String) {
      press("preview")
      wait("full-screen preview") { fixed.isHiddenOrHasHiddenAncestor && view(action) != nil }
      press(action)
      wait("preview closed") { !fixed.isHiddenOrHasHiddenAncestor && layout(false) }
    }
    dismissPreview("close")
    checkReturn()
    wait("focus on each return") { host.snapshot?.text(id("visits")!) == "5" }
    dismissPreview("lock")
    precondition(!fixed.isEnabled && !fixed.cell!.isAccessibilityEnabled())
    precondition(!fixed.acceptsFirstResponder && fixed.activeEditor == nil)
  }
}
