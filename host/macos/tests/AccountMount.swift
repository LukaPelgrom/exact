import AppKit

// Drive the real window swap with two different engine handles. Keep the old view alive
// through the second mount so relying on deinit to retire its editor fails this check.
@main @MainActor
final class ExactMacAppDelegate: NSObject, NSApplicationDelegate {
  private var sessionView: SessionView?
  func replacePrimarySession(_ view: SessionView) { sessionView = view }

  static func main() {
    let app = NSApplication.shared
    let delegate = ExactMacAppDelegate()
    app.delegate = delegate
    let frame = NSRect(x: 0, y: 0, width: 400, height: 640)
    let window = ExactWindow(
      contentRect: frame, styleMask: .titled, backing: .buffered, defer: true)
    let initial = SessionView(planData: Data(), startURL: "/", frame: frame)
    window.contentView = initial
    window.sessionView = initial
    MacAccountStartup.begin(in: initial)
    if CommandLine.arguments.contains("unsigned") {
      precondition(initial.refusal == macAccountSigningRemedy && initial.mount == 0)
      let label = initial.originStartupStorage as? NSTextField
      precondition(label?.stringValue == macAccountSigningRemedy)
      return
    }
    guard let host = initial.originStartupStorage as? AccountOriginHost else {
      fatalError("no account host")
    }
    let first = window.sessionView!
    precondition(initial.retired && first.mount == 1 && first.window === window)
    host.onMount(UnsafeMutableRawPointer(bitPattern: 2))
    let second = window.sessionView!
    guard first.retired else { exit(2) }
    precondition(second !== first && second.mount == 2)
    precondition(window.contentView === second && delegate.sessionView === second)
    precondition(second.originStartupStorage === host && window.initialFirstResponder === second)
    host.onUpdate()
    precondition(second.updates == 1 && first.updates == 0)
    var results: [Int32] = []
    let authorize = {
      host.onAuthorize("https://example.org", "app:/oauth") { status, _ in
        results.append(status)
      }
    }
    authorize()
    precondition(second.asked && !first.asked && results == [0])
    second.teardownForTermination()
    authorize()
    precondition(results == [0, 1])
  }
}

final class ExactWindow: NSWindow {
  weak var sessionView: SessionView?
}

final class SessionView: NSView {
  var originStartupStorage: AnyObject?
  var retired = false
  var isWindowKey = false
  var updates = 0
  var mount = 0
  var asked = false
  var refusal = ""

  init(planData: Data, startURL: String, frame: NSRect) { super.init(frame: frame) }
  required init?(coder: NSCoder) { fatalError() }
  func presentRefusal(_ why: String) { refusal = why }
  func mountPreparedOriginSession(_ raw: UnsafeMutableRawPointer) { mount = Int(bitPattern: raw) }
  func take() { updates += 1 }
  func teardownForTermination() {
    if mount == 1 && CommandLine.arguments.contains("keep-old-view") { return }
    retired = true
  }
}

let macAccountSigningRemedy = "Signing refused"

enum MacAccountSigning {
  static func allows(_ id: String) -> Bool { !CommandLine.arguments.contains("unsigned") }
}

let measurePlainTextMac: Void = ()
func accountOriginRecord() -> String { "" }
func exact_session_free(_ raw: UnsafeMutableRawPointer) { fatalError() }

@MainActor func accountOriginAuthorize(
  _ view: SessionView, _ url: String, _ callback: String, _ done: (Int32, String?) -> Void
) {
  view.asked = true
  done(0, callback)
}

struct AccountOriginEntries {
  static func linked(
    record: String, support: String, appId: String, viewport: (Float, Float, Float), measure: Void
  ) -> Self { Self() }
}

final class AccountOriginHost {
  var onMount: (UnsafeMutableRawPointer?) -> Void = { _ in }
  var onUpdate: () -> Void = {}
  var onRefusal: (String) -> Void = { _ in }
  var onAuthorize: (String, String, @escaping (Int32, String?) -> Void) -> Void = { _, _, _ in }
  init(
    entries: AccountOriginEntries, planPath: () -> String, isActive: () -> Bool,
    protectedData: Notification.Name, becameActive: Notification.Name
  ) {}
  func begin() { onMount(UnsafeMutableRawPointer(bitPattern: 1)) }
}
