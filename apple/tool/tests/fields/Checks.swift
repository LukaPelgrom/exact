import UIKit

final class FieldChecks {
  weak var host: SessionView?
  var stage = 0, comparisons = 0, failures: [String] = []
  init(_ host: SessionView) {
    self.host = host
    DispatchQueue.main.async { self.next() }
  }
  @MainActor func next() {
    let sheet = CommandLine.arguments.contains("--sheet")
    if let host, sheet || CommandLine.arguments.contains("--stack") {
      Task { @MainActor in await checkFocus(host, sheet: sheet) }
      return
    }
    if let host, CommandLine.arguments.contains("--composition") {
      return checkWord(host, step: 0)
    }
    guard let host = host, host.acknowledgement == nil, let snapshot = host.snapshot,
      let field = host.views.values.compactMap({ $0 as? UITextField }).first(where: {
        $0.accessibilityLabel == "Name"
      })
    else {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    let rtl = CommandLine.arguments.contains("--rtl")
    let direction: UISemanticContentAttribute = rtl ? .forceRightToLeft : .forceLeftToRight
    field.semanticContentAttribute = direction
    let expected = UITextField(frame: field.frame)
    expected.semanticContentAttribute = direction
    expected.font = field.font
    expected.placeholder = ["Your name", "Full name", ""][stage]
    expected.autocapitalizationType = [.words, .allCharacters, .sentences][stage]
    expected.textContentType = [UITextContentType.name, nil, nil][stage]
    expected.autocorrectionType = stage == 1 ? .no : .default
    expected.spellCheckingType = stage == 1 ? .no : .default
    expected.returnKeyType = [.next, .send, .done][stage]
    expected.keyboardType = [.default, .emailAddress, .default][stage]
    expected.isSecureTextEntry = false
    host.addSubview(expected)
    expected.layoutIfNeeded()
    defer { expected.removeFromSuperview() }
    func placeholderInk(_ field: UITextField) -> UIColor? {
      guard let value = field.attributedPlaceholder, value.length > 0 else { return nil }
      return value.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor
    }
    func sameInk(_ a: UITextField, _ b: UITextField) -> Bool {
      func components(_ field: UITextField) -> [CGFloat]? {
        guard let ink = placeholderInk(field)?.resolvedColor(with: host.traitCollection) else {
          return nil
        }
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        guard ink.getRed(&r, green: &g, blue: &b, alpha: &a) else { return nil }
        return [r, g, b, a]
      }
      let x = components(a)
      let y = components(b)
      if x == nil || y == nil { return x == y }
      return zip(x!, y!).allSatisfy { abs($0 - $1) < 0.000001 }
    }
    let rows: [(String, Bool)] = [
      (
        "direction",
        field.effectiveUserInterfaceLayoutDirection == (rtl ? .rightToLeft : .leftToRight)
      ),
      ("placeholder", field.placeholder == expected.placeholder),
      ("capitalization", field.autocapitalizationType == expected.autocapitalizationType),
      ("content", field.textContentType == expected.textContentType),
      ("correction", field.autocorrectionType == expected.autocorrectionType),
      ("spellcheck", field.spellCheckingType == expected.spellCheckingType),
      ("return", field.returnKeyType == expected.returnKeyType),
      ("keyboard", field.keyboardType == expected.keyboardType),
      ("secure", field.isSecureTextEntry == expected.isSecureTextEntry),
      ("platform placeholder colour", sameInk(field, expected)),
    ]
    let insets = [
      UIEdgeInsets(top: 14, left: 14, bottom: 14, right: 14),
      UIEdgeInsets(top: 3, left: 19, bottom: 5, right: 7),
      .zero,
    ][stage]
    let content = field.bounds.inset(by: insets)
    if host.seeded("field-drops-insets") {
      (field as? InsetTextField)?.contentInsets = .zero
    }
    for (name, actual, reference) in [
      ("text", field.textRect(forBounds: field.bounds), expected.textRect(forBounds: content)),
      (
        "editing", field.editingRect(forBounds: field.bounds),
        expected.editingRect(forBounds: content)
      ),
      (
        "placeholder", field.placeholderRect(forBounds: field.bounds),
        expected.placeholderRect(forBounds: content)
      ),
    ] {
      comparisons += 1
      if actual != reference {
        failures.append("stage \(stage) \(name) rect \(actual), expected \(reference)")
      }
    }
    for (name, equal) in rows {
      comparisons += 1
      if !equal { failures.append("stage \(stage) \(name)") }
    }
    if let tinted = host.views.values.compactMap({ $0 as? UITextField }).first(where: {
      $0.accessibilityLabel == "Tinted"
    }) {
      let reference = UITextField(frame: tinted.frame)
      reference.placeholder = "Hint"
      if stage < 2 {
        reference.attributedPlaceholder = NSAttributedString(
          string: "Hint",
          attributes: [
            .foregroundColor: stage == 0
              ? UIColor(red: 1, green: 0, blue: 0, alpha: 128 / 255) : UIColor.blue
          ])
      }
      host.addSubview(reference)
      reference.layoutIfNeeded()
      defer { reference.removeFromSuperview() }
      comparisons += 1
      if !sameInk(tinted, reference) { failures.append("stage \(stage) placeholder colour") }
    } else {
      failures.append("tinted field missing")
    }
    if let draft = host.views.values.compactMap({ $0 as? UITextField }).first(where: {
      $0.accessibilityLabel == "Draft"
    }) {
      draft.semanticContentAttribute = direction
      draft.layoutIfNeeded()
      if stage == 0 { draft.text = "local edit" }
      comparisons += 4
      if draft.effectiveUserInterfaceLayoutDirection != (rtl ? .rightToLeft : .leftToRight) {
        failures.append("stage \(stage) wrong draft direction")
      }
      if (draft is UISearchTextField) != (stage == 1) {
        failures.append("stage \(stage) wrong editor class")
      }
      if draft.window == nil || draft.bounds.isEmpty {
        failures.append("stage \(stage) detached editor")
      }
      if draft.text != "local edit" { failures.append("stage \(stage) lost draft") }
    } else {
      failures.append("draft field missing")
    }
    if stage < 2 {
      stage += 1
      let id = snapshot.all.first { host.views[$0] is UIButton }!
      host.press(host.views[id] as! UIControl)
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self.next() }
    } else {
      finish()
    }
  }

