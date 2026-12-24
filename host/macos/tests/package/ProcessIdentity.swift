extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    let first = sessionView!
    // A single-window app releases the delegate’s plan after launch.
    let planData = Data(referencing: bundledPlan!)
    func read(_ view: SessionView, refresh: Bool = false) -> String {
      func node(_ name: String) -> UInt32? {
        view.testIds.first { $0.value == name }?.key
      }
      if refresh {
        precondition(view.performAccessiblePress(node("refresh")!))
        precondition(node("identity") == nil, "refresh did not start a new read")
      }
      let deadline = Date().addingTimeInterval(10)
      while Date() < deadline {
        if let id = node("identity"), let value = view.snapshot?.text(id), !value.isEmpty {
          return value
        }
        _ = RunLoop.main.run(mode: .default, before: deadline)
      }
      fatalError("No answer from session \(view.sessionId)")
    }

    var values = [read(first), read(first, refresh: true)]
    let second = SessionView(
      planData: planData, startURL: "/", frame: first.frame, sessionId: 2, isPrimary: false)
    let other = ExactWindow(title: "Second", contentRect: first.frame, style: .titled, named: false)
    other.contentView = second
    other.sessionView = second
    second.bootIfNeeded()
    other.layoutIfNeeded()
    values.append(read(second))

    weak var original = first.callsStorage
    precondition(original != nil)
    first.callsStorage = nil
    precondition(original == nil)
    precondition(startMacCalls(first, planData))
    values.append(read(first, refresh: true))
    try! JSONEncoder().encode(values).write(to: URL(fileURLWithPath: "identity.json"))
    second.teardownForTermination()
    other.close()
  }
}
