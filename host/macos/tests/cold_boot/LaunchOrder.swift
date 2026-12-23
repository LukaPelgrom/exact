import AppKit
import CoreText
import Foundation

// Exercises the launch order in `App.swift`.
let macAccessory = false
let macosUsesOrigin = false
let macosHasMultiWindow = false
let macOpensStore = false
let readsWindowContent = false
let readsScreen = false
let readsNativeChain = false
let readsAuxiliary = false
let macosHasScroll = false
let macosHasTypography = false
let macLaunchParts: [ExactLaunchPart.Type] = []

struct ExactSafeAreaInsets: Equatable { let top, right, bottom, left: Float }
struct ExactWindowRect { let x, y, width, height: Float }
struct ExactWindowFrames {
  let session, content, display: ExactWindowRect
  let content_safe: ExactSafeAreaInsets
  let page_zoom: Double
  let auxiliary: (ExactWindowRect, ExactWindowRect)
  let reads_auxiliary: Bool
}
struct Revision {
  var header = Header()
  struct Header { var whole = 0 }
  var viewports: [Int] = []
  var removals: [Removal] = []
  struct Removal { var table = 0 }
}
enum SceneTable: Int { case viewportfit }
struct MacKeptWindow { var active: Bool { false } }

struct ExactSceneMetrics: Equatable {
  var width: Float = 0, height: Float = 0, baseline: Float = 0
}
struct ExactSceneTextStyle {
  var size: Float = 13, weight: UInt32 = 400, slant: UInt32 = 0, numeric: UInt32 = 0
  var family: UInt32 = 0, spacing: Float = 0, line_height: Float = 0, line_height_set: UInt32 = 0
}
struct ExactSceneMeasureRun {
  var style = ExactSceneTextStyle()
  var text_offset: UInt32 = 0, text_count: UInt32 = 0
}
struct ExactSceneMeasureParagraph {
  var strut = ExactSceneTextStyle()
  var whitespace: UInt32 = 0, clamp: UInt32 = 0, box_trim: UInt32 = 0
}
struct MacInlineRuns: Hashable {
  static let enabled = false
  var joined: String? { nil }
  func attributed(_ style: NSParagraphStyle, _ fallback: Any, _ dark: Bool) -> NSAttributedString? {
    nil
  }
}
struct MacInlineHits {
  func link(in view: SceneTextView, at point: NSPoint) -> SceneLinkTextView? { nil }
}
struct MacBorderLayers {
  func layout(_ view: NSView) {}
}
struct MacBackground {
  func reset() {}
  func painted(_ layer: CALayer?) {}
}
struct ExactScenePaint {}
@MainActor enum MacParagraph {
  static func reader(_ view: SceneTextView) -> NSTextView? { nil }
  static func display(_ reader: NSTextView, _ text: NSAttributedString) {}
}
protocol MacBorderSurface: NSView {}
extension MacBorderSurface {
  func applySurfacePaint(_ paint: ExactScenePaint?, dark: Bool, clampRadius: Bool = false) {}
}
protocol MacAccessibilityLeaf: NSView {}
class SceneIdentifiedView: NSView {
  var axIdentifier = ""
  var acceptsWheel = false
}
class SceneControlView: NSView {
  init(nodeId: UInt32, frame: NSRect = .zero) { super.init(frame: frame) }
  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }
  func resetForRecycle(newId: UInt32) {}
}
class MacTextBox: SceneBitmapView {
  var trimInk: CALayer? { nil }
  static func endsAtBaseline(_ p: ExactSceneMeasureParagraph) -> Bool { false }
  static func trim(
    _ m: inout ExactSceneMetrics, _ f: CTFrame, _ h: CGFloat, _ lh: CGFloat?, _ c: Int
  ) {}
  func sizeTrimInk(_ lines: [CTLine], _ limit: Int) {}
}
func macTextDecoration(_ decoration: UInt32) -> [NSAttributedString.Key: Any] { [:] }
func macPaintMatches(_ a: ExactScenePaint, _ b: ExactScenePaint) -> Bool { true }
func packedNSColor(_ rgba: UInt32) -> NSColor { .labelColor }
func packedCGColor(_ rgba: UInt32) -> CGColor { NSColor.labelColor.cgColor }
func deferMacScrollText(_ view: SceneTextView) -> Bool { false }
func appRowImage(
  _ view: SceneTextView, _ label: MacLabel, _ ink: CGColor, _ scale: CGFloat,
  _ space: CGColorSpace, _ draw: () -> CGImage?, centered: Bool
) -> CGImage? { draw() }
func macWhitespaceIsNowrap(_ w: UInt32) -> Bool { false }
func macWhitespaceWraps(_ w: UInt32) -> Bool { true }
func macWhitespaceIsPre(_ w: UInt32) -> Bool { false }
func macWhitespaceIsPreLine(_ w: UInt32) -> Bool { false }
func resolveMacCustomFont(
  _ host: SessionView?, _ family: UInt32, _ size: CGFloat, _ weight: UInt32, _ slant: UInt32,
  _ numeric: UInt32
) -> NSFont? { nil }
func macWindowRGBSpace(_ window: NSWindow?) -> CGColorSpace { CGColorSpaceCreateDeviceRGB() }
func macBitmapContext(_ width: Int, _ height: Int, _ scale: CGFloat, _ space: CGColorSpace)
  -> CGContext?
{ nil }