  @MainActor private func checkWord(
    _ host: SessionView, step: Int, until: Date = Date().addingTimeInterval(10)
  ) {
    let field = host.views.values.compactMap { $0 as? UITextField }.first {
      $0.accessibilityLabel == "Word"
    }
    if step > 0 {
      let labels = host.views.values.compactMap { ($0 as? UILabel)?.text }
      var edits = "Mか"
      if step >= 2 { edits += "Mかな" }
      if step >= 4 { edits += "Iかな!" }
      if step >= 6 { edits += "Mかなかな!" }
      if step >= 7 { edits += "Iかな仮名!" }
      if step >= 8 { edits += "Mかな仮名かな!" }
      if step >= 9 { edits += "Iかな仮名!" }
      if step >= 10 { edits += "Mかな仮名かな!" }
      var trace = "Ends"
      if step >= 3 { trace += "[かな|かな]" }
      if step >= 7 { trace += "[かな仮名!|仮名]" }
      if step >= 9 { trace += "[かな仮名!|]" }
      if step >= 12 { trace += "[かな]" }
      if step >= 14 { trace += "[仮名]" }
      let marked = [1, 2, 6, 8, 10].contains(step)
      // Input and completion can publish in separate revisions.
      if host.acknowledgement != nil || host.postedRuns > 0 || !labels.contains(trace)
        || !labels.contains(edits)
        || (field?.markedTextRange != nil) != marked || (field == nil) != (step >= 11)
        || (step == 3 && field?.isFirstResponder != true)
      {
        if Date() < until {
          DispatchQueue.main.async { self.checkWord(host, step: step, until: until) }
          return
        }
        failures.append(
          "word edit \(step) expected \(trace) and \(edits), got \(labels), text \(field?.text ?? "missing"), focused \(field?.isFirstResponder == true), marked \(field?.markedTextRange != nil)"
        )
        return finish()
      }
      comparisons += 1
    }
    func press(_ label: String) {
      host.press(
        host.views.values.compactMap { $0 as? UIButton }.first { $0.accessibilityLabel == label }!)
    }
    if step >= 11,
      let confirm = host.views.values.compactMap({ $0 as? UITextField }).first(where: {
        $0.accessibilityLabel == "Confirm"
      })
    {
      switch step {
      case 11, 12:
        if step == 12 && confirm.text != "" {
          failures.append("ignored confirmation kept \(confirm.text ?? "nil")")
        }
        confirm.becomeFirstResponder()
        if !host.textInputPermitsEdit(confirm) {
          failures.append("composition-only field refused editing")
        }
        confirm.selectAll(nil)
        confirm.setMarkedText("かな", selectedRange: NSRange(location: 2, length: 0))
        if step == 11 { confirm.unmarkText() } else { press("Assign") }
      case 13:
        guard let mark = confirm.markedTextRange, confirm.text == "かな",
          host.fieldValues[UInt32(confirm.tag)] == "Assigned"
        else {
          failures.append("assignment did not wait for the marked edit")
          return finish()
        }
        confirm.replace(mark, withText: "仮名")
        confirm.unmarkText()
        confirm.sendActions(for: .editingChanged)
      default:
        if confirm.text != "Assigned" {
          failures.append("conversion lost the assignment, got \(confirm.text ?? "nil")")
        }
        return finish()
      }
      DispatchQueue.main.async { self.checkWord(host, step: step + 1) }
      return
    }
    guard let field else { return finish() }
    switch step {
    case 0, 1, 5, 7, 9:
      field.becomeFirstResponder()
      let kana = step == 0 ? "か" : "かな"
      field.setMarkedText(kana, selectedRange: NSRange(location: kana.utf16.count, length: 0))
    case 2:
      field.unmarkText()
    case 3:
      field.insertText("!")
    case 4:
      field.selectedTextRange = field.textInputRange(NSRange(location: 2, length: 0))
    case 6, 8:
      if let mark = field.markedTextRange {
        field.replace(mark, withText: step == 6 ? "仮名" : "")
      }
      field.unmarkText()
      field.sendActions(for: .editingChanged)
    case 10:
      press("Remove")
      field.unmarkText()
      host.textInputDidChangeSelection(field)
    default:
      return finish()
    }
    let afterCommit = CFRunLoopObserverCreateWithHandler(
      nil, CFRunLoopActivity.beforeWaiting.rawValue, false, 1
    ) { _, _ in
      DispatchQueue.main.async { self.checkWord(host, step: step + 1) }
    }
    CFRunLoopAddObserver(CFRunLoopGetMain(), afterCommit, .commonModes)
  }

