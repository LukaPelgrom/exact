@MainActor func appOuterShadowCarriers(_ host: SessionView, _ id: UInt32) -> [NSView] {
  id == 1 ? [host.shadowCarrier] : []
}

final class ShadowCarrier: NSView {
  var requested = false
  override var needsDisplay: Bool {
    get { requested }
    set { requested = newValue }
  }
}

final class SessionView: NSView {
  let shadowCarrier = ShadowCarrier()
  var pageZoom = MacPageZoom()
  var textScale: CGFloat = 1
  var snapshot: Snapshot?
  var keyViewLoopDirty = false
  var dialog: UInt32?
  let retired = false
  var routeOwners = RouteOwners()
  func containerView(_ view: NSView) -> NSView { view }
  var views: [UInt32: NSView] = [:]
  let dialogHostStorage: AnyObject? = MacDialogHost()
  var frameReads = 0
  override var frame: NSRect {
    get {
      frameReads += 1
      return super.frame
    }
    set { super.frame = newValue }
  }
  var changes = 0
  override func setBoundsSize(_ newSize: NSSize) {
    changes += 1
    super.setBoundsSize(newSize)
  }
  var refused = false
  override var isFlipped: Bool { true }
  func presentRefusal(_ reason: String) { refused = true }

  func zoom(_ factor: Double) {
    let bits = factor.bitPattern
    var pending: TextReplacement?
    let words: [(UInt32, UInt32)] = [
      (74, UInt32(truncatingIfNeeded: bits)), (75, UInt32(bits >> 32)),
    ]
    for (kind, word) in words {
      precondition(!TextReplacement.consume(&pending, kind, word) { _ in preconditionFailure() })
      applyMacWindowCommand(self, kind, word)
    }
    layoutSubtreeIfNeeded()
  }
}

final class SceneLinkTextView: NSView { let textView = NSView() }

// AppKit wraps the two Objective-C rectangles as optional values in Swift.
final class CameraScreen: NSScreen {
  var origin = CGPoint(x: -1512, y: -234)
  override var frame: CGRect { CGRect(origin: origin, size: CGSize(width: 1512, height: 982)) }
  override var safeAreaInsets: NSEdgeInsets { NSEdgeInsets(top: 32, left: 0, bottom: 0, right: 0) }
  override var __auxiliaryTopLeftArea: CGRect {
    CGRect(x: frame.minX, y: frame.maxY - 32, width: 670.5, height: 32)
  }
  override var __auxiliaryTopRightArea: CGRect {
    CGRect(x: frame.maxX - 662.5, y: frame.maxY - 32, width: 662.5, height: 32)
  }
}

class SampleWindow: NSWindow {
  let camera = CameraScreen()
  private var reading = false
  override var screen: NSScreen? { reading ? camera : super.screen }

  // AppKit still needs the actual display when it moves a window.
  func onCameraScreen<T>(_ sample: () -> T) -> T {
    reading = true
    defer { reading = false }
    return sample()
  }
}

@MainActor private func checkAreas(_ sample: WindowSample, in owner: NSView) {
  guard let window = owner.window as? SampleWindow,
    let left = window.camera.auxiliaryTopLeftArea, let right = window.camera.auxiliaryTopRightArea,
    let frames = sample.frames
  else { fatalError("missing camera areas") }
  let bounds = window.convertToScreen(owner.convert(owner.bounds, to: nil))
  precondition(sample.screen == SIMD4<Float>(32, 0, 0, 0))
  for (area, local) in [(left, frames.left), (right, frames.right)] {
    precondition(local.size == area.size, "camera area size changed")
    precondition(abs(local.minX - (area.minX - bounds.minX)) < 0.001, "camera area x")
    precondition(abs(local.minY - (bounds.maxY - area.maxY)) < 0.001, "camera area y")
  }
}

final class ExactWindow: SampleWindow {
  weak var sessionView: SessionView?
  var presented: [NSWindow] = []
  override var sheets: [NSWindow] { presented }
}
let macAccessory = false
func showMacWindow(_ window: ExactWindow) {}
func hideMacWindowIfKept(_ window: ExactWindow) -> Bool { false }
@MainActor final class MacPopoverHost {
  var popovers: [NSPopover] = []
}
@MainActor final class MacDialogHost {
  let nativePopovers = MacPopoverHost()
}