@MainActor var lifecycleEvents: [String] = []

@MainActor func openingViewportCover(_ raw: UnsafeMutableRawPointer) -> Bool { false }
@MainActor func exact_session_viewport_cover(_ raw: UnsafeMutableRawPointer) -> Bool { false }
@MainActor func refreshNavigationInsets(_ view: SessionView) {}
@MainActor func installMacDocumentCommands() {}
@MainActor func addMacServices(to menu: NSMenu) {}
@MainActor func identifyMacMenu(_ item: NSMenuItem, _ name: String) {}
func macMenuTitle(_ name: String) -> String { name }
func macAppMenuTitle(_ verb: String) -> String { verb }
@MainActor func addMacPlainPaste(to menu: NSMenu) {
  let paste = menu.addItem(
    withTitle: "Paste and Match Style", action: #selector(NSTextView.pasteAsPlainText(_:)),
    keyEquivalent: "V")
  paste.keyEquivalentModifierMask = [.command, .option]
}
@MainActor func closeMacUpdates(_ app: ExactMacAppDelegate) {}
@MainActor func reviewMacQuit() -> NSApplication.TerminateReply { .terminateNow }
@MainActor func clearMacReopen(_ window: ExactWindow) {}
@MainActor func registerAppWindow(
  _ app: ExactMacAppDelegate, _ win: ExactWindow, sessionId: UInt64 = 1
) {}
@MainActor func installMacWorkspace(_ win: ExactWindow, _ view: SessionView) {}
@MainActor func closeAuxiliarySessions(_ app: ExactMacAppDelegate) {}
@MainActor func createMacExactApp(_ plan: Data) -> UnsafeMutableRawPointer? { nil }
@MainActor func destroyMacExactApp(_ app: UnsafeMutableRawPointer) {}
@MainActor func startMacCalls(_ view: SessionView, _ plan: Data) -> Bool { true }
@MainActor func macDeliveryRefused() {}
func loadBundledPlan(_ data: NSData) -> NSData? { data }
@MainActor func loadMacLaunchPlan(_ app: ExactMacAppDelegate, embedded: Data) -> Data { embedded }
@MainActor func reportWindowInsets(
  _ raw: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
  _ insets: ExactSafeAreaInsets, _ hasContent: Bool, _ content: ExactSafeAreaInsets,
  _ hasScreen: Bool, _ screen: ExactSafeAreaInsets, _ frames: UnsafePointer<ExactWindowFrames>?,
  _ hasScheme: Bool, _ dark: Bool
) -> Int32 { 1 }

final class ExactWindow: NSWindow {
  weak var sessionView: SessionView?

  override func layoutIfNeeded() {
    lifecycleEvents.append("layout")
    super.layoutIfNeeded()
  }

  override func displayIfNeeded() {
    lifecycleEvents.append("draw")
    super.displayIfNeeded()
  }

  override func makeKeyAndOrderFront(_ sender: Any?) {
    lifecycleEvents.append("show")
    // Stay offscreen in tests; do not activate or flash on screen.
  }
}

final class SessionView: NSView {
  let viewport = AppViewport()
  let pageZoom = MacPageZoom()
  func updateWindowTextScale() {}
  var routeOwners: SessionView { self }
  func fitChanged() {}
  private var booted = false

  init(
    planData: Data, startURL: String, frame: NSRect, appHandle: UnsafeMutableRawPointer?,
    sessionId: UInt64, isPrimary: Bool, rooted: Bool
  ) {
    super.init(frame: frame)
  }

  required init?(coder: NSCoder) { fatalError() }

  func bootIfNeeded() {
    guard !booted else { return }
    booted = true
    lifecycleEvents.append("start")
  }

  func finishBoot(_ session: UnsafeMutableRawPointer) {}
  func teardownForTermination() {}
}

extension ExactMacAppDelegate {
  @MainActor func runLaunchChecks() {
    let args = ProcessInfo.processInfo.arguments
    let waits = args.contains("--waits")

    applicationWillFinishLaunching(
      Notification(name: NSApplication.willFinishLaunchingNotification))
    if waits {
      precondition(!started, "an app that opens links or documents started before they arrive")
      applicationDidFinishLaunching(
        Notification(name: NSApplication.didFinishLaunchingNotification))
    }
    precondition(started, "delegate did not start")
    // Verify the first occurrence order: start -> layout -> draw -> show.
    // (AppKit's `displayIfNeeded` and `CATransaction.flush` can re-invoke layout/display passes.)
    let firstStart = lifecycleEvents.firstIndex(of: "start")
    let firstLayout = lifecycleEvents.firstIndex(of: "layout")
    let firstDraw = lifecycleEvents.firstIndex(of: "draw")
    let firstShow = lifecycleEvents.firstIndex(of: "show")
    precondition(
      firstStart != nil && firstLayout != nil && firstDraw != nil && firstShow != nil
        && firstStart! < firstLayout! && firstLayout! < firstDraw! && firstDraw! < firstShow!,
      "wrong launch order: \(lifecycleEvents)")
    exit(0)
  }
}
