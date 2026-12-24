import AppKit
import Foundation

// NSData keeps a stable address for the lifetime of the bundle. A Data
// buffer borrowed through withUnsafeBytes alone ends with the closure.
private let bundledPlan: NSData? = {
  guard let planURL = Bundle.main.url(forResource: "plan", withExtension: "bin") else { return nil }
  guard let raw = try? NSData(contentsOf: planURL, options: .mappedIfSafe) else { return nil }
  return loadBundledPlan(raw)
}()

@_cdecl("exact_mac_bundled_plan")
public func exactMacBundledPlan(_ count: UnsafeMutablePointer<Int>) -> UnsafeRawPointer? {
  count.pointee = bundledPlan?.length ?? 0
  return bundledPlan?.bytes
}

let macAppName =
  Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String
  ?? ProcessInfo.processInfo.processName

/// A menu bar section. Its identifier is the English or authored name in every language.
@MainActor func macMenuSection(_ name: String, title: String) -> NSMenuItem {
  let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
  identifyMacMenu(item, name)
  item.submenu = NSMenu(title: title)
  return item
}

let macLaunchAppearance: NSAppearance? = {
  let args = ProcessInfo.processInfo.arguments
  guard let i = args.firstIndex(of: "--exact-appearance"), i + 1 < args.count else { return nil }
  switch args[i + 1].lowercased() {
  case "dark": return NSAppearance(named: .darkAqua)
  case "light": return NSAppearance(named: .aqua)
  default: return nil
  }
}()

extension ExactWindow {
  static let headless = ProcessInfo.processInfo.arguments.contains("--exact-background")
  private static let options =
    Bundle.main.object(forInfoDictionaryKey: "ExactWindow") as? [String: Any] ?? [:]
  static let openingRect = NSRect(
    x: 0, y: 0, width: options["width"] as? Double ?? 900,
    height: options["height"] as? Double ?? 640)
  private static let minimumContentSize = NSSize(
    width: options["minWidth"] as? Double ?? 320, height: options["minHeight"] as? Double ?? 240)

  convenience init(title: String, contentRect: NSRect, style: StyleMask, named: Bool) {
    self.init(contentRect: contentRect, styleMask: style, backing: .buffered, defer: true)
    self.title = title
    backgroundColor = .windowBackgroundColor
    if named { contentMinSize = Self.minimumContentSize }
    if let macLaunchAppearance { appearance = macLaunchAppearance }
    // Automatic restoration can stall scrolling on the window server.
    // ARC owns the window and the session builds its key-view loop on demand.
    (isRestorable, isReleasedWhenClosed, autorecalculatesKeyViewLoop) = (false, false, false)
    center()
  }
}

extension NSWindow {
  /// Puts the top edge back after the title bar changed around the same content, unless that makes
  /// a window that fitted the screen leave it.
  func keepTop(of before: NSRect) {
    let settled = frame.offsetBy(dx: 0, dy: before.maxY - frame.maxY)
    guard settled != frame, let visible = (screen ?? .main)?.visibleFrame,
      visible.contains(settled) || !visible.contains(before)
    else { return }
    setFrame(settled, display: false)
  }
}

@main
final class ExactMacAppDelegate: NSObject, NSApplicationDelegate {
  private var window: ExactWindow?
  private var sessionView: SessionView?
  private(set) var started = false
  private var launchParts = MacLaunchParts()
  var retiringSessions: [ObjectIdentifier: SessionView] = [:]
  private var sigtermSource: DispatchSourceSignal?
  var windowRegistryStorage: AnyObject?
  var keptWindow = MacKeptWindow()
  var appHandle: UnsafeMutableRawPointer?
  var planData: Data = Data()
  var mainMenuControllerStorage: AnyObject?

  @MainActor static func main() {
    let app = NSApplication.shared
    let delegate = ExactMacAppDelegate()
    app.delegate = delegate
    app.setActivationPolicy(ExactWindow.headless || macAccessory ? .accessory : .regular)
    withExtendedLifetime(delegate) {
      if ExactWindow.headless {
        // Offscreen sessions use timers and the main queue. AppKit's event
        // loop can wait on the login session's text services before either.
        autoreleasepool { delegate.startIfNeeded() }
        RunLoop.main.run()
      } else {
        app.run()
      }
    }
  }

  /// AppKit delivers an opening document or link before it finishes launching. Only an app that
  /// declares neither can start sooner.
  func applicationWillFinishLaunching(_ notification: Notification) {
    let info = Bundle.main.infoDictionary ?? [:]
    if info["CFBundleURLTypes"] == nil && info["CFBundleDocumentTypes"] == nil { startIfNeeded() }
  }
  func applicationDidFinishLaunching(_ notification: Notification) { startIfNeeded() }

