import Foundation

let shareGroup = URL(fileURLWithPath: CommandLine.arguments[0]).deletingLastPathComponent()
  .absoluteString
let sharePrefix = "/share?text="

@MainActor final class UIScene: NSObject {
  static let didActivateNotification = Notification.Name("active")
  enum State { case foregroundActive, background }
  var activationState = State.foregroundActive
}
@MainActor final class Window { let windowScene: UIScene? = UIScene() }
@MainActor final class ScreenController: NSObject { var soleSession: SessionView? }
@MainActor final class SessionView {
  let window: Window? = Window()
  var session: Int? = 1
  var failure: NSObject?
  var opened: [String] = []
  var refuse = false
  func open(_ url: String) {
    if refuse {
      failure = NSObject()
    } else {
      failure = nil
      opened.append(url)
    }
  }
}

@main struct ShareTest {
  @MainActor static func main() async throws {
    let inbox = try ShareInbox.shared(shareGroup)
    func refuses(_ text: String, _ code: CocoaError.Code) throws {
      do {
        try inbox.save(text)
        fatalError("unexpected acceptance")
      } catch let error as CocoaError where error.code == code {}
    }
    let previous = inbox.directory.appendingPathComponent("9000000000000000000-first.txt")
    try Data("first".utf8).write(to: previous)
    try inbox.save("second")
    for expected in ["first", "second"] {
      try await inbox.deliver { text in
        precondition(text == expected, "a later save overtook an older share")
        return true
      }
    }
    let full = String(repeating: "é", count: 32768)
    try refuses("", .fileReadTooLarge)
    try refuses(full + "x", .fileReadTooLarge)
    try Data([0xff]).write(to: inbox.directory.appendingPathComponent("!0.txt"))
    try Data(repeating: 65, count: 65537).write(
      to: inbox.directory.appendingPathComponent("!0a.txt"))
    try Data("a+b".utf8).write(to: inbox.directory.appendingPathComponent("!0b.txt"))
    try inbox.save(full)
    for i in 3...29 {
      try Data("next".utf8).write(to: inbox.directory.appendingPathComponent("z\(i).txt"))
    }
    DispatchQueue.concurrentPerform(iterations: 8) { _ in
      do {
        try inbox.save("next")
      } catch let error as CocoaError where error.code == .fileWriteOutOfSpace {
      } catch { fatalError(String(describing: error)) }
    }
    let saved = try inbox.pending().count
    precondition(saved == 32, "concurrent saves exceeded the limit")
    try refuses("too many", .fileWriteOutOfSpace)
    let screen = ScreenController()
    let session = SessionView()
    precondition(receiveSharedText(screen, foreground: true) == nil)
    screen.soleSession = session
    await receiveSharedText(screen, foreground: false)?.value
    precondition(session.opened == ["/share?text=a%2Bb"])
    precondition(receiveSharedText(screen, foreground: false) == nil)
    session.failure = NSObject()
    await receiveSharedText(screen, foreground: true)?.value
    precondition(session.opened.count == 1)
    session.failure = nil
    session.refuse = true
    await receiveSharedText(screen, foreground: true)?.value
    precondition(session.failure != nil)
    var count = try inbox.pending().count
    precondition(count == 29)
    session.refuse = false
    await receiveSharedText(screen, foreground: true)?.value
    count = try inbox.pending().count
    precondition(count == 28, "a refused share must be retried on the next entry")
    precondition(session.opened.last?.removingPercentEncoding == sharePrefix + full)
    let scene = session.window!.windowScene!
    scene.activationState = .background
    await receiveSharedText(screen, foreground: true)?.value
    precondition(session.opened.count == 2)
    scene.activationState = .foregroundActive
    NotificationCenter.default.post(name: UIScene.didActivateNotification, object: scene)
    let deadline = Date().addingTimeInterval(10)
    while try inbox.pending().count == 28 && Date() < deadline {
      try await Task.sleep(nanoseconds: 50_000_000)
    }
    precondition(session.opened.count == 3, "activation missed a pending share")
    precondition(ShareInbox.text(NSAttributedString(string: "abc")) == "abc")
    precondition(ShareInbox.text(Data([0xff]) as NSData) == nil)
    precondition(ShareInbox.text(inbox.directory as NSURL) == nil)
  }
}