  @MainActor private func checkFocus(_ host: SessionView, sheet: Bool) async {
    defer { finish() }
    func settled(_ ready: () -> Bool = { true }) async -> Bool {
      let deadline = Date().addingTimeInterval(10)
      while host.acknowledgement != nil || host.postedRuns != 0 || !ready() {
        guard Date() < deadline else {
          failures.append("field did not settle at check \(comparisons)")
          return false
        }
        try? await Task.sleep(nanoseconds: 20_000_000)
      }
      return true
    }
    func field(_ name: String) -> UITextField? {
      host.views.values.compactMap { $0 as? UITextField }.first { $0.accessibilityLabel == name }
    }
    func press(_ label: String) {
      guard
        let button = host.views.values.compactMap({ $0 as? UIButton }).first(where: {
          $0.accessibilityLabel == label
        })
      else {
        failures.append("missing \(label)")
        return
      }
      host.press(button)
    }
    guard await settled({ host.window?.isKeyWindow == true && field("Query") != nil }),
      let editor = field("Query"), editor.becomeFirstResponder(), await settled()
    else {
      failures.append("could not focus Query")
      return
    }
    if sheet {
      guard let root = host.window?.rootViewController else { return failures.append("no window") }
      for label in ["Preview", "Pick", "Confirm", "Choose"] {
        if !editor.isFirstResponder {
          guard editor.becomeFirstResponder(), await settled() else {
            return failures.append("could not refocus Query")
          }
        }
        let token = NotificationCenter.default.addObserver(
          forName: UITextField.textDidEndEditingNotification, object: editor, queue: .main
        ) { [weak self] _ in
          if label != "Preview" && root.presentedViewController != nil {
            self?.failures.append("blur after presenting \(label)")
          }
        }
        defer { NotificationCenter.default.removeObserver(token) }
        press(label == "Pick" && host.seeded("late-blur") ? "Late" : label)
        guard await settled({ root.presentedViewController?.isBeingPresented == false }),
          let controller = root.presentedViewController
        else { return }
        if label == "Confirm" || label == "Choose" {
          let style: UIAlertController.Style = label == "Choose" ? .actionSheet : .alert
          if (controller as? UIAlertController)?.preferredStyle != style {
            failures.append("wrong presentation for \(label)")
          }
          controller.dismiss(animated: false)
        } else {
          press("Done")
        }
        guard
          await settled({
            controller.presentingViewController == nil && root.presentedViewController == nil
          })
        else { return }
        comparisons += 1
        if editor.isFirstResponder != (label == "Preview") {
          failures.append("\(label) returned with focus \(editor.isFirstResponder)")
        }
      }
      return
    }
    guard let peer = field("Peer"), let stack = peer.superview else {
      return failures.append("missing stacked fields")
    }
    func check(_ value: String, rank: Int, marked: Bool = false) async -> Bool {
      guard await settled() else { return false }
      let selection =
        marked ? NSRange(location: 2, length: 1) : NSRange(location: value.utf16.count, length: 0)
      let raised = rank > 2
      let top = raised ? editor : peer
      let hit = stack.hitTest(CGPoint(x: stack.bounds.midX, y: stack.bounds.midY), with: nil)
      let labels = host.views.values.compactMap { ($0 as? UILabel)?.text }
      guard let box = stack.subviews.first(where: { editor.isDescendant(of: $0) }),
        let layers = stack.layer.sublayers,
        let shadow = layers.first(where: { $0 !== box.layer && $0 !== peer.layer })
      else {
        failures.append("missing stacked view or layer")
        return false
      }
      let order =
        raised
        ? [shadow, peer.layer, box.layer]
        : rank == 0 ? [box.layer, shadow, peer.layer] : [shadow, box.layer, peer.layer]
      if layers != order || stack.subviews != (raised ? [peer, box] : [box, peer]) {
        failures.append("wrong stacking order for \(value) at rank \(rank)")
      }
      comparisons += 1
      guard editor === field("Query"), editor.isFirstResponder, editor.text == value,
        editor.textInputSelection == selection,
        editor.markedTextRange.flatMap({ editor.text(in: $0) }) == (marked ? "かな" : nil),
        labels.contains("Query[\(value)] blurs 0")
      else {
        failures.append(
          "lost edit \(value) at rank \(rank), focused \(editor.isFirstResponder), selection \(String(describing: editor.textInputSelection)), labels \(labels)"
        )
        return false
      }
      if hit?.isDescendant(of: top) != true { failures.append("wrong hit for \(value)") }
      return true
    }
    editor.insertText("a")
    guard await check("a", rank: 10) else { return }
    editor.deleteBackward()
    guard await check("", rank: 0) else { return }
    editor.insertText("b")
    guard await check("b", rank: 10) else { return }
    editor.setMarkedText("かな", selectedRange: NSRange(location: 1, length: 1))
    guard await check("bかな", rank: 10, marked: true) else { return }
    weak var materialBox: UIView?
    for rank in [1, 0, 10] {
      press("Reorder")
      guard await check("bかな", rank: rank, marked: true) else { return }
      if rank == 1 { materialBox = stack.subviews.first?.subviews.first }
      if rank == 0 && materialBox?.subviews.isEmpty != true {
        failures.append("material wrapper did not return empty to the pool")
      }
    }
  }

  private func finish() {
    let row: [String: Any] = ["failures": failures, "comparisons": comparisons]
    let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("fields.json")
    try! JSONSerialization.data(withJSONObject: row).write(to: path, options: .atomic)
  }
}