struct ExactSafeAreaInsets { var top, right, bottom, left: Float }
let readsWindowContent = true
let readsScreen = true
let readsNativeChain = true
struct ExactWindowRect { var x, y, width, height: Float }
let readsAuxiliary = true
struct ExactWindowFrames {
  var session, content, display: ExactWindowRect
  var content_safe: ExactSafeAreaInsets
  let page_zoom: Double
  let auxiliary: (ExactWindowRect, ExactWindowRect)
  let reads_auxiliary: Bool
}
func reportWindowInsets(
  _ raw: UnsafeMutableRawPointer, _: Float, _: Float, _: Float, _: ExactSafeAreaInsets, _: Bool,
  _ content: ExactSafeAreaInsets, _: Bool, _: ExactSafeAreaInsets,
  _ frames: UnsafePointer<ExactWindowFrames>?
) -> Int32 {
  guard let frames else { return -1 }
  let expected = raw.assumingMemoryBound(to: Double.self).pointee
  return frames.pointee.page_zoom == expected && content.top > 0 ? 1 : -1
}

@MainActor func openWindow() -> (ExactWindow, SessionView) {
  let frame = NSMakeRect(100, 100, 800, 600)
  let window = ExactWindow(
    contentRect: frame, styleMask: [.titled, .resizable, .fullSizeContentView],
    backing: .buffered, defer: false)
  let view = SessionView(frame: frame)
  view.wantsLayer = true
  window.contentView = view
  window.sessionView = view
  view.layoutSubtreeIfNeeded()
  return (window, view)
}

