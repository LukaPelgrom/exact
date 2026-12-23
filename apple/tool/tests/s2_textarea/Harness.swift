import Foundation
import UIKit

func drawsItsOwnText(_ view: UIView) -> Bool { view is UITextField || view is UITextView }

// The snapshot double keeps placeholder strings in Swift, outside the C byte buffer.
func stringBytes(_ read: (()) -> String) -> String { read(()) }
func exact_snapshot_side_text(_ snapshot: Snapshot, _ table: UInt32, _ node: UInt64, _: ())
  -> String
{
  precondition(table == SceneTable.fieldhints.rawValue)
  return snapshot.placeholders[UInt32(node)] ?? ""
}

extension ExactSceneNode {
  init(node: UInt32, generation: UInt32, flags: UInt32) {
    self.init()
    self.node = node
    self.generation = generation
    kind = SceneKind.field.rawValue
    self.flags = flags
  }
}

typealias MarkdownTextAreaBase = GrowingTextArea

// The Rust bridge has a separate UTF-16 wire test. This double makes the
// delegate boundary observable without linking an engine into the probe.
func exact_mac_markdown(
  _: UnsafePointer<CChar>, _: Int, _ start: UInt32, _ end: UInt32, _ command: String, _: String
) -> UnsafeMutablePointer<CChar>? {
  switch (command, start, end) {
  case ("selection", 2, 5), ("selection", 1, 5):
    return strdup("{\"formats\":\"\",\"unavailable\":\"code\"}")
  case ("selection", 4, 7), ("selection", 3, 7):
    return strdup("{\"formats\":\"bold\",\"unavailable\":\"\"}")
  case ("bold", 2, 5):
    return strdup("{\"replacements\":[[2,2,\"**\"],[5,5,\"**\"]],\"selection\":[4,7]}")
  case ("bold", 1, 5):
    return strdup("{\"replacements\":[[1,1,\"**\"],[5,5,\"**\"]],\"selection\":[3,7]}")
  case ("newline", 4, 6):
    return strdup("{\"selection\":[3,3],\"replacements\":[[2,8,\"\\n\"]]}")
  case ("paragraph", 7, 7):
    return strdup("{\"selection\":[9,9],\"replacements\":[[7,7,\"\\n\\n\"]]}")
  default: return nil
  }
}
func exact_mac_markdown_free(_ result: UnsafeMutablePointer<CChar>) { free(result) }

final class ShownAuthority {
  let raw = OpaquePointer(bitPattern: 0x100)!
}
struct ShownTarget {
  var target: ExactSceneTarget
  let authority = ShownAuthority()
}
struct NativeTarget {
  let target: ExactSceneTarget
}
struct FieldCapture {
  var isSecure = false
  static func editing(_ field: UITextField, allowed: Bool, marked: Bool) -> Self { Self() }
  func extending(_ field: UITextField) -> Self { self }
}
struct FieldComposition {
  var candidate: String?
  var atAssignment: String?
  var settlementText: String? { atAssignment ?? candidate }
}
func fieldComposition(_ text: String, _ capture: FieldCapture) -> FieldComposition {
  FieldComposition(candidate: text)
}
// The session double consumes each pending edit in runPosted, before settlement.
func exact_session_field_edit_queued(_: UnsafeMutableRawPointer, _: UInt32, _: UInt32) -> Bool {
  false
}

@MainActor
func postFieldText(
  _ session: UnsafeMutableRawPointer, _ target: UnsafePointer<ExactSceneTarget>,
  _ identity: OpaquePointer, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
  _ capture: FieldCapture, _ queued: UnsafeMutablePointer<Bool>
) -> Bool {
  let text =
    bytes.map { String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self) }
    ?? ""
  let host = Unmanaged<SessionView>.fromOpaque(session).takeUnretainedValue()
  precondition(host.pending == nil)
  host.pending = (target.pointee, text, .input)
  queued.pointee = true
  return true
}

@MainActor
func searchKeyboardDefaults(
  _ field: UITextField, _ keyboard: inout UIKeyboardType,
  _ correction: inout UITextAutocorrectionType
) {}
final class Snapshot {
  var hintReads = 0
  var raw: Snapshot { self }
  var header = ExactSceneHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var texts: [UInt32: String] = [:]
  var fonts: [UInt32: Float] = [:]
  var styles: [UInt32: ExactSceneTextStyle] = [:]
  var colours: [UInt32: ExactSceneTextColour] = [:]
  var insets: [UInt32: ExactSceneFieldInsets] = [:]
  var hints: [UInt32: ExactSceneFieldHints] = [:]
  var placeholders: [UInt32: String] = [:]
  var inertIds = Set<UInt32>()

  init() {
    header.revision = 17
    header.generation = 1
    for id: UInt32 in [1, 2, 3] {
      var row = ExactSceneFieldHints()
      row.node = id
      row.capitalization = 1
      row.returnkey = 1
      hints[id] = row
    }
  }

  func setDirection(_ id: UInt32, rtl: Bool) {
    if rtl {
      nodes[id]!.flags |= SceneFlag.layoutRtl
    } else {
      nodes[id]!.flags &= ~SceneFlag.layoutRtl
    }
    var row = ExactSceneTextStyle()
    row.node = id
    row.direction = (rtl ? SceneKernelDirection.rtl : .ltr).rawValue + 1
    if rtl { row.alignment = SceneKernelTextAlign.right.rawValue + 1 }
    styles[id] = row
  }

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func node(_ id: Int64) -> ExactSceneNode? { UInt32(exactly: id).flatMap { nodes[$0] } }
  func parent<T>(_ id: T) -> Int64 { -1 }
  func text(_ id: UInt32) -> String { texts[id] ?? "" }
  func font(_ id: UInt32) -> Float? { fonts[id] }
  func inert(_ id: UInt32) -> Bool { inertIds.contains(id) }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool {
    !inert(id) && node(id)?.generation == generation
  }
  func shown(_ target: ExactSceneTarget) -> ShownTarget? { ShownTarget(target: target) }
  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    nodes[id].map {
      NativeTarget(
        target: ExactSceneTarget(revision: header.revision, node: id, generation: $0.generation))
    }
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .chromeitem: return ExactSceneChromeItem() as? T
    case .fieldhints:
      hintReads += 1
      return hints[id] as? T
    case .textcolour: return colours[id] as? T
    case .fieldinsets: return insets[id] as? T
    case .textstyle: return styles[id] as? T
    default: return nil
    }
  }
}

final class TestWindow: UIWindow {
  override var isKeyWindow: Bool { true }
}

// This probe runs without UIApplication to dispatch target actions.
private final class ReplyField: UITextField {
  var forwardEdits = false
  var onFocus: (() -> Void)?

  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    onFocus?()
    return true
  }

  // UIKit can deliver a pending key while the host clears the selection.
  var pendingKey: String?
  override var selectedTextRange: UITextRange? {
    didSet {
      if selectedTextRange == nil { deliverKey() }
    }
  }
  func deliverKey() {
    guard let key = pendingKey else { return }
    pendingKey = nil
    insertText(key)
  }
  override func sendAction(_ action: Selector, to target: Any?, for event: UIEvent?) {
    if forwardEdits, action == #selector(SessionView.edit(_:)), let host = target as? SessionView {
      host.edit(self)
    } else {
      super.sendAction(action, to: target, for: event)
    }
  }
}

final class SessionView: UIView {
  var session: UnsafeMutableRawPointer? { Unmanaged.passUnretained(self).toOpaque() }
  var commands: (words: [(UInt32, UInt32)], receipt: ExactSceneAcknowledgement?)?

  func drainCommands(
    _ buffer: UnsafeMutableRawPointer, _ receive: Receive, _ receipt: ExactSceneAcknowledgement?
  ) -> UInt32 {
    guard let commands else { return 0 }
    if let expected = commands.receipt {
      guard let receipt, expected.session == receipt.session,
        expected.generation == receipt.generation, expected.revision == receipt.revision
      else { return 0 }
    } else if receipt != nil {
      return 0
    }
    self.commands = nil
    for (kind, argument) in commands.words { receive(buffer, kind, argument) }
    return UInt32(commands.words.count)
  }