  @MainActor func startIfNeeded(at incoming: String? = nil) {
    guard !started else { return }
    started = true
    installSigtermHandler()
    guard launchParts.start() else {
      macDeliveryRefused()
      exit(EXIT_FAILURE)
    }
    if !macAccessory {
      installStandardMenuBar()
      installMacDocumentCommands()
    }
    if !macosUsesOrigin {
      guard let bundledPlan else {
        launchParts.stop()
        fputs("exact-macos: cannot read Resources/plan.bin. Rebuild the app.\n", stderr)
        exit(EXIT_FAILURE)
      }
      planData = loadMacLaunchPlan(self, embedded: Data(referencing: bundledPlan))
    }
    if macosHasMultiWindow && !macosUsesOrigin {
      guard let handle = createMacExactApp(planData) else {
        NSLog("Could not create the shared window application")
        NSApp.terminate(nil)
        return
      }
      self.appHandle = handle
    }
    let info = Bundle.main.infoDictionary ?? [:]
    let startURL = incoming ?? macLaunchLocation(self, (info["ExactStartURL"] as? String) ?? "/")
    func makeView() -> SessionView {
      SessionView(
        planData: planData, startURL: startURL, frame: ExactWindow.openingRect,
        appHandle: appHandle, sessionId: 1, isPrimary: true, rooted: true)
    }
    // The store can open while AppKit builds the window. The engine needs
    // the attached view's backing scale and safe area before it can open.
    let earlyView = macOpensStore ? makeView() : nil
    if let earlyView, !startMacCalls(earlyView, planData) {
      NSApp.terminate(nil)
      return
    }
    let win = ExactWindow(
      title: macAppName, contentRect: ExactWindow.openingRect,
      style: [.titled, .closable, .miniaturizable, .resizable], named: true)
    let view = earlyView ?? makeView()
    view.autoresizingMask = [.width, .height]
    if let explicitAppearance = win.appearance { view.appearance = explicitAppearance }
    (win.contentView, win.sessionView, win.initialFirstResponder) = (view, view, view)
    (self.window, self.sessionView) = (win, view)
    registerAppWindow(self, win, sessionId: 1)
    installMacWorkspace(win, view)

    view.bootIfNeeded()
    if !macosHasMultiWindow { planData = Data() }
    // Ordering even a background window can clamp its size to the screen.
    win.layoutIfNeeded()
    if !ExactWindow.headless && !macAccessory && !keptWindow.active {
      win.displayIfNeeded()
      win.makeKeyAndOrderFront(nil)
      NSApp.activate(ignoringOtherApps: true)
      CATransaction.flush()
    }
  }

  func releasePrimaryWindow(_ closed: NSWindow) {
    guard window === closed else { return }
    sessionView = nil
    window = nil
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    !keptWindow.active
  }

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    let review = reviewMacQuit()
    guard review == .terminateNow else { return review }
    for sheet in window?.sheets ?? [] { window?.endSheet(sheet) }
    return .terminateNow
  }

  func applicationWillTerminate(_ notification: Notification) {
    // `NSApp.terminate(nil)` exits without running `SessionView.deinit`; stop background hosts
    // and unlink `--exact-control-socket` explicitly here (`Wave 5d Bug #2`).
    sessionView?.teardownForTermination()
    closeAuxiliarySessions(self)
    // A closing window can leave the registry before its queued teardown runs.
    while let (_, view) = retiringSessions.popFirst() { view.teardownForTermination() }
    closeMacUpdates(self)
    if let app = appHandle {
      destroyMacExactApp(app)
      appHandle = nil
    }
    launchParts.stop()
  }

  /// Intercept `SIGTERM` cleanly via `DispatchSource` so teardown finishes instead of leaving
  /// half-closed sessions or sockets (`Exact2 Trap 34`).
  private func installSigtermHandler() {
    signal(SIGTERM, SIG_IGN)
    sigtermSource = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
    sigtermSource?.setEventHandler { NSApp.terminate(nil) }
    sigtermSource?.resume()
  }

  @MainActor private func installStandardMenuBar() {
    let mainMenu = NSMenu()
    func section(_ name: String) -> NSMenu {
      let item = macMenuSection(name, title: macMenuTitle(name))
      mainMenu.addItem(item)
      return item.submenu!
    }
    func add(_ menu: NSMenu, _ entries: [(String, Selector, String)]) {
      for (t, a, k) in entries {
        menu.addItem(withTitle: macMenuTitle(t), action: a, keyEquivalent: k)
      }
    }
    let appMenu = section("")
    add(
      appMenu,
      [
        (macAppMenuTitle("Hide"), #selector(NSApplication.hide(_:)), "h"),
        ("Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h"),
        ("Show All", #selector(NSApplication.unhideAllApplications(_:)), ""),
      ])
    appMenu.items[1].keyEquivalentModifierMask = [.command, .option]
    addMacServices(to: appMenu)
    appMenu.addItem(.separator())
    add(appMenu, [(macAppMenuTitle("Quit"), #selector(NSApplication.terminate(_:)), "q")])
    let editMenu = section("Edit")
    add(editMenu, [("Undo", Selector(("undo:")), "z"), ("Redo", Selector(("redo:")), "Z")])
    editMenu.addItem(.separator())
    add(
      editMenu,
      [
        ("Cut", #selector(NSText.cut(_:)), "x"), ("Copy", #selector(NSText.copy(_:)), "c"),
        ("Paste", #selector(NSText.paste(_:)), "v"),
      ])
    addMacPlainPaste(to: editMenu)
    add(editMenu, [("Select All", #selector(NSText.selectAll(_:)), "a")])
    let windowMenu = section("Window")
    add(
      windowMenu,
      [
        ("Close", #selector(NSWindow.performClose(_:)), "w"),
        ("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
      ])
    (NSApp.mainMenu, NSApp.windowsMenu) = (mainMenu, windowMenu)
  }
}

@MainActor func showMacWindow(_ window: ExactWindow) {
  clearMacReopen(window)
  guard !ExactWindow.headless else { return }
  if window.isMiniaturized { window.deminiaturize(nil) }
  window.makeKeyAndOrderFront(nil)
  if #available(macOS 14, *) { NSApp.activate() } else { NSApp.activate(ignoringOtherApps: true) }
}

@inline(__always) private func macLaunchLocation<T: NSObject>(_ app: T, _ raw: String) -> String {
  raw
}

extension ExactMacAppDelegate {
  func replacePrimarySession(_ view: SessionView) { sessionView = view }
}
