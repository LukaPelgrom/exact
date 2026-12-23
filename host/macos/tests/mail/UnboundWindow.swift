extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String { find(name).flatMap { host.snapshot?.text($0) } ?? "" }
    func editor(_ name: String) -> NSView {
      let view = host.views[find(name)!]!
      return (view as? SceneTextAreaScroll)?.textArea ?? view
    }
    func shown(_ name: String) -> String {
      let view = editor(name)
      if let area = view as? NSTextView { return area.string }
      let field = view as! NSTextField
      return field.currentEditor()?.string ?? field.stringValue
    }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        if Date() > deadline {
          let fields = ["free", "literal", "area", "secret", "copies", "draft", "shown", "fixed"]
          fatalError("\(label): \(fields.map { "\($0)=\(shown($0))" }) keys=\(text("keys"))")
        }
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
    }
    func type(_ value: String, _ code: UInt16) {
      window.sendEvent(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: value, charactersIgnoringModifiers: value, isARepeat: false,
          keyCode: code)!)
    }
    // Each turn changes the width of every field, so the host configures them all again.
    var turns = 0
    func turn(_ button: String = "turn") {
      guard host.performAccessiblePress(find(button)!) else { fatalError("press \(button)") }
      turns += 1
      until("turn \(turns)") {
        text("turns") == "\(turns)" && editor("free").frame.width == CGFloat(180 + turns)
      }
    }
    until("mounted fields") { find("turn") != nil && host.views[find("free")!] != nil }
    if !window.isKeyWindow { window.becomeKey() }

    var keys = ""
    for (name, start) in [
      ("free", ""), ("literal", "set"), ("area", ""), ("secret", ""), ("copies", ""),
      ("draft", "held"),
    ] {
      precondition(shown(name) == start)
      let view = editor(name)
      guard view.acceptsFirstResponder, window.makeFirstResponder(view) else {
        fatalError("\(name) refused focus")
      }
      (view as? NSTextField)?.currentEditor()?.selectAll(nil)
      type("a", 0)
      type("b", 11)
      keys += "ab"
      until("typing in \(name)") { text("keys") == keys && shown(name) == "ab" }
      turn()
      precondition(shown(name) == "ab", "a turn erased \(name) during the edit: \(shown(name))")
      precondition(window.makeFirstResponder(nil))
      turn()
      precondition(shown(name) == "ab", "a turn erased \(name) after the edit: \(shown(name))")
    }
    // A computed value stays the app's own, and an authored readonly wins without a value.
    for name in ["shown", "fixed"] {
      precondition(!editor(name).acceptsFirstResponder, "\(name) took focus")
    }
    precondition(shown("shown") == "held" && shown("fixed").isEmpty)
    // A new bound value replaces the draft of an editable field.
    turn("swap")
    until("a new binding") { shown("draft") == "swapped" && shown("shown") == "swapped" }
    precondition(shown("free") == "ab" && shown("literal") == "ab" && text("keys") == keys)
  }
}