  var pending: (ExactSceneTarget, String, FieldPost)?
  var posts: [(ExactSceneTarget, String, FieldPost)] = []
  var focus: [(UInt32, SceneNativeEvent)] = []
  var typographyCache: AnyObject?
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var fieldValues: [UInt32: String] = [:]
  enum FieldUpdate { case input, assignment, composition }
  var dirtyFields: [UInt32: (text: String?, source: FieldUpdate)] = [:]
  var changeDrafts: [UInt32: FieldChangeDraft] = [:]
  var composingFields: [UInt32: FieldComposition] = [:]
  var postedRuns = 0
  weak var caretRequest: UIView?
  var caretRequests = 0
  let textAreaSelections = TextAreaSelections()
  var commits: [String] = []
  var selections: [(UInt32, UInt64, String)] = []
  var acknowledgement: CFRunLoopObserver?

  var writes: [UInt32: Int] = [:]
  func worked(_ kind: String, _ id: UInt32) {
    if kind == "field-write" { writes[id, default: 0] += 1 }
  }
  var listenEdits = true
  func listensToFieldEdits() -> Bool { listenEdits }
  func refuse(_ msg: String) {}
  func rememberFloatingSearch(_ field: UITextField) {}
  func nativeSearchField(_ view: UIView?) -> Bool { false }
  func preserveSearchFont(_ field: UITextField, _ scene: Snapshot, _ id: UInt32) -> Bool { false }
  func sessionError() -> String { "err" }
  func runPosted(shown: Bool = false) {
    guard shown, let (target, value, kind) = pending, let snapshot,
      target.revision == snapshot.header.revision,
      snapshot.acceptsTarget(target.node, generation: target.generation)
    else { preconditionFailure("missing or stale field post") }
    pending = nil
    posts.append((target, value, kind))
  }
  func platformFont(_ id: UInt32) -> UIFont {
    UIFont.systemFont(ofSize: CGFloat(snapshot?.font(id) ?? 16))
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor {
    UIColor(
      red: CGFloat(light >> 24 & 255) / 255,
      green: CGFloat(light >> 16 & 255) / 255,
      blue: CGFloat(light >> 8 & 255) / 255,
      alpha: CGFloat(light & 255) / 255
    )
  }
  func deliverFieldInput(
    _ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ delivered: String,
    _ capture: FieldCapture
  ) {
    guard let shown = snapshot?.shown(target) else {
      settleFields()
      return
    }
    _ = deliverText(shown, delivered, capture: capture)
  }
  @discardableResult func nativeInput(
    _ target: NativeTarget, _ kind: SceneNativeEvent, request: UInt64, value: String
  ) -> Bool {
    if kind == .selectionchange { selections.append((target.target.node, request, value)) }
    if kind == .compositionend { commits.append("\(request) \(value)") }
    if kind == .markedinput { posts.append((target.target, value, .marked)) }
    return true
  }
  func nativeInput(_ target: NativeTarget, _ kind: SceneNativeEvent) {
    focus.append((target.target.node, kind))
  }
  func compositionCapture(_ id: UInt32, extending capture: FieldCapture) -> FieldCapture { capture }
  func retainCompositionCapture(_ id: UInt32, _ capture: FieldCapture) {}
  func clearCompositionCapture(_ id: UInt32) {}
  func consumeQueuedFieldCapture(_ id: UInt32, _ capture: FieldCapture) {}
  func holdUnpostedFieldCapture(_ id: UInt32, _ field: UITextField, _ composition: FieldComposition)
  {}
  func unpostedFieldCapture(_ field: UITextField, matching value: String) -> FieldCapture? { nil }
  func clearUnpostedFieldCapture(_ field: UITextField) {}
}

@MainActor
private func setSceneTraits<T: UIView>(_: T, _ view: UIView, _ traits: UIAccessibilityTraits) {
  view.accessibilityTraits = traits
}

typealias Receive = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void

@MainActor
func takeFieldCommands(
  _ owner: UnsafeMutableRawPointer, _ buffer: UnsafeMutableRawPointer, _ receive: Receive
) -> UInt32 {
  let host = Unmanaged<SessionView>.fromOpaque(owner).takeUnretainedValue()
  return host.drainCommands(buffer, receive, nil)
}

@MainActor
func acknowledgeFieldCommands(
  _ owner: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement,
  _ buffer: UnsafeMutableRawPointer, _ receive: Receive
) -> UInt32 {
  let host = Unmanaged<SessionView>.fromOpaque(owner).takeUnretainedValue()
  return host.drainCommands(buffer, receive, ack)
}

@MainActor enum KeyboardHost {
  static func revealInsertionPoint(_ input: UIView & UITextInput, in owner: SessionView) {
    owner.caretRequest = input
    owner.caretRequests += 1
  }
  static func owns(_ input: UIView, in view: SessionView) -> Bool { input.isDescendant(of: view) }
  static func firstResponder(in view: UIView) -> UIView? {
    if view.isFirstResponder { return view }
    for child in view.subviews {
      if let input = firstResponder(in: child) { return input }
    }
    return nil
  }
}

@main
@MainActor
struct TextAreaProbeMain {
  nonisolated static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let window = TestWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    window.makeKeyAndVisible()
    window.layoutIfNeeded()
    let s = host.snapshot!

    // Stand in for a trait owned by UIKit. An empty scene update must leave it in place.
    for editor in [SceneTextArea(frame: .zero), GrowingTextArea(frame: .zero)] {
      editor.accessibilityTraits = .header
      setSceneTraits(host, editor, [])
      check(editor.accessibilityTraits.contains(.header), "scene replaced native editor traits")
      editor.textInputApplyEnabled(false, editable: true, readonly: false)
      setSceneTraits(host, editor, .notEnabled)
      check(editor.accessibilityTraits.contains([.header, .notEnabled]), "disabled editor traits")
      setSceneTraits(host, editor, [])
      check(!editor.accessibilityTraits.contains(.notEnabled), "inert alone is not disabled")
      editor.textInputApplyEnabled(true, editable: true, readonly: true)
      check(!editor.accessibilityTraits.contains(.notEnabled), "readonly editor reported disabled")
      setSceneTraits(host, editor, .notEnabled)
      editor.textInputResetRecycled()
      check(
        editor.accessibilityTraits.contains(.header)
          && !editor.accessibilityTraits.contains(.notEnabled),
        "recycled editor kept scene traits")
    }

    checkTextMaterial(host)

    let single = ReplyField(frame: CGRect(x: 16, y: 20, width: 300, height: 40))
    single.tag = 1
    host.views[1] = single
    host.addSubview(single)
    host.installField(single)
    s.nodes[1] = ExactSceneNode(
      node: 1, generation: 3,
      flags: SceneFlag.editable | SceneFlag.fieldPolicy | SceneFlag.fieldComputed
        | SceneFlag.fieldInput
    )
    let rtl = CommandLine.arguments.contains("--rtl")
    s.setDirection(1, rtl: rtl)
    s.texts[1] = "Single"
    host.fieldFace(1)
    check(single.text == "Single", "UITextField initial controlled sync failed")