MainActor.assumeIsolated {
  NSApplication.shared.setActivationPolicy(.accessory)
  let (window, view) = openWindow()
  let (other, sibling) = openWindow()
  let backing = window.backingScaleFactor
  let top = view.safeAreaInsets.top
  precondition(top > 0 && view.pageZoom.factor == 1)
  let scroll = NSScrollView(frame: NSMakeRect(10, 60, 240, 130))
  scroll.automaticallyAdjustsContentInsets = false
  let document = SessionView(frame: NSMakeRect(0, 0, 240, 1000))
  scroll.documentView = document
  view.addSubview(scroll)
  let container = NSView(frame: NSMakeRect(18, 230, 120, 40))
  document.addSubview(container)
  let child = NSView(frame: container.bounds)
  child.setAccessibilityElement(true)
  container.addSubview(child)
  view.views[1] = container
  scroll.contentView.scroll(to: NSPoint(x: 0, y: 210))
  scroll.reflectScrolledClipView(scroll.contentView)
  let offset = scroll.contentView.bounds.origin
  precondition(offset.y == 210)
  let panel = NSView(frame: NSMakeRect(0, 0, 200, 100))
  let pop = NSPopover()
  let controller = NSViewController()
  controller.view = macPopoverContent(view, panel, child)
  pop.contentViewController = controller
  (view.dialogHostStorage as! MacDialogHost).nativePopovers.popovers.append(pop)
  precondition(macPopoverContent(view, panel, sibling) === panel)
  view.changes = 0
  view.shadowCarrier.requested = false
  view.zoom(1.25)
  precondition(view.shadowCarrier.requested, "a zoom invalidates sibling shadow bitmaps")
  precondition(pop.contentSize == NSMakeSize(250, 125))
  precondition(panel.frame.size == NSMakeSize(200, 100))
  // A resize reaches the container in window points and the content in session points.
  let wrapper = controller.view
  wrapper.setFrameSize(NSMakeSize(300, 150))
  precondition(panel.frame.size == NSMakeSize(240, 120))
  precondition(wrapper.convert(NSMakeRect(0, 0, 240, 120), to: nil).size == NSMakeSize(300, 150))
  wrapper.frame = NSMakeRect(0, 0, 250, 125)
  precondition(panel.frame.size == NSMakeSize(200, 100))
  precondition(view.bounds.size == NSMakeSize(640, 480))
  precondition(view.safeAreaInsets.top == top / 1.25 && view.windowInsets.top == top)
  precondition(window.backingScaleFactor == backing && macRasterScale(child, 2) == 2.5)
  precondition(child.frame == container.bounds && child.frame.size == NSMakeSize(120, 40))
  let frame = child.convert(child.bounds, to: nil)
  precondition(frame.size == NSMakeSize(150, 50))
  precondition(child.accessibilityFrame() == window.convertToScreen(frame))
  let p = NSPoint(x: 20, y: 10)
  let hit = child.convert(p, to: nil)
  precondition(child.convert(hit, from: nil) == p)
  precondition(view.hitTest(view.superview!.convert(hit, from: nil)) === child)
  // A clip snaps the top edge to the nearest backing pixel.
  let snapped = scroll.contentView.bounds.origin
  precondition(abs(snapped.y - offset.y) * backing * 1.25 <= 0.500001)
  precondition(sibling.pageZoom.factor == 1 && sibling.bounds.width == 800)
  sibling.zoom(0.5)
  precondition(sibling.bounds.width == 1600 && view.bounds.width == 640)
  view.zoom(1.25)
  precondition(view.changes == 1 && !view.needsLayout)
  window.setContentSize(NSMakeSize(900, 600))
  precondition(view.bounds.width == 720 && scroll.contentView.bounds.origin == snapped)
  view.zoom(1)
  precondition(pop.contentSize == NSMakeSize(200, 100))
  precondition(view.bounds.size == view.frame.size && view.changes == 2)
  precondition(scroll.contentView.bounds.origin == offset)
  precondition(child.convert(child.bounds, to: nil).size == child.bounds.size)
  view.zoom(.nan)
  precondition(view.refused && view.changes == 2 && view.pageZoom.factor == 1)
  precondition(other.contentView === sibling && sibling.pageZoom.factor == 0.5)
  // Hierarchy readers keep the original window measurements at every zoom.
  for nested in [false, true] {
    let (window, view) = openWindow()
    if nested {
      let content = NSView(frame: view.frame)
      window.contentView = content
      content.addSubview(view)
      view.additionalSafeAreaInsets = NSEdgeInsets(top: 17, left: 0, bottom: 0, right: 0)
    }
    let split = NSSplitView(frame: NSMakeRect(21, 13, 250, 170))
    let inspector = AppRoutePane(frame: split.bounds)
    view.addSubview(split)
    split.addSubview(inspector)
    inspector.split = split
    let column = SheetSource()
    let sheet = SheetWindow(
      contentRect: NSMakeRect(210, 190, 400, 260), styleMask: [.titled],
      backing: .buffered, defer: false)
    let pane = AppRoutePane(frame: .zero)
    sheet.contentView = pane
    sheet.presenter = window
    window.presented = [sheet]
    let child = SheetWindow(
      contentRect: NSMakeRect(260, 210, 250, 120), styleMask: [.titled],
      backing: .buffered, defer: false)
    child.presenter = sheet
    sheet.presented = [child]
    let detail = AppRoutePane(frame: .zero)
    child.contentView = detail
    var callbacks: [String] = []
    pane.onLayout = { callbacks.append("sheet") }
    detail.onLayout = { callbacks.append("child") }
    let reader = SheetSource()
    column.changed(inspector, view)
    precondition(callbacks.isEmpty, "An inspector change refreshed a document sheet")
    reader.changed(pane, view)
    precondition(callbacks == ["child"], "A changed presenter must refresh its immediate child")
    @MainActor func readSheet() -> SheetSource.Sample {
      sheet.onCameraScreen { reader.sample(pane, view, safe: pane.safeAreaInsets)! }
    }
    sheet.camera.origin = CGPoint(x: 0, y: 0)
    let original = readSheet()
    checkAreas(original.window, in: pane)
    let expectedFrame = CGRect(
      x: window.frame.minX - sheet.frame.minX, y: sheet.frame.maxY - window.frame.maxY,
      width: window.frame.width, height: window.frame.height)
    precondition(!original.embedded && original.session == original.parent)
    precondition(original.session == expectedFrame)
    let source = WindowSource()
    @MainActor func readWindow() -> WindowSample {
      window.onCameraScreen { source.sample(view, safe: view.windowInsets, view.pageZoom) }
    }
    let plain = readWindow()
    precondition(plain.content!.x > 0 && plain.screen != nil)
    for factor in [1.5, 1.1, 2, 0.75, 1] {
      view.zoom(factor)
      let zoomed = readWindow()
      precondition(zoomed.content == plain.content && zoomed.screen == plain.screen)
      precondition(zoomed.frames == plain.frames)
      checkAreas(zoomed, in: view)
      let presented = readSheet()
      precondition(presented == original, "Sheet moved at \(factor) to \(presented.session)")
      let paneSafe = inspector.safeAreaInsets
      view.frameReads = 0
      let embedded = window.onCameraScreen { column.sample(inspector, view, safe: paneSafe)! }
      precondition(view.frameReads == 1, "Session frame read \(view.frameReads) times")
      checkAreas(embedded.window, in: inspector)
      precondition(embedded.sessionSafe.x == Float(view.windowInsets.top))
      precondition((embedded.sessionSafe != embedded.window.frames!.safe) == nested)
      precondition(
        embedded.embedded && embedded.session == plain.frames!.session,
        "Inspector at \(factor) reports \(embedded.session), document \(plain.frames!.session)")
      precondition(
        embedded.parent == source.topDown(view.convert(split.frame, to: nil), in: window))
      var expected = factor
      let status = zoomed.report(
        &expected, Float(view.bounds.width), Float(view.bounds.height),
        16, zoomed.edges(plain.frames?.safe))
      precondition(status == 1)
    }
    window.setFrameOrigin(CGPoint(x: window.frame.minX + 11, y: window.frame.minY - 7))
    let moved = readWindow()
    checkAreas(moved, in: view)
    precondition(moved.frames?.left == plain.frames?.left.offsetBy(dx: -11, dy: -7))
    precondition(readSheet().window == original.window)
  }
}
