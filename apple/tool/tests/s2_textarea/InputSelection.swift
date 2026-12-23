import UIKit

// A search bar can replace its editor. Keep the same one through the commit.
private final class SelectionBar: UISearchBar {
  let editor = SelectionSearchField(frame: CGRect(x: 0, y: 0, width: 320, height: 44))
  override var searchTextField: UISearchTextField { editor }
}

private protocol SelectionEditor: TextInputView {
  var active: Bool { get set }
}

private final class SelectionArea: SceneTextArea, SelectionEditor {
  var active = true
  override var isFirstResponder: Bool { active }
}

private final class SelectionField: UITextField, SelectionEditor {
  var active = true
  override var isFirstResponder: Bool { active }
}

private final class SelectionSearchField: UISearchTextField, SelectionEditor {
  var active = true
  override var isFirstResponder: Bool { active }
}

private typealias SearchListOrigin = Never
private func hatchFace(_ host: SessionView, _ id: UInt32, replacing: UIView) {}
private func revealSearchResults(_ host: SessionView, _ bar: UISearchBar) {}
private func applySearchGate(_ field: UITextField, _ snapshot: Snapshot, _ node: ExactSceneNode) {}
extension Snapshot {
  func name(_ id: UInt32) -> String? { nil }
}
extension SessionView {
  func testIdentifier(_ id: UInt32) -> String? { nil }
}

extension TextAreaProbeMain {
  static func checkInputSelection() {
    let frame = CGRect(x: 0, y: 0, width: 320, height: 44)
    let bar = SelectionBar(frame: frame)
    let header = SearchEvents()
    let editors: [(String, SelectionEditor)] = [
      ("textarea", SelectionArea(frame: frame, textContainer: nil)),
      ("plain", SelectionField(frame: frame)),
      ("standalone", SelectionSearchField(frame: frame)),
      ("header", bar.editor),
    ]
    for (name, field) in editors {
      let host = SessionView()
      let scene = host.snapshot!
      scene.nodes[1] = ExactSceneNode(
        node: 1, generation: 1, flags: SceneFlag.editable | SceneFlag.fieldInput)
      let edit: () -> Void
      let blur: () -> Void
      field.tag = 1
      host.views[1] = field
      if field === bar.editor {
        header.host = host
        header.id = 1
        header.generation = 1
        header.bind(bar.editor, host, scene)
        bar.delegate = header
        edit = { header.searchBar(bar, textDidChange: field.textInputText) }
        blur = { header.searchBarTextDidEndEditing(bar) }
      } else if let area = field as? SceneTextArea {
        scene.nodes[1]!.flags |= SceneFlag.fieldMultiline
        host.installTextArea(area)
        edit = { host.textViewDidChange(area) }
        blur = { host.textViewDidEndEditing(area) }
      } else if let single = field as? UITextField {
        host.installField(single)
        edit = { host.edit(single) }
        blur = { host.textFieldDidEndEditing(single) }
      } else {
        preconditionFailure("unknown selection editor")
      }
      func select(_ start: Int, _ end: Int) {
        let a = field.position(from: field.beginningOfDocument, offset: start)!
        let b = field.position(from: field.beginningOfDocument, offset: end)!
        field.selectedTextRange = field.textRange(from: a, to: b)
      }
      scene.hints[1]!.selection_change = 1
      enum Commit { case echo, replace, blur }
      for route in [Commit.echo, .replace, .blur] {
        if route == .replace && field is SceneTextArea { continue }
        scene.texts[1] = "a😀b"
        host.fieldFace(1)
        select(3, 3)
        settleSelection()
        check(host.selections.last?.2 == "3 3 none change\na😀b", "\(name) missed the initial caret")
        host.selections.removeAll()
        field.setMarkedText("a中c", selectedRange: NSRange(location: 1, length: 1))
        edit()
        scene.texts[1] = route == .replace ? "q" : field.textInputText
        host.fieldFace(1)
        host.settleFields()
        settleSelection()
        check(field.markedTextRange != nil && host.selections.isEmpty, "\(name) published a mark")
        commitFromTimer(field, blur: route == .blur ? blur : nil)
        settleSelection()
        switch route {
        case .echo:
          check(
            host.selections.map(\.2) == ["4 4 none change\na😀a中cb"],
            "\(name) must report the committed caret once")
        case .replace:
          check(
            host.selections.map(\.2) == ["1 1 none change\nq"],
            "\(name) must report only the deferred replacement")
        case .blur:
          check(host.selections.isEmpty, "\(name) published a selection after blur")
        }
      }
      field.active = true
      guard let field = field as? UITextField else { continue }
      for edits in [true, false] {
        host.listenEdits = edits
        scene.texts[1] = "a😀b"
        host.fieldFace(1)
        select(1, 3)
        settleSelection()
        host.selections.removeAll()
        scene.texts[1] = "q"
        host.fieldFace(1)
        settleSelection()
        check(
          field.textInputSelection == NSRange(location: 1, length: 0)
            && host.selections.map(\.2) == ["1 1 none change\nq"],
          "\(name) must report the replacement caret once with edits=\(edits)")
      }
      scene.hints[1]!.selection_change = 0
      scene.hints[2]!.selection_change = 1
      host.fieldFace(1)
      settleSelection()
      host.selections.removeAll()
      scene.hintReads = 0
      select(0, 1)
      settleSelection()
      check(
        scene.hintReads == 0 && host.selections.isEmpty,
        "\(name) observed a selection without a listener")
    }
  }

  // A timer lets the main queue drain before the search bar checks for a commit.
  private static func commitFromTimer(
    _ field: SelectionEditor, blur: (() -> Void)?
  ) {
    var finished = false
    let loop = CFRunLoopGetMain()
    let observer = CFRunLoopObserverCreateWithHandler(
      nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 10
    ) { _, _ in
      if field.markedTextRange == nil { DispatchQueue.main.async { finished = true } }
    }
    CFRunLoopAddObserver(loop, observer, .commonModes)
    defer { CFRunLoopObserverInvalidate(observer) }
    RunLoop.main.add(
      Timer(timeInterval: 0, repeats: false) { _ in
        MainActor.assumeIsolated {
          field.unmarkText()
          if let blur {
            field.active = false
            blur()
          }
        }
      }, forMode: .default)
    let deadline = Date().addingTimeInterval(5)
    while !finished && Date() < deadline {
      RunLoop.main.run(mode: .default, before: deadline)
    }
    check(finished, "composition did not settle")
  }
}