    let area = GrowingTextArea(frame: CGRect(x: 16, y: 80, width: 300, height: 120))
    area.tag = 2
    host.views[2] = area
    host.addSubview(area)
    host.installTextArea(area)
    s.nodes[2] = ExactSceneNode(
      node: 2, generation: 5,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldInput | SceneFlag.fieldFocus
        | SceneFlag.fieldBlur
    )
    s.setDirection(2, rtl: rtl)
    s.fonts[2] = 18
    s.colours[2] = ExactSceneTextColour(node: 2, light: 0x1122_33FF, dark: 0x1122_33FF)
    s.hints[2]!.coloured = 1
    s.hints[2]!.light = 0x8899_AAFF
    s.hints[2]!.dark = 0x8899_AAFF
    s.insets[2] = ExactSceneFieldInsets(node: 2, top: 3, right: 7, bottom: 5, left: 19)
    s.placeholders[2] = "Write, then fold"
    s.texts[2] = ""
    host.fieldFace(2)
    area.layoutIfNeeded()
    let expected: UIUserInterfaceLayoutDirection = rtl ? .rightToLeft : .leftToRight
    check(
      single.effectiveUserInterfaceLayoutDirection == expected
        && area.effectiveUserInterfaceLayoutDirection == expected, "editor direction mismatch")
    check(area.font?.pointSize == 18, "textarea font size must sync to 18pt")

    s.hints[2]!.content_sizing = 1
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(!area.isScrollEnabled, "a fitting composer must leave scrolling to its parent")
    area.text = Array(repeating: "line", count: 14).joined(separator: "\n")
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(area.isScrollEnabled, "an overflowing composer must scroll to keep its caret visible")
    area.contentOffset.y = 24
    area.text = ""
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(
      !area.isScrollEnabled && area.contentOffset == .zero,
      "a cleared composer must return to its origin")
    s.hints[2]!.content_sizing = 0
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(area.isScrollEnabled, "a fixed textarea keeps native scrolling")

    let placeholderLabel = area.subviews.compactMap { $0 as? UILabel }.first
    check(placeholderLabel != nil, "SceneTextArea must host placeholder UILabel")
    check(
      placeholderLabel?.isHidden == false, "placeholder must be visible when textarea text is empty"
    )
    check(placeholderLabel?.text == "Write, then fold", "placeholder text mismatch")

    check(
      area.textContainerInset == UIEdgeInsets(top: 3, left: 19, bottom: 5, right: 7)
        && area.textContainer.lineFragmentPadding == 0,
      "textarea must edit inside its scene content box")
    check(
      placeholderLabel?.frame.origin == CGPoint(x: 19, y: 3),
      "placeholder must use the same content origin")
    s.insets[2] = nil
    host.fieldFace(2)
    area.layoutIfNeeded()
    check(
      area.textContainerInset == .zero && placeholderLabel?.frame.origin == .zero,
      "removing the scene insets must clear the editor and placeholder together")

    s.texts[2] = "Line 1\nLine 2"
    host.fieldFace(2)
    check(
      area.text == "Line 1\nLine 2",
      "textarea must preserve embedded newlines; got \(String(describing: area.text))")
    check(placeholderLabel?.isHidden == true, "placeholder must hide when textarea has text")

