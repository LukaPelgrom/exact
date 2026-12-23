extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    startIfNeeded()
    guard let host = sessionView, let windows = windowRegistryStorage as? MacWindowRegistry,
      appHandle != nil, macCoreOffMain == expectsWorker
    else { fatalError("missing shared app or wrong window owner") }

    func waitFor(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(5)
      while !ready() {
        guard Date() < deadline else { fatalError("waiting for \(label)") }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    var mismatches: [String] = []
    func check(_ view: SessionView, _ route: String) {
      waitFor(route) {
        view.window?.layoutIfNeeded()
        return view.testIds.values.contains("reading")
      }
      let id = view.testIds.first { $0.value == "reading" }!.key
      let top = Int(view.safeAreaInsets.top.rounded())
      guard top > 0 else { fatalError("missing title bar inset on \(route)") }
      for extra in [0, 13, 0] {
        view.additionalSafeAreaInsets.top = CGFloat(extra)
        view.window?.layoutIfNeeded()
        let current = Int(view.safeAreaInsets.top.rounded())
        precondition(current == top + extra)
        waitFor("current inset in \(route)") {
          view.snapshot?.text(id).hasSuffix("/\(current)") == true
        }
        let reading = view.snapshot!.text(id)
        let expected = "\(route):\(top)/\(current)"
        if reading != expected { mismatches.append("expected \(expected), got \(reading)") }
      }
    }
    check(host, "home")
    let open = host.testIds.first { $0.value == "open-note" }!.key
    precondition(host.performAccessiblePress(open))
    func note() -> SessionView? { windows.findWindow(sessionId: 2, targetId: nil)?.sessionView }
    waitFor("note window") { note() != nil }
    check(note()!, "note")
    if !mismatches.isEmpty {
      fputs(mismatches.joined(separator: "\n") + "\n", stderr)
      exit(2)
    }
  }
}
