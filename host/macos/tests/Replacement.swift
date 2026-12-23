import AppKit

func macViewIsDark(_ view: NSView) -> Bool { false }
final class SessionView {
  var changes: [String] = []
  var generation: UInt32 = 1
  var settled = true
  let isDarkAppearance = false
  @discardableResult func deliverFieldText(nodeId: UInt32, value: String) -> Bool {
    changes.append(value)
    return true
  }
  func prepareFieldTraversal(_ command: Selector, editor: NSTextView) {}
  func deliverFieldSubmit(nodeId: UInt32) {}
  func flushPendingFocusOut() {}
  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {}
  func noteFieldBlur(_ node: UInt32) {}
  func readsField(_ id: UInt32) -> Bool { true }
}
_ = NSApplication.shared
let host = SessionView()
var selections: [NSRange] = []
let view = SceneTextAreaView(nodeId: 1, frame: .zero)
view.selectionWatch.onChange = {
  precondition(!view.writingValue && host.changes.last == view.editSource)
  selections.append(view.selectedRange())
}
view.host = host
view.applyControlledValue("one")
view.insertText("!", replacementRange: NSRange(location: 3, length: 0))
view.applyControlledValue("one!")
precondition(view.editorUndo.canUndo)
view.isEditable = false
view.undo(nil)
precondition(view.string == "one!", "read-only undo")
view.isEditable = true
view.undo(nil)
precondition(view.string == "one" && host.changes == ["one!", "one"], "undo once")
precondition(selections == [view.selectedRange()], "undo selection")
view.isEditable = false
view.redo(nil)
precondition(view.string == "one", "read-only redo")
view.isEditable = true
view.redo(nil)
precondition(host.changes == ["one!", "one", "one!"], "redo once")
precondition(selections.count == 2 && selections.last == view.selectedRange(), "redo selection")
view.applyControlledValue("second")
precondition(!view.editorUndo.canUndo && !view.editorUndo.canRedo, "stale history")

struct SceneFlag { static let fieldReadonly: UInt32 = 2 }
struct Node {
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}
struct Snapshot {
  func node(_ id: UInt32) -> Node? { Node(generation: host.generation) }
}
func macFieldSettled(_ host: SessionView, _ node: Node) -> Bool { host.settled }
extension SessionView {
  var retired: Bool { false }
  var snapshot: Snapshot? { Snapshot() }
  var views: [UInt32: NSView] { [1: view] }
  func activeFocusedMacNodeId() -> UInt32? { 1 }
  func focusMacNodeById(_ id: UInt32, notifyEngine: Bool) -> Bool {
    window.makeFirstResponder(view)
  }
}
func macInputWindow(_ host: SessionView) -> NSWindow? { window }
func appSearchField(_ host: SessionView, _ id: UInt32) -> NSView? { nil }
func macFieldNodeId(_ field: NSView) -> UInt32? { 1 }
let window = NSWindow(
  contentRect: NSMakeRect(0, 0, 400, 200), styleMask: .titled, backing: .buffered, defer: false)
window.contentView = view
view.applyControlledValue("a🌊z")
let count = host.changes.count
MainActor.assumeIsolated {
  @MainActor func send(_ words: [(UInt32, UInt32)]) {
    var batch = MacTextReplacement(host, [1])
    for (kind, arg) in words {
      precondition(batch.consume(host, kind, arg))
    }
  }
  let words: [(UInt32, UInt32)] = [(61, 1), (62, 1), (63, 3), (64, 120), (65, 3)]
  var stale = MacTextReplacement(host, [1])
  host.generation += 1
  for (kind, arg) in words { precondition(stale.consume(host, kind, arg)) }
  host.settled = false
  send(words)
  host.settled = true
  send(Array(words.dropLast()))
  send([(65, 3)])
  send([(61, 1), (62, 1), (63, 2), (65, 1)])
  view.isEditable = false
  send(words)
  view.isEditable = true
  precondition(view.string == "a🌊z" && count == host.changes.count)
  send(words)
  precondition(view.string == "axz" && view.selectedRange() == NSRange(location: 2, length: 0))
  view.undo(nil)
  view.redo(nil)
  precondition(Array(host.changes.dropFirst(count)) == ["axz", "a🌊z", "axz"])
  view.setSelectedRange(NSRange(location: 1, length: 1))
  send([(61, 1), (64, 0x1F334), (65, 0)])
  precondition(view.string == "a🌴z" && view.selectedRange() == NSRange(location: 1, length: 2))
  for (input, inserted) in [("a\r\nb", "a\nb"), ("a\r\n\u{0301}b", "a\n\u{0301}b")] {
    view.applyControlledValue("XY")
    view.setSelectedRange(NSRange(location: 1, length: 0))
    let before = host.changes.count
    let start: [(UInt32, UInt32)] = [(61, 1), (62, 1), (63, 1)]
    send(start + input.unicodeScalars.map { (64, $0.value) } + [(65, 1)])
    let value = "X\(inserted)Y"
    precondition(Array(host.changes.dropFirst(before)) == [value], view.string.debugDescription)
    view.applyControlledValue(value)
    precondition(
      view.string == value
        && view.selectedRange() == NSRange(location: 1, length: inserted.utf16.count))
    precondition((view.string as NSString).substring(with: view.selectedRange()) == inserted)
  }
  print("AppKit replacement passed")
}