    let owner = host.session!
    func acknowledgement() -> ExactSceneAcknowledgement {
      ExactSceneAcknowledgement(
        session: s.header.session, revision: s.header.revision, generation: s.header.generation)
    }
    func apply(_ words: [(UInt32, UInt32)], acknowledged: Bool = true) -> Bool {
      let receipt = acknowledged ? acknowledgement() : nil
      host.commands = (words, receipt)
      return host.applyFieldCommands(owner, receipt)
    }
    func select(_ id: UInt32) {
      check(
        apply([(60, id)], acknowledged: id != 1),
        id == 1 ? "missing direct selection command" : "missing acknowledged selection command")
    }
    func covers(_ editor: any TextInputView) -> Bool {
      guard editor.isFirstResponder, let range = editor.selectedTextRange else { return false }
      return editor.offset(from: editor.beginningOfDocument, to: range.start) == 0
        && editor.offset(from: range.end, to: editor.endOfDocument) == 0
    }
    // A stale presenter leaves the batch for the presenter that owns the scene.
    let receipt = acknowledgement()
    host.commands = ([(60, 99)], receipt)
    var staleReceipt = receipt
    staleReceipt.session ^= 1
    check(!host.applyFieldCommands(owner, staleReceipt), "wrong session drained the selection")
    staleReceipt = receipt
    staleReceipt.generation ^= 1
    check(!host.applyFieldCommands(owner, staleReceipt), "wrong generation drained the selection")
    staleReceipt = receipt
    staleReceipt.revision ^= 1
    check(!host.applyFieldCommands(owner, staleReceipt), "wrong revision drained the selection")
    check(host.applyFieldCommands(owner, receipt), "missing acknowledged selection command")
    check(!host.applyFieldCommands(owner, receipt), "selection command ran twice")
    check(!single.isFirstResponder && !area.isFirstResponder, "missing field stole focus")
    // Responder callbacks can retire a field before UIKit returns control.
    final class RetiringField: UITextField {
      override func becomeFirstResponder() -> Bool {
        guard super.becomeFirstResponder() else { return false }
        textInputHost?.views[1] = nil
        return true
      }
    }
    let retired = RetiringField(frame: single.frame)
    retired.tag = 1
    retired.text = "Old"
    host.views[1] = retired
    host.installField(retired)
    host.addSubview(retired)
    select(1)
    check(
      retired.isFirstResponder && host.views[1] == nil && !covers(retired),
      "selection reached a field retired during focus")
    retired.removeFromSuperview()
    host.views[1] = single
    select(1)
    check(covers(single), "selectText must focus and select the whole field")
    single.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0))
    check(single.markedTextRange != nil, "missing marked field text")
    select(1)
    select(2)
    check(
      single.isFirstResponder && single.markedTextRange != nil, "selection interrupted composition")
    for id: UInt32 in [1, 2] {
      let edit: [(UInt32, UInt32)] = [(61, id), (64, 120), (65, 0)]
      check(!apply(edit), "replacement interrupted composition")
    }
    check(
      single.isFirstResponder && single.markedTextRange != nil, "replacement committed marked text")
    single.unmarkText()
    s.nodes[2]!.flags |= SceneFlag.disabled
    select(2)
    check(single.isFirstResponder, "disabled field stole focus")
    s.nodes[2]!.flags &= ~SceneFlag.disabled
    area.isHidden = true
    select(2)
    check(single.isFirstResponder, "hidden field stole focus")
    area.isHidden = false
    s.inertIds.insert(2)
    select(2)
    check(single.isFirstResponder, "inert field stole focus")
    s.inertIds.remove(2)
    select(2)
    check(covers(area), "selectText must cover all lines")
    area.selectedRange = NSRange(location: 2, length: 0)
    host.applyEditorCommand(2, 2)
    check(area.selectedRange == NSRange(location: 2, length: 0), "plain focus moved the caret")
    _ = area.resignFirstResponder()
    host.focus.removeAll()
    host.posts.removeAll()
    single.text = "Single"
    host.settleFields()

    host.textFieldDidBeginEditing(single)
    host.textFieldDidEndEditing(single)
    check(host.focus.isEmpty, "unsubscribed field must not post")
    s.nodes[1]!.flags |= SceneFlag.fieldFocus
    host.textFieldDidBeginEditing(single)
    host.textFieldDidEndEditing(single)
    check(
      host.focus.count == 1 && host.focus[0].0 == 1 && host.focus[0].1 == .focus,
      "single-line field must deliver only the subscribed focus event")
    s.nodes[1]!.flags |= SceneFlag.fieldBlur
    s.inertIds.insert(1)
    host.textFieldDidBeginEditing(single)
    s.inertIds.remove(1)
    s.nodes[1]!.flags |= SceneFlag.disabled
    host.textFieldDidBeginEditing(single)
    s.nodes[1]!.flags &= ~SceneFlag.disabled
    let stale = UITextField()
    stale.tag = 1
    host.textFieldDidEndEditing(stale)
    check(host.focus.count == 1, "stale, disabled and inert editors must not post")
    host.textFieldDidEndEditing(single)
    check(
      host.focus.count == 2 && host.focus.last?.1 == .blur,
      "subscribed field must deliver blur once")

    checkEditSettlement(host, single, area)

    host.caretRequest = nil
    host.textViewDidBeginEditing(area)
    #if SCROLL
      check(host.caretRequest === area, "focus skipped the inline editor")
      host.caretRequest = nil
      host.textViewDidChangeSelection(area)
      check(host.caretRequest === area, "selection waited for a keystroke")
    #endif
    check(
      host.focus.count == 3 && host.focus.last?.0 == 2 && host.focus.last?.1 == .focus,
      "textarea focus event must post")
    area.text = "Line 1\nLine 2\nLine 3"
    host.textViewDidChange(area)
    check(
      host.posts.last?.0.node == 2 && host.posts.last?.1 == "Line 1\nLine 2\nLine 3",
      "textarea edit must post full multiline string; got \(host.posts)"
    )
    host.textViewDidEndEditing(area)
    check(
      host.focus.count == 4 && host.focus.last?.0 == 2 && host.focus.last?.1 == .blur,
      "textarea blur event must post")

    s.texts[2] = "Line 1\nLine 2\nLine 3"
    let observer = NotificationCenter.default.addObserver(
      forName: NSTextStorage.didProcessEditingNotification, object: area.textStorage, queue: nil
    ) { _ in check(false, "echoing a multiline edit rewrote text storage") }
    host.fieldFace(2)
    NotificationCenter.default.removeObserver(observer)
    host.settleFields()
    check(area.becomeFirstResponder(), "textarea refused focus")
    checkSelectionEvents(host, s, area)
    for (mark, range, assigned) in [
      ("aאבג", NSRange(location: 2, length: 1), "EngineOverwrite"),
      ("nihao", NSRange(location: 5, length: 0), "Settled"),
    ] {
      let end = area.textStorage.length
      area.selectedRange = NSRange(location: end, length: 0)
      s.hints[2]!.editor_events = 1
      area.setMarkedText(mark, selectedRange: range)
      host.textViewDidChangeSelection(area)
      settleSelection()
      check(host.selections.isEmpty, "a composing editor reported an unsettled selection")
      s.hints[2]!.editor_events = 0
      host.settleFields()
      let selection = NSRange(location: end + range.location, length: range.length)
      check(
        area.markedTextRange.flatMap { area.text(in: $0) } == mark
          && area.selectedRange == selection,
        "textarea refused the mark or its selection")
      let markedSnapshot = area.text
      s.texts[2] = assigned
      host.fieldFace(2)
      host.settleFields()
      check(
        area.text == markedSnapshot,
        range.length == 0
          ? "scene assignment overwrote the textarea mark at the caret"
          : "scene assignment overwrote the textarea mark")
      check(
        area.markedTextRange.flatMap { area.text(in: $0) } == mark,
        "scene assignment ended textarea composition")
      check(area.selectedRange == selection, "scene assignment moved the textarea selection")
      area.unmarkText()
      host.textViewDidChangeSelection(area)
      settleComposition(host, 2)
      check(
        area.text == assigned,
        "after IME composition ends, postponed engine value must settle; got \(String(describing: area.text))"
      )
    }

    checkMixedTextarea(host, s, area)
    checkMixedField(host, s, single)
    check(area.becomeFirstResponder(), "textarea refused focus")

    s.hints[2]!.content_sizing = 1
    area.frame.size.height = 100
    for insets: ExactSceneFieldInsets in [
      .init(node: 2, top: 3, right: 7, bottom: 5, left: 19),
      .init(node: 2, top: 0, right: 0, bottom: 0, left: 0),
    ] {
      s.insets[2] = insets
      s.texts[2] = "A"
      host.fieldFace(2)
      area.selectedRange = NSRange(location: 1, length: 0)
      let original = area.frame
      for lines in [2, 3, 4, 5, 6, 5, 4, 3, 2, 1] {
        let count = host.posts.count
        if lines > area.text.count { area.insertText("\n") } else { area.deleteBackward() }
        let expected = "A" + String(repeating: "\n", count: lines - 1)
        check(
          host.posts.count == count + 1 && host.posts.last?.1 == expected,
          "each insert or delete must deliver the complete value once")
        s.header.revision += 1
        s.texts[2] = host.posts.last?.1
        host.fieldFace(2)
        host.settleFields()
        area.setNeedsLayout()
        area.layoutIfNeeded()
        check(
          area.selectedRange == NSRange(location: lines, length: 0),
          "acknowledging a growing edit moved the caret")
        check(area.frame == original, "the editor must leave frame ownership to layout")
        if lines == 6 {
          check(area.isScrollEnabled, "editing through the cap must enable scrolling")
        }
        if lines == 1 {
          check(
            !area.isScrollEnabled && area.contentOffset == .zero,
            "deleting back to one line must return scrolling to the parent")
        }
      }
    }
    s.hints[2]!.content_sizing = 0

    s.nodes[2] = ExactSceneNode(
      node: 2, generation: 5,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldReadonly
    )
    area.textInputApplyEnabled(true, editable: true, readonly: true)
    check(area.isEditable == false, "readonly textarea must set UITextView.isEditable = false")
    check(
      host.textView(area, shouldChangeTextIn: NSRange(location: 0, length: 0), replacementText: "x")
        == false,
      "readonly textarea must refuse text changes in delegate"
    )
    area.textInputApplyEnabled(false, editable: true, readonly: false)
    check(
      area.isEditable == false && area.isUserInteractionEnabled == false,
      "disabled textarea must disable editing and interaction")

    checkMarkdownEditor(host, s, area.frame)

    let changeArea = SceneTextArea(frame: CGRect(x: 16, y: 220, width: 300, height: 100))
    changeArea.tag = 3
    host.views[3] = changeArea
    host.addSubview(changeArea)
    host.installTextArea(changeArea)
    s.nodes[3] = ExactSceneNode(
      node: 3, generation: 1,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldChange
    )
    s.texts[3] = "Initial"
    host.fieldFace(3)
    let countBefore = host.posts.count
    host.textViewDidBeginEditing(changeArea)
    changeArea.text = "Initial\nEdited"
    host.textViewDidChange(changeArea)
    check(host.posts.count == countBefore, "change-only textarea must defer post until blur")
    s.header.revision += 1
    host.textViewDidEndEditing(changeArea)
    check(
      host.posts.count == countBefore + 1 && host.posts.last?.0.node == 3
        && host.posts.last?.0.revision == s.header.revision
        && host.posts.last?.1 == "Initial\nEdited",
      "change-only textarea must flush draft on blur; got \(host.posts)"
    )

    for replace in [false, true] {
      host.textViewDidBeginEditing(changeArea)
      changeArea.text += "!"
      host.textViewDidChange(changeArea)
      check(
        host.textInputChangeDraftPending(UInt32(3)), "draft must exist before the scene changes")
      s.header.revision += 1
      if replace { s.nodes[3]?.generation += 1 } else { s.inertIds.insert(3) }
      host.textViewDidEndEditing(changeArea)
      check(host.posts.count == countBefore + 1, "inert and replaced fields must drop drafts")
      s.inertIds.remove(3)
    }

    checkSecureTraits(host, s, single)
    checkControlledReply(host, s, single)

    single.isSecureTextEntry = true
    host.resetRecycledInput(1, single)
    check(
      single.text == "" && host.dirtyFields[1] == nil && host.fieldValues[1] == nil,
      "recycled secure field retained its text or pending input")
    single.isSecureTextEntry = false

    host.resetRecycledInput(3, changeArea)
    check(changeArea.text == "", "resetRecycledInput must clear SceneTextArea text")
    check(
      host.fieldValues[3] == nil && host.dirtyFields[3] == nil,
      "resetRecycledInput must clear session field maps")

    // Restore the editor disabled by the policy test.
    s.nodes[2]!.flags =
      SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
      | SceneFlag.fieldComputed | SceneFlag.fieldInput
    area.textInputApplyEnabled(true, editable: true, readonly: false)
    for id: UInt32 in [1, 2] {
      let field = host.views[id] as! any TextInputView
      field.textInputText = "a🌊z"
      let words: [(UInt32, UInt32)] = [(61, id), (62, 1), (63, 3), (64, 120), (65, 3)]
      let before = host.posts.count
      check(
        apply(words),
        "replacement must reach the focused field")
      let caret = field.selectedTextRange.flatMap { range -> Int? in
        guard range.isEmpty else { return nil }
        return field.offset(from: field.beginningOfDocument, to: range.end)
      }
      check(
        caret == 2 && field.textInputText == "axz", "replace a UTF-16 range and move to its end")
      check(
        host.posts.count == before + 1 && host.posts.last?.0.node == id
          && host.posts.last?.1 == "axz",
        "each replacement must publish the result once")
    }
    area.undoManager?.undo()
    check(area.text == "a🌊z", "undo the multiline replacement in one step")
    area.selectedRange = NSRange(location: 1, length: 2)
    let live: [(UInt32, UInt32)] = [(61, 2), (64, 0x1F334), (64, 97), (65, 0)]
    let beforeLive = host.posts.count
    for flag in [SceneFlag.disabled, SceneFlag.fieldReadonly] {
      s.nodes[2]!.flags |= flag
      check(!host.replaceTextCommand(live[...]), "protected field accepted a replacement")
      s.nodes[2]!.flags &= ~flag
    }
    s.inertIds.insert(2)
    check(!host.replaceTextCommand(live[...]), "inert editor accepted a replacement")
    s.inertIds.remove(2)
    check(!host.replaceTextCommand(live.dropLast()), "unfinished edit took focus")
    let partial: [(UInt32, UInt32)] = [(61, 2), (62, 0), (65, 3)]
    check(!host.replaceTextCommand(partial[...]), "partial range took focus")
    var pending: TextReplacement?
    for (kind, word) in live {
      TextReplacement.consume(&pending, kind, word) { edit in
        for invalid in [NSRange(location: -1, length: 1), NSRange(location: 0, length: -1)] {
          check(edit.ranges(in: area.text, selected: invalid) == nil, "accepted negative range")
        }
      }
    }
    check(host.replaceTextCommand(live[...]), "live replacement lost focus")
    check(
      area.text == "a🌴az" && area.selectedRange == NSRange(location: 1, length: 3),
      "live replacement must preserve the selection over the new text")
    check(host.posts.count == beforeLive + 1, "refused replacements must not post")
    let replacements: [(UInt32, String, String)] = [
      (1, "a\r\nb", "ab"),
      (2, "a\r\nb", "a\nb"),
      (2, "a\r\n\u{0301}b", "a\n\u{0301}b"),
      (2, "a\r\u{0301}b", "a\n\u{0301}b"),
      (1, "a\n\u{0301}b", "a\u{0301}b"),
    ]
    for (id, input, inserted) in replacements {
      let field = host.views[id] as! any TextInputView
      s.texts[id] = "XY"
      host.fieldFace(id)
      host.settleFields()
      check(host.focusEditor(id), "focus for line break replacement")
      field.selectedTextRange = field.textInputRange(NSRange(location: 1, length: 0))
      let before = host.posts.count
      var words: [(UInt32, UInt32)] = [(61, id), (62, 1), (63, 1)]
      words += input.unicodeScalars.map { (64, $0.value) }
      words.append((65, 1))
      check(apply(words), "apply line break replacement")
      let value = "X\(inserted)Y"
      let posted = host.posts.dropFirst(before)
      check(
        posted.count == 1 && posted.first?.0.node == id && posted.first?.1 == value,
        "editor \(id) expected \(value.debugDescription) once, got \(posted.map { $0.1 })")
      s.header.revision += 1
      s.texts[id] = posted.first?.1
      host.fieldFace(id)
      host.settleFields()
      check(
        field.textInputText == value
          && field.textInputSelection == NSRange(location: 1, length: inserted.utf16.count)
          && field.selectedTextRange.flatMap { field.text(in: $0) } == inserted,
        "editor \(id) must select only the normalized replacement after echo")
    }
    check(host.focusEditor(2), "start the focus change in the textarea")
    s.header.revision = 0x1_0000_0004
    for id: UInt32 in [1, 2] {
      let field = host.views[id] as! any TextInputView
      field.textInputText = "a🌊z"
      func range(_ a: UInt32, _ b: UInt32) -> [(UInt32, UInt32)] {
        let low = UInt32(truncatingIfNeeded: s.header.revision)
        return [
          (67, id), (68, s.nodes[id]!.generation), (69, low), (70, 1), (71, a), (72, b), (73, 0),
        ]
      }
      func send(_ words: [(UInt32, UInt32)]) {
        _ = apply(words, acknowledged: id == 2)
      }
      func current() -> NSRange {
        let r = field.selectedTextRange!
        return NSRange(
          location: field.offset(from: field.beginningOfDocument, to: r.start),
          length: field.offset(from: r.start, to: r.end))
      }
      if id == 1 {
        single.onFocus = { s.header.revision += 1 }
        send([(2, id)] + range(1, 3))
        single.onFocus = nil
        check(
          s.header.revision == 0x1_0000_0005 && current().length == 0,
          "selection followed focus into a newer scene")
      }
      let valid = range(1, 3)
      send([(2, id)] + valid)
      check(
        field.isFirstResponder && current() == NSRange(location: 1, length: 2), "UTF16 selection")
      send(range(3, .max))
      check(current() == NSRange(location: 3, length: 1), "selection past end")
      send(range(.max, 2))
      let caret = NSRange(location: 1, length: 0)
      check(current() == caret, "reversed selection inside a surrogate")
      for part in [0, 1, 2, 3, 6] {
        var wrong = valid
        wrong[part].1 = part == 0 ? 3 - id : wrong[part].1 + 1
        send(wrong)
        check(field.isFirstResponder && current() == caret, "stale or directed selection")
      }
      send(Array(valid.dropLast()))
      send([valid.last!])
      send(Array(valid.prefix(4)) + [(61, id)] + Array(valid.suffix(3)))
      check(current() == caret, "partial selection")
      s.nodes[id]!.flags |= SceneFlag.disabled
      send(valid)
      s.nodes[id]!.flags &= ~SceneFlag.disabled
      s.inertIds.insert(id)
      send(valid)
      s.inertIds.remove(id)
      check(current() == caret && field.textInputText == "a🌊z", "protected selection")

      checkKanaSelection(host, id, field) { send([(2, id)] + range(1, 2)) }
      field.setMarkedText("仮", selectedRange: NSRange(location: 1, length: 0))
      let composing = current()
      send(range(0, 0))
      check(field.markedTextRange != nil && current() == composing, "selection changed marked text")
      field.unmarkText()
    }
    for case let input as TextInputView in host.views.values {
      input.textInputRetireDelegate()
    }
    check(single.delegate == nil && area.delegate == nil, "an editor kept its delegate")
    _ = window
    checkInputSelection()
    checkNormalizationEvents()
    print("S2_TEXTAREA_SIM_PASSED")
    exit(0)
  }

  static func settleSelection() {
    var drained = false
    DispatchQueue.main.async { drained = true }
    let deadline = Date().addingTimeInterval(2)
    while !drained && Date() < deadline {
      RunLoop.main.run(mode: .default, before: deadline)
    }
    check(drained, "the selection callback did not finish")
  }

  private static func checkSelectionEvents(
    _ host: SessionView, _ s: Snapshot, _ area: SceneTextArea
  ) {
    area.text = "B🌊c"
    area.selectedRange = NSRange(location: 1, length: 2)
    host.textViewDidChangeSelection(area)
    settleSelection()
    check(host.selections.isEmpty, "a textarea without selectionchange posted an event")
    s.hints[2]!.editor_events = 1
    host.textViewDidChangeSelection(area)
    s.nodes[2]!.generation += 1
    settleSelection()
    check(host.selections.isEmpty, "a recycled editor posted its old selection")
    host.textViewDidChangeSelection(area)
    settleSelection()
    let firstSelection = host.selections.last
    check(
      host.selections.count == 1 && firstSelection?.0 == 2 && (firstSelection?.1 ?? 0) > 0
        && firstSelection?.2 == "1 3 none change\nB🌊c",
      "textarea selection must carry UTF-16 offsets and source")
    area.selectedRange = NSRange(location: 3, length: 0)
    host.textViewDidChangeSelection(area)
    settleSelection()
    check(
      host.selections.count == 2 && host.selections[1].1 > host.selections[0].1
        && host.selections[1].2 == "3 3 none change\nB🌊c",
      "caret must advance the selection revision")
    area.text = s.texts[2]
    area.selectedRange = NSRange(location: area.text.utf16.count, length: 0)
    settleSelection()
    host.selections.removeAll()
    s.hints[2]!.editor_events = 0
  }

  private static func checkMarkdownEditor(_ host: SessionView, _ s: Snapshot, _ frame: CGRect) {
    // Only the current, writable source editor adds formatting to the system menu.
    let sourceEditor = MarkdownTextArea(frame: frame)
    sourceEditor.tag = 4
    host.views[4] = sourceEditor
    host.addSubview(sourceEditor)
    host.installTextArea(sourceEditor)
    s.nodes[4] = ExactSceneNode(
      node: 4, generation: 1,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldInput
    )
    let originalSource = "chapter"
    s.texts[4] = originalSource
    host.fieldFace(4)
    check(sourceEditor.becomeFirstResponder(), "source editor did not focus")
    let word = NSRange(2..<5)
    sourceEditor.selectedRange = word
    let suggested = [UIAction(title: "Cut") { _ in }, UIAction(title: "Copy") { _ in }]
    func menu() -> UIMenu? {
      let range = sourceEditor.selectedRange
      if #available(iOS 26.0, *) {
        let ranges = sourceEditor.selectedRanges.map { NSValue(range: $0) }
        return host.textView(
          sourceEditor, editMenuForTextInRanges: ranges, suggestedActions: suggested)
      }
      return host.textView(sourceEditor, editMenuForTextIn: range, suggestedActions: suggested)
    }
    check(menu() == nil, "plain textarea gained a format menu")
    var hints = ExactSceneFieldHints()
    hints.node = 4
    hints.markdown = 1
    s.hints[4] = hints
    let actions = menu()?.children ?? []
    check(actions.map { $0.title } == ["Cut", "Copy", "Format"], "system actions must survive")
    func bold(_ actions: [UIMenuElement]) -> UIAction {
      let formats = (actions.last as? UIMenu)?.children.compactMap { $0 as? UIAction } ?? []
      return formats.first { $0.title == "Bold" }!
    }
    let formats = (actions.last as? UIMenu)?.children ?? []
    for range in [
      NSRange(location: NSNotFound, length: 1), NSRange(location: 3, length: -1),
      NSRange(location: Int(UInt32.max) - 1, length: 2),
    ] {
      check(runMarkdown("text", range, "selection") == nil, "invalid Markdown range")
    }
    check(!formats.contains { $0.title == "Inline Code" }, "unavailable command was offered")
    let command = bold(actions)
    check(command.state == .off, "unformatted text marked bold")
    let sender = UIControl()
    let beforeFormat = host.posts.count
    func shiftReturn() -> UIKeyCommand? {
      sourceEditor.keyCommands?.first { $0.input == "\r" && $0.modifierFlags == .shift }
    }
    if #available(iOS 26.0, *) {
      let split = [NSRange(2..<3), NSRange(4..<5)]
      sourceEditor.selectedRanges = split
      check(
        sourceEditor.selectedRanges == split && sourceEditor.selectedRange == word,
        "selection did not split")
      check(menu() == nil, "multiple selections gained a format menu")
      s.hints[4]!.markdown = 2
      check(shiftReturn() == nil, "a split selection claimed Shift-Return")
      s.hints[4]!.markdown = 1
      sender.sendAction(command)
      check(sourceEditor.text == originalSource, "stale command formatted an unselected gap")
      sourceEditor.selectedRange = word
    }
    sourceEditor.delegate = nil
    check(menu() == nil, "detached source editor permitted a command")
    sourceEditor.delegate = host
    s.nodes[4]!.generation += 1
    sender.sendAction(command)
    check(sourceEditor.text == originalSource, "old menu edited another generation")
    s.nodes[4]!.generation -= 1
    sourceEditor.text = "section"
    sourceEditor.selectedRange = word
    sender.sendAction(command)
    check(sourceEditor.text == "section", "old menu edited different source")
    sourceEditor.text = originalSource
    sourceEditor.selectedRange = word
    s.inertIds.insert(4)
    check(menu() == nil, "inert source editor permitted a command")
    sender.sendAction(command)
    check(
      host.posts.count == beforeFormat && sourceEditor.text == originalSource,
      "refused formatting changed the field")
    s.inertIds.remove(4)
    func applyBold(_ action: UIAction, _ expected: String, _ selection: NSRange) {
      let original = sourceEditor.textInputText
      let before = host.posts.count
      sender.sendAction(action)
      check(
        sourceEditor.text == expected && sourceEditor.selectedRange == selection,
        "formatting lost the source or selection")
      check(
        host.posts.count == before + 1 && host.posts.last?.1 == expected,
        "formatting must deliver one complete edit")
      check(bold(menu()!.children).state == .on, "active format was lost")
      sourceEditor.undoManager?.undo()
      check(sourceEditor.text == original, "undo must remove both delimiters")
    }
    applyBold(command, "ch**apt**er", NSRange(4..<7))
    sourceEditor.text = "ab🌊cd"
    sourceEditor.selectedRange = NSRange(1..<5)
    applyBold(bold(menu()!.children), "a**b🌊c**d", NSRange(3..<7))
    sourceEditor.text = originalSource
    sourceEditor.selectedRange = word
    sourceEditor.setMarkedText("apt", selectedRange: NSRange(0..<3))
    check(sourceEditor.markedTextRange != nil && menu() == nil, "composition gained a format menu")
    sourceEditor.unmarkText()
    host.textViewDidChangeSelection(sourceEditor)
    settleComposition(host, 4)
    sourceEditor.selectedRange = word
    sourceEditor.isEditable = false
    check(menu() == nil, "read-only source editor permitted a command")
    sourceEditor.isEditable = true
    check(sourceEditor.becomeFirstResponder(), "Markdown editor did not focus")

    func pressReturn(_ expected: String, caret: Int, shift: Bool = false) {
      let before = host.posts.count
      if shift {
        let key = shiftReturn()
        guard let action = key?.action, key?.wantsPriorityOverSystemBehavior == true,
          sourceEditor.target(forAction: action, withSender: key) as? UIView === sourceEditor
        else {
          check(false, "Shift-Return did not reach the editor")
          return
        }
        // Without UIApplication, invoke the action UIKit chose.
        _ = sourceEditor.perform(action)
      } else {
        sourceEditor.insertText("\n")
      }
      check(
        sourceEditor.text == expected,
        "Return expected \(expected.debugDescription), got \(sourceEditor.text.debugDescription)")
      check(
        sourceEditor.selectedRange == NSRange(location: caret, length: 0), "Return lost its caret")
      check(
        host.posts.count == before + 1 && host.posts.last?.0.node == 4
          && host.posts.last?.1 == expected, "Return must deliver one complete edit")
    }
    for (mode, shift): (UInt32, Bool) in [(1, false), (2, false), (2, true), (0, false)] {
      sourceEditor.text = "🎵 note"
      sourceEditor.selectedRange = NSRange(location: 7, length: 0)
      s.hints[4]!.markdown = mode
      let expected = mode == 2 && !shift ? "🎵 note\n\n" : "🎵 note\n"
      pressReturn(expected, caret: expected.utf16.count, shift: shift)
      host.settleFields()
    }

    s.hints[4]!.markdown = 1
    sourceEditor.text = "A **🌊** B"
    sourceEditor.selectedRange = NSRange(4..<6)
    sourceEditor.undoManager?.removeAllActions()
    pressReturn("A \n B", caret: 3)
    sourceEditor.undoManager?.undo()
    check(sourceEditor.text == "A **🌊** B", "Undo must restore both delimiters")
    sourceEditor.undoManager?.redo()
    check(sourceEditor.text == "A \n B", "Redo must remove both delimiters")
    host.settleFields()
    check(sourceEditor.resignFirstResponder(), "Markdown editor did not blur")
    sourceEditor.removeFromSuperview()
  }

  private static func checkTextMaterial(_ host: SessionView) {
    // Native editor content must keep scrolling under a stationary material.
    let note = SceneTextArea(frame: CGRect(x: 16, y: 220, width: 300, height: 100))
    host.addSubview(note)
    note.font = .systemFont(ofSize: 17)
    note.textContainerInset = UIEdgeInsets(top: 24, left: 21, bottom: 24, right: 21)
    note.textContainer.lineFragmentPadding = 0
    note.text = String(repeating: "Line\n", count: 12)
    note.layoutIfNeeded()
    let nativeChildren = note.subviews
    let material = installMaterial(note)
    note.layoutIfNeeded()
    check(nativeChildren.allSatisfy { $0.superview === note }, "material captured editor content")
    let first = note.caretRect(for: note.beginningOfDocument)
    let start = note.convert(first, to: host)
    note.contentOffset.y = 42
    note.layoutIfNeeded()
    check(note.convert(first, to: host).minY == start.minY - 42, "the editor must scroll")
    func coversEditor() -> Bool {
      material.frame.size == note.bounds.size && material.frame.minX == note.bounds.minX
        && abs(material.frame.minY - note.bounds.minY) < 0.001
    }
    check(coversEditor(), "the material scrolled with the editor")
    note.frame.size.width = 260
    host.layoutIfNeeded()
    note.layoutIfNeeded()
    check(coversEditor(), "the material missed a resize: \(material.frame) for \(note.bounds)")
    // A rotation can move a background sideways without changing the text view's origin.
    material.frame.origin.x = note.textContainerInset.left
    note.setNeedsLayout()
    note.layoutIfNeeded()
    check(coversEditor(), "material kept the text inset after rotation")
    note.removeFromSuperview()
  }

  private static func checkEditSettlement(
    _ host: SessionView, _ single: UITextField, _ area: SceneTextArea
  ) {
    // Editing can outrun a reply. Leave a queued or newer value alone and roll back only
    // a rejected edit whose bytes are still in the editor.
    for input: TextInputView in [single, area] {
      let id = UInt32(input.tag)
      let baseline = input.textInputText
      let delivered = "e\u{301}"
      let live = "é"
      input.textInputText = delivered
      let posts = host.posts.count
      if let field = input as? UITextField {
        host.edit(field)
      } else {
        host.textViewDidChange(area)
      }
      check(
        host.posts.count == posts + 1 && host.posts.last?.0.node == id
          && host.posts.last?.1.utf8.elementsEqual(delivered.utf8) == true,
        "one edit must post the original bytes once for editor \(id), live \(Array(input.textInputText.utf8)), outputs \(host.posts)"
      )
      host.settleFields([id])
      check(input.textInputText.utf8.elementsEqual(delivered.utf8), "a queued edit was rolled back")
      input.textInputText = live
      host.settleFields([])
      check(
        input.textInputText.utf8.elementsEqual(live.utf8),
        "a newer spelling was overwritten in editor \(id)")
      host.dirtyFields[id] = (live, .input)
      host.settleFields([])
      check(input.textInputText == baseline, "a rejected edit survived settlement")
    }
  }

  private static func checkSecureTraits(
    _ host: SessionView, _ s: Snapshot, _ single: UITextField
  ) {
    let singleID = UInt32(single.tag)
    let ordinary = s.hints[singleID]!
    s.hints[singleID]!.capitalization = 0
    s.hints[singleID]!.correction_off = 1
    s.hints[singleID]!.secure = 1
    s.hints[singleID]!.editor_events = 1
    _ = host.applyTextInputHints(singleID, single)
    check(single.isSecureTextEntry, "the secure hint did not reach the field")
    check(single.becomeFirstResponder(), "secure field did not focus")
    check(
      !host.applyTextInputHints(singleID, single) && single.isSecureTextEntry,
      "reapplying identical secure input traits must not reload the keyboard")
    check(
      single.autocapitalizationType == .none && single.autocorrectionType == .no
        && single.spellCheckingType == .no, "a refresh restored suggestions on a secure field")
    single.text = "abc"
    single.selectAll(nil)
    host.textFieldDidChangeSelection(single)
    settleSelection()
    check(
      host.selections.last?.2 == "0 3 none change\n",
      "secure selection exposed text or lost its range")
    s.hints[singleID]!.editor_events = 0
    s.hints[singleID]!.returnkey = 0
    check(
      host.applyTextInputHints(singleID, single) && single.returnKeyType == .default,
      "a different Return key must refresh the secure field")
    s.hints[singleID] = ordinary
    check(
      host.applyTextInputHints(singleID, single) && !single.isSecureTextEntry
        && single.autocapitalizationType == .sentences, "ordinary text traits did not return")
  }

  private static func checkControlledReply(
    _ host: SessionView, _ s: Snapshot, _ single: ReplyField
  ) {
    single.forwardEdits = true
    defer { single.forwardEdits = false }
    // UIKit must see the replacement in the live editor. Only the typed keys go to the app.
    single.text = ""
    single.frame.size.width = 80
    let beforeReply = host.posts.count
    var edits = [String]()
    let observe = UIAction { _ in edits.append(single.text ?? "") }
    single.addAction(observe, for: .editingChanged)
    let typed = "abcdefghijklmnopq"
    let upper = typed.uppercased()
    single.insertText(typed)
    single.layoutIfNeeded()
    single.pendingKey = "7"
    s.texts[1] = upper
    host.fieldFace(1)
    host.settleFields()
    single.layoutIfNeeded()
    let caret = single.caretRect(for: single.endOfDocument)
    let visible = single.convert(caret, from: single.textInputView)
    check(single.bounds.intersects(visible), "uppercase reply hid the caret at \(visible)")
    single.deliverKey()
    single.removeAction(observe, for: .editingChanged)
    check(edits == [typed, upper, upper + "7"], "controlled reply reset the live editor: \(edits)")
    let posted = host.posts.dropFirst(beforeReply).map { $0.1 }
    check(posted == [typed, upper + "7"], "controlled input posted \(posted)")
  }

  private static func settleComposition(_ host: SessionView, _ id: UInt32) {
    let deadline = Date().addingTimeInterval(10)
    while host.composingFields[id] != nil && Date() < deadline {
      if !RunLoop.main.run(mode: .default, before: deadline) { break }
    }
    check(host.composingFields[id] == nil, "composition did not settle")
  }

  private static func checkMixedTextarea(
    _ host: SessionView, _ s: Snapshot, _ area: GrowingTextArea
  ) {
    // The emoji occupies two UTF-16 units. The middle Hebrew letter starts at offset four.
    s.setDirection(2, rtl: true)
    s.hints[2]!.content_sizing = 1
    s.texts[2] = "A😀Z"
    host.fieldFace(2)
    func checkAppearance(_ suffix: String = "") {
      check(
        area.semanticContentAttribute == .forceRightToLeft,
        "textarea lost its RTL direction\(suffix)")
      check(area.textAlignment == .right, "textarea lost its right alignment\(suffix)")
      check(area.returnKeyType == .done, "textarea missed the Done return key\(suffix)")
    }
    checkAppearance()
    area.selectedRange = NSRange(location: 3, length: 0)
    let beforeBidi = host.posts.count
    let areaWrites = host.writes[2]
    let mixed = "A😀אבגZ"
    s.hints[2]!.editor_events = 2
    area.setMarkedText("אבג", selectedRange: NSRange(location: 1, length: 1))
    func checkBidi(_ step: String) {
      checkAppearance(" \(step)")
      check(
        host.posts.count == beforeBidi + 1 && host.posts.last?.0.node == 2
          && host.posts.last?.1 == mixed && host.posts.last?.2 == .marked,
        "expected one mixed textarea edit \(step)")
      check(
        area.text == mixed && area.markedTextRange.flatMap { area.text(in: $0) } == "אבג",
        "mixed text or marked range changed \(step)")
      check(
        area.selectedRange == NSRange(location: 4, length: 1),
        "\(area.text ?? "") \(step) expected UTF-16 selection {4, 1}, got \(area.selectedRange)")
    }
    checkBidi("before echo")
    func lineHeight() -> CGFloat? {
      (area.textStorage.attribute(.paragraphStyle, at: 4, effectiveRange: nil) as? NSParagraphStyle)?
        .minimumLineHeight
    }
    let markedHeight = lineHeight()
    s.header.revision += 1
    s.texts[2] = host.posts.last?.1
    s.styles[2]!.line_height_set = 1
    s.styles[2]!.line_height = 36
    host.fieldFace(2)
    host.settleFields()
    checkBidi("after echo")
    check(markedHeight != 36 && lineHeight() == markedHeight, "restyled marked textarea text")
    area.unmarkText()
    host.textViewDidChangeSelection(area)
    host.textViewDidChange(area)
    settleComposition(host, 2)
    s.hints[2]!.editor_events = 0
    check(host.commits == ["12 אבג" + mixed], "expected one mixed textarea completion")
    func checkCommittedArea() {
      checkAppearance(" on commit")
      check(host.writes[2] == areaWrites, "rewrote the mixed textarea value on commit")
      check(
        area.markedTextRange == nil && area.text == mixed,
        "textarea commit changed the text or mark")
      check(
        area.selectedRange == NSRange(location: 4, length: 0),
        "textarea commit expected caret {4, 0}, got \(area.selectedRange)")
      check(host.posts.count == beforeBidi + 1, "commit repeated the mixed textarea edit")
    }
    checkCommittedArea()
    host.fieldFace(2)
    checkCommittedArea()
    check(lineHeight() == 36, "the next style pass missed the new line height")
    s.styles[2] = nil
    s.nodes[2]!.flags &= ~SceneFlag.layoutRtl
    host.fieldFace(2)
  }

  private static func checkMixedField(_ host: SessionView, _ s: Snapshot, _ single: UITextField) {
    s.setDirection(1, rtl: true)
    s.texts[1] = "א😀ז"
    s.hints[1]!.editor_events = 1
    host.fieldFace(1)
    func checkAppearance(_ suffix: String = "") {
      check(
        single.semanticContentAttribute == .forceRightToLeft,
        "field lost its RTL direction\(suffix)")
      check(single.textAlignment == .right, "field lost its right alignment\(suffix)")
      check(single.returnKeyType == .done, "field missed the Done return key\(suffix)")
    }
    checkAppearance()
    check(single.becomeFirstResponder(), "single-line editor refused focus")
    // The standalone probe has no UIApplication to route UIControl actions.
    let edit = NSStringFromSelector(#selector(SessionView.edit(_:)))
    check(
      single.actions(forTarget: host, forControlEvent: .editingChanged) == [edit],
      "single-line edit handler was not installed")
    func singleSelection() -> NSRange? {
      single.selectedTextRange.map {
        NSRange(
          location: single.offset(from: single.beginningOfDocument, to: $0.start),
          length: single.offset(from: $0.start, to: $0.end))
      }
    }
    guard let middle = single.position(from: single.beginningOfDocument, offset: 3),
      let range = single.textRange(from: middle, to: middle)
    else {
      check(false, "missing single-line position after the emoji")
      return
    }
    single.selectedTextRange = range
    let beforeSingle = host.posts.count
    let singleWrites = host.writes[1]
    single.setMarkedText("a中c", selectedRange: NSRange(location: 1, length: 1))
    host.edit(single)
    func checkSingle(_ step: String) {
      checkAppearance(" \(step)")
      check(
        host.posts.count == beforeSingle + 1 && host.posts.last?.0.node == 1
          && host.posts.last?.1 == "א😀a中cז" && host.posts.last?.2 == .marked,
        "expected one mixed single-line edit \(step)")
      check(
        single.text == "א😀a中cז" && single.markedTextRange.flatMap { single.text(in: $0) } == "a中c",
        "single-line text or mark changed \(step)")
      check(
        singleSelection() == NSRange(location: 4, length: 1),
        "single-line selection changed \(step)")
    }
    checkSingle("before echo")
    s.header.revision += 1
    s.texts[1] = host.posts.last?.1
    host.fieldFace(1)
    host.settleFields()
    checkSingle("after echo")
    host.textFieldDidChangeSelection(single)
    settleSelection()
    check(host.selections.isEmpty, "single-line selection exposed marked text")
    single.unmarkText()
    host.textFieldDidChangeSelection(single)
    host.edit(single)
    settleComposition(host, 1)
    checkAppearance(" on commit")
    check(host.writes[1] == singleWrites, "rewrote the mixed single-line value on commit")
    check(
      single.markedTextRange == nil && single.text == "א😀a中cז",
      "single-line commit changed the text or mark")
    guard let caret = singleSelection() else {
      check(false, "single-line commit lost the selection")
      return
    }
    check(
      caret == NSRange(location: 4, length: 0),
      "single-line commit expected caret {4, 0}, got \(caret)")
    check(host.posts.count == beforeSingle + 1, "commit repeated the mixed single-line edit")

    settleSelection()
    check(
      host.selections.count == 1 && host.selections.last?.0 == 1
        && host.selections.last?.2 == "4 4 none change\nא😀a中cז",
      "missing single-line selection after composition")
    let start = single.beginningOfDocument
    for (a, b) in [(0, 1), (1, 3), (3, 4), (4, 5)] {
      let left = single.position(from: start, offset: a)!
      let right = single.position(from: start, offset: b)!
      single.selectedTextRange = single.textRange(from: left, to: right)
      host.textFieldDidChangeSelection(single)
      settleSelection()
      check(
        host.selections.last?.2 == "\(a) \(b) none change\nא😀a中cז",
        "wrong UTF-16 selection at \(a)..<\(b) in a right-to-left field")
    }
    s.hints[1]!.editor_events = 0
    _ = host.applyTextInputHints(1, single)
    host.selections.removeAll()
    single.selectedTextRange = single.textRange(from: middle, to: middle)

    // A later assignment differs from the live mark. The equal echo above cannot expose an overwrite.
    single.setMarkedText("xyz", selectedRange: NSRange(location: 1, length: 1))
    host.edit(single)
    host.settleFields()
    let markedValue = single.text
    guard let selection = singleSelection(), selection.length == 1, single.markedTextRange != nil
    else {
      check(false, "single-line editor refused a second mark or its selection")
      return
    }
    s.header.revision += 1
    s.texts[1] = "Assigned"
    host.fieldFace(1)
    host.settleFields()
    check(single.text == markedValue, "scene assignment overwrote the single-line mark")
    check(
      single.markedTextRange.flatMap { single.text(in: $0) } == "xyz",
      "scene assignment ended single-line composition")
    check(singleSelection() == selection, "scene assignment moved the single-line selection")
    single.unmarkText()
    host.textFieldDidChangeSelection(single)
    settleComposition(host, 1)
    check(single.text == "Assigned", "single-line editor missed the postponed assignment")
    s.styles[1] = nil
    s.nodes[1]!.flags &= ~SceneFlag.layoutRtl
    host.fieldFace(1)
  }
}
