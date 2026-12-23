import UIKit

typealias SceneAckHandler = (CFRunLoopObserver?, CFRunLoopActivity) -> Void

@MainActor func sceneContentDidLayoutHook(
  _ view: SessionView, _ content: UIView, layout: Bool = false
) {
  if let c = content as? SceneContent { view.scheduleOwnerReport(c, layout: layout) }
}

enum ProbeTable { case viewmargins }
enum SceneTable: UInt32 { case controllermargins, scrollposition }
struct Revision {
  var entries: [ExactSceneEntry] = []
  var scroll_positions: [ExactSceneScrollPosition] = []
  var nodes = [Node]()
  var controller_margins: [ExactSceneControllerMargins] = []
  var removals: [ExactSceneRemoval] = []
}
enum ScenePresentation: UInt32 { case sheet = 1 }
enum SceneFlag { static let scrolls: UInt32 = 1 << 3 }
extension ExactSceneNode {
  var frame: CGRect {
    CGRect(x: CGFloat(x), y: CGFloat(y), width: CGFloat(width), height: CGFloat(height))
  }
}
func reorderCredit(_ host: SessionView, _ id: UInt32) -> UIEdgeInsets { .zero }

final class ProbeSnapshot {
  func inert(_ id: UInt32) -> Bool { false }
  var target = CGPoint.zero
  var parents: [UInt32: Int64] = [14: 11]
  func parent(_ id: UInt32) -> Int64 { parents[id] ?? -1 }
  var entries: [ExactSceneEntry] { [] }
  var header = ExactSceneHeader()
  var generation: UInt32 = 2
  var minimum: ExactSceneControllerMargins?
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneControllerMargins? {
    id == minimum?.node ? minimum : nil
  }
  var margins: ExactSceneViewMargins?
  func row(_ id: UInt32, _ table: ProbeTable) -> ExactSceneViewMargins? {
    id == 93 ? margins : nil
  }
  func node(_ id: UInt32) -> ExactSceneNode? {
    var node = ExactSceneNode()
    node.generation = generation
    if id == 14 {
      node.x = Float(target.x)
      node.y = Float(target.y)
      node.width = 8
      node.height = 8
    } else {
      node.flags = SceneFlag.scrolls
    }
    return node
  }
}

// The fold probe uses page views without presenting a navigation controller.
struct ProbeSheets {
  var resizingSheet = false
  weak var heldSheetLayout: UIView?
  var boundsUpdatePending = false
  var order: [UInt32] = []
  func group(of nav: UINavigationController) -> UInt32? { nil }
  let dismissalOwners: [UInt32: (UInt64, UInt32, UInt32)] = [:]
  var navigation: [UInt32: UINavigationController] = [:]
}

@MainActor func settleWindowPlacement(_ host: SessionView, from previous: CGSize) {
  host.restoredPlacements.append(previous)
}

extension SessionView {
  func resize(_ frame: CGRect) -> Bool {
    guard self.frame != frame else { return false }
    self.frame = frame
    return true
  }

  func isPushing(_: UIViewController) -> Bool { false }

  func layoutEntries(containersOnly: Bool) {
    guard containersOnly, let sidebar = controllers[43]?.viewIfLoaded else { return }
    controllers[42]?.viewIfLoaded?.frame =
      bounds.divided(
        atDistance: sidebar.bounds.width, from: .minXEdge
      ).remainder
  }

  func finishSheetDismissal(_ group: UInt32, _ owner: (UInt64, UInt32, UInt32)) {
    fatalError("unexpected sheet dismissal")
  }
}

typealias GeometryScrollBase = UIScrollView
@MainActor func readsNativeHierarchy(_ view: SessionView) -> Bool { true }
@MainActor func usesOwnerViewport(_ view: SessionView) -> Bool { true }
let readsOwnerBand = true
let readsFirstSectionTop = true
let readsVerticalBarEdge = true

@MainActor private func expectedBarEdge(_ view: UIView) -> UInt8 {
  let traits = view.traitCollection
  if hasHingeSDK, traits.responds(to: NSSelectorFromString("verticalBarEdge")),
    let raw = traits.value(forKey: "verticalBarEdge") as? NSNumber
  {
    return raw.uint8Value + 1
  }
  return 0
}

extension FoldHostProbeMain {
  static func pendingObserver() -> CFRunLoopObserver {
    CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, false, 0) {
      _, _ in
    }
  }

  static func windowTransition() {
    let screen = ScreenController()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 669, height: 951))
    screen.view.frame = window.bounds
    window.addSubview(screen.view)
    let host = SessionView(frame: window.bounds)
    screen.sessions = [host]
    screen.view.addSubview(host)
    defer { FoldHost.detach(from: host) }
    let page = SceneContent(frame: host.bounds)
    page.tag = 7
    page.host = host
    let detail = UIViewController()
    detail.view = page
    host.controllers[42] = detail
    host.addSubview(page)
    host.viewport = host.bounds.size
    probe_contain()
    defer { probe_cover() }
    let sidebar = SceneContent(frame: CGRect(x: 0, y: 0, width: 220, height: 951))
    sidebar.tag = 8
    sidebar.host = host
    let primary = UIViewController()
    primary.view = sidebar
    host.controllers[43] = primary
    host.entryByNode[8] = ProbeEntry(visit: 43)
    host.addSubview(sidebar)
    let initial = probe_second_calls()
    window.layoutIfNeeded()
    drainOwnerReports()
    check(probe_second_calls() == initial + 1, "missing initial sidebar measurement")
    sidebar.removeFromSuperview()
    host.controllers[43] = nil
    let change = BackTransition(from: screen, to: screen, interactive: false)
    change.transitionDuration = 0
    let size = CGSize(width: 678, height: 466)
    let before = probe_owner_calls()
    let other = probe_second_calls()
    let taken = host.takes
    @MainActor func holdRevision() {
      let observer = pendingObserver()
      host.acknowledgement = observer
      setViewportAck(host) { current, _ in
        check(current === observer, "resize acknowledged a different revision")
        host.acknowledgement = nil
        setViewportAck(host, nil)
      }
    }
    holdRevision()
    host.nextTake = {
      check(host.acknowledgement == nil, "the hinge report blocked the window")
      holdRevision()
      // UIKit lays out the returning sidebar before the host places both columns.
      host.controllers[43] = primary
      host.addSubview(sidebar)
      sidebar.frame.size.height = size.height
      sidebar.layoutIfNeeded()
      check(probe_second_calls() == other, "returning sidebar published before column placement")
      host.nextTake = {
        check(host.acknowledgement == nil, "the window revision blocked the column measurements")
      }
    }
    var completed = false
    DispatchQueue.main.async {
      screen.viewWillTransition(to: size, with: change)
      _ = change.animate(alongsideTransition: nil) { _ in
        check(host.viewport == size, "window waited past the resize transition")
        check(
          probe_owner_calls() == before + 1 && probe_owner().width == 458,
          "detail used its old column at transition completion")
        check(probe_second_calls() == other + 1, "sidebar waited past transition completion")
        check(host.takes == taken + 2, "the column measurements need one shared publication")
        completed = true
      }
      window.frame.size = size
      screen.view.frame = window.bounds
      host.frame = window.bounds
      host.scheduleOwnerReport(page)
      host.scheduleViewportUpdate()
      window.layoutIfNeeded()
      change.animations.forEach { $0(change) }
      change.completions.forEach { $0(change) }
    }
    drainOwnerReports()
    check(completed, "the resize coordinator missed completion")
    check(
      probe_owner_calls() == before + 1 && probe_second_calls() == other + 1,
      "the queued callback repeated a consumed measurement")
  }
}

extension FoldHostProbeMain {
  static func verifyBarWidths() {
    let content = CGRect(x: 80, y: 10, width: 600, height: 700)
    let left = CGRect(x: 0, y: 50, width: 80, height: 600)
    let right = left.offsetBy(dx: 680, dy: 0)
    let first = CGRect(x: 80, y: 0, width: 300, height: 720)
    let last = first.offsetBy(dx: 300, dy: 0)
    func side(_ page: CGRect, _ rail: CGRect) -> UInt32 {
      adjoiningSide(page: page, content: content, rail: rail, pixel: 0.5)
    }
    check(side(first, left) == 2 && side(first, right) == 1, "first pane saw a distant bar")
    check(side(last, left) == 1 && side(last, right) == 3, "last pane saw a distant bar")
    check(side(last.offsetBy(dx: -0.5, dy: 0), right) == 3, "lost a pixel at the edge")
    check(side(last.offsetBy(dx: -1, dy: 0), right) == 1, "crossed the adjoining pixel")
    check(side(last, right.offsetBy(dx: 0, dy: 660)) == 1, "no vertical overlap")
    check(side(content, .null) == 1 && side(content, content) == 1, "covered or hidden bar")
    let bounds = CGRect(x: 0, y: 0, width: 760, height: 720)
    for onLeft in [true, false] {
      func inset(_ n: CGFloat) -> UIEdgeInsets {
        UIEdgeInsets(top: 0, left: onLeft ? n : 0, bottom: 0, right: onLeft ? 0 : n)
      }
      for (shift, safe): (CGFloat, CGFloat) in [(80, 12), (0, 116), (16, 84)] {
        let split = sidebarSplit(
          bounds, child: bounds.inset(by: inset(shift)),
          inherited: inset(24), safe: inset(safe), extra: inset(12))
        check(split.remainder == bounds.inset(by: inset(80)), "wrong sidebar edge or width")
      }
    }
  }

  @available(iOS 18.0, *)
  private static func verifySidebarReadings(_ host: SessionView) {
    final class Page: UIView {
      var reads = 0
      var left: CGFloat?
      override var safeAreaInsets: UIEdgeInsets {
        reads += 1
        var safe = super.safeAreaInsets
        if let left { safe.left = left }
        return safe
      }
    }
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 1024, height: 768))
    let tabs = UITabBarController()
    tabs.traitOverrides.userInterfaceIdiom = .pad
    tabs.traitOverrides.horizontalSizeClass = .regular
    tabs.mode = .tabSidebar
    let child = UIViewController()
    let page = Page(frame: window.bounds)
    child.view = page
    child.title = "Gallery"
    tabs.viewControllers = [child]
    window.rootViewController = tabs
    window.isHidden = false
    defer { window.isHidden = true }
    // UIKit can reset the sidebar when it first lays out the compact window.
    tabs.view.layoutIfNeeded()
    tabs.sidebar.isHidden = false
    tabs.view.layoutIfNeeded()
    page.layoutIfNeeded()
    var sample = probe_owner()
    var regions = probe_regions()
    page.left = 76
    page.reads = 0
    _ = reportController(
      host, child, host.session!, ExactContentOwnerId(node: 7, generation: 2),
      &sample, 0, 0, nil, &regions)
    let measured = probe_band(0)
    check(page.reads == 1, "sidebar and page read the same safe area twice")
    check(
      measured.insets.left == 76 && measured.bar_side == 2 && measured.bar_width == 76,
      "sidebar disagreed with the live page")
    let captured = ExactSafeAreaInsets(top: 0, right: 0, bottom: 0, left: 98)
    page.reads = 0
    _ = reportController(
      host, child, host.session!, ExactContentOwnerId(node: 7, generation: 2),
      &sample, 0, 0, nil, &regions, captured)
    let reported = probe_band(0)
    check(
      page.reads == 0 && reported.insets.left == 98 && reported.bar_width == 98,
      "sidebar resampled the captured page")
    if #available(iOS 26.0, *) {
      let guide = probe_band(5)
      let parent = probe_band(1)
      let rect = tabs.contentLayoutGuide.layoutFrame
      check(
        guide.available == 1 && guide.relation == 5 && guide.kinds == 0
          && guide.frame.width == parent.frame.width && guide.frame.height == parent.frame.height
          && guide.insets.top == Float(max(0, rect.minY - tabs.view.bounds.minY)),
        "wrong tab guide")
    }
  }

  private static func verifyOpposingInsets() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let root = UIViewController()
    window.rootViewController = root
    window.isHidden = false
    defer { window.isHidden = true }
    let host = SessionView(frame: window.bounds)
    root.view.addSubview(host)
    let child = UIViewController()
    root.addChild(child)
    let pane = child.view!
    pane.frame = CGRect(x: 20, y: 90, width: 300, height: 300)
    host.addSubview(pane)
    child.didMove(toParent: root)
    let guide = pane.safeAreaLayoutGuide
    func report(_ edges: UIEdgeInsets) {
      child.additionalSafeAreaInsets = edges
      window.layoutIfNeeded()
      pane.layoutIfNeeded()
      host.reportContentOwner(
        pane, rect: guide.layoutFrame, node: 7, generation: 2, session: host.session!)
    }
    report(.zero)
    let before = probe_owner_calls()
    report(UIEdgeInsets(top: 271, left: 0, bottom: 30, right: 0))
    check(probe_owner_calls() == before, "overlapping vertical edges supplied usable height")
    report(UIEdgeInsets(top: 269, left: 0, bottom: 30, right: 0))
    let vertical = probe_owner().safe_area
    check(
      probe_owner_calls() == before + 1 && vertical.top == 269 && vertical.bottom == 30,
      "lost the last point of height")
    report(UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 271))
    check(probe_owner_calls() == before + 1, "overlapping horizontal edges supplied usable width")
    report(UIEdgeInsets(top: 0, left: 30, bottom: 0, right: 269))
    let horizontal = probe_owner().safe_area
    check(
      probe_owner_calls() == before + 2 && horizontal.left == 30 && horizontal.right == 269,
      "lost the last point of width")
  }

  private static func verifySheetReadings() {
    // A second read exposes a change between the two uses of the same view.
    final class MovingEdge: UIView {
      var top: CGFloat = 0
      override var safeAreaInsets: UIEdgeInsets {
        top += 1
        return UIEdgeInsets(top: top, left: 2, bottom: 3, right: 4)
      }
    }
    final class Sheet: UIViewController {
      weak var presenter: UIViewController?
      override var presentingViewController: UIViewController? { presenter }
    }
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let root = UIViewController()
    let page = MovingEdge(frame: window.bounds)
    root.view = page
    window.rootViewController = root
    window.isHidden = false
    defer { window.isHidden = true }
    let host = SessionView(frame: page.bounds)
    page.addSubview(host)
    let sheet = Sheet()
    sheet.presenter = root
    let pane = MovingEdge(frame: CGRect(x: 0, y: 400, width: 390, height: 444))
    sheet.view = pane
    page.addSubview(pane)
    page.top = 50
    pane.top = 10
    func report(_ rect: CGRect) {
      host.reportContentOwner(pane, rect: rect, node: 7, generation: 2, session: host.session!)
    }
    report(pane.bounds)
    let owner = probe_band(0).insets.top
    check(owner == probe_owner().safe_area.top, "sheet read its allocation twice")
    check(
      probe_band(1).relation == 1 && probe_band(3).relation == 3
        && probe_band(1).insets.top == probe_band(3).insets.top
        && probe_band(1).insets.top != owner, "presenter and root disagree")
    report(pane.bounds.insetBy(dx: 0, dy: 80))
    check(
      probe_owner().safe_area.top == 80 && probe_band(0).insets.top != 80
        && probe_band(0).insets.top != owner, "guide replaced the live safe area")
    let captured = pane.safeAreaInsets
    let calls = probe_owner_calls()
    report(pane.bounds.offsetBy(dx: pane.bounds.width, dy: 0))
    check(probe_owner_calls() == calls, "guide outside the page supplied usable width")
    host.reportContentOwner(
      pane, rect: pane.bounds.insetBy(dx: 0, dy: 60), insets: captured,
      node: 7, generation: 2, session: host.session!)
    check(
      probe_owner().safe_area.top == 60 && probe_band(0).insets.top == Float(captured.top),
      "guide discarded the page measurement taken during layout")
    sheet.presenter = nil
    root.addChild(sheet)
    sheet.didMove(toParent: root)
    report(pane.bounds)
    let parent = probe_band(1)
    let named = probe_band(3)
    check(
      parent.relation == 0 && named.relation == 3 && parent.insets.top == named.insets.top,
      "parent and root disagree: \(parent.insets.top) and \(named.insets.top)")
    var sample = probe_owner()
    var regions = probe_regions()
    let allocation = ExactSafeAreaInsets(top: 81, right: 9, bottom: 10, left: 7)
    sample.safe_area = allocation
    _ = reportController(
      host, root, host.session!, ExactContentOwnerId(node: 7, generation: 2), &sample, 0, 0,
      nil, &regions, allocation)
    check(
      probe_band(0).insets.top == 81 && probe_band(2).relation == 3
        && probe_band(2).insets.top == 81, "root lost the owner's raw inset")
  }

  static func verifyNativeChain(_ host: SessionView, _ content: UIView) {
    let owner = probe_band(0)
    let raw = content.safeAreaInsets
    let rect = content.convert(content.bounds, to: content.window)
    check(
      owner.available == 1 && owner.relation == 0 && owner.insets.top == Float(raw.top)
        && owner.insets.bottom == Float(raw.bottom) && owner.frame.y == Float(rect.minY)
        && owner.frame.height == Float(rect.height), "raw owner replaced by allocation")
    check(
      probe_band(1).relation == 2 && probe_band(1).frame.width == Float(host.bounds.width)
        && probe_band(2).relation == 4, "missing session or window")

    verifyOpposingInsets()
    verifySheetReadings()
    if #available(iOS 18.0, *) { verifySidebarReadings(host) }
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let child = UIViewController()
    let navigation = UINavigationController(rootViewController: child)
    window.rootViewController = navigation
    window.isHidden = false
    defer { window.isHidden = true }
    navigation.view.layoutIfNeeded()
    verifyScrollGuides(in: child.view)
    child.additionalSafeAreaInsets.top = 13
    child.view.layoutIfNeeded()
    var sample = probe_owner()
    var regions = probe_regions()
    _ = reportController(
      host, child, host.session!, ExactContentOwnerId(node: 7, generation: 2),
      &sample, 0, 0, nil, &regions)
    check(
      probe_band(0).vertical_bar_edge == expectedBarEdge(child.view)
        && probe_band(1).vertical_bar_edge == 0, "wrong controller edge")
    let parent = probe_band(1)
    check(
      parent.available == 1 && parent.relation == 0 && parent.kinds == 1
        && parent.insets.top == Float(navigation.view.safeAreaInsets.top)
        && probe_band(0).insets.top == Float(child.view.safeAreaInsets.top)
        && probe_band(0).insets.top != parent.insets.top, "controller parent lost")
    check(
      probe_band(2).relation == 2 && probe_band(3).relation == 3
        && probe_band(3).kinds == 0 && probe_band(3).insets.top == parent.insets.top
        && probe_band(4).relation == 4
        && probe_band(4).available == 1 && probe_band(4).frame.width == Float(window.bounds.width),
      "related views did not follow parents")
    verifyBarWidths()
    if #available(iOS 18.0, *) {
      check(
        probe_band(0).bar_side == 1 && probe_band(0).bar_width == 0
          && probe_band(1).bar_side == 0, "clear allocation or parent was misreported")
      var empty = ExactNativeBand()
      let unloaded = UIViewController()
      readAdjacentBar(unloaded, &empty, guide: nil) { _ in nil }
      check(!unloaded.isViewLoaded && empty.bar_side == 0, "loaded an offscreen page")
    }
    check(probe_band(0).sidebar_available == 0, "invented a sidebar outside tabs")
    #if compiler(>=6.4)
      if #available(iOS 27.0, *), hasHingeSDK {
        let page = SceneContent(frame: child.view.bounds)
        page.tag = 7
        child.view = page
        let tabs = UITabBarController()
        tabs.mode = .tabSidebar
        window.rootViewController = tabs
        tabs.viewControllers = [navigation]
        tabs.view.layoutIfNeeded()
        for hidden in [true, false] {
          tabs.sidebar.isHidden = hidden
          _ = reportController(
            host, child, host.session!, ExactContentOwnerId(node: 7, generation: 2),
            &sample, 0, 0, nil, &regions)
          check(tabs.sidebar.delegate === host, "missing availability observer")
          check(
            probe_band(0).sidebar_available == (tabs.sidebar.isAvailable ? 2 : 1)
              && probe_band(1).sidebar_available == 0, "wrong owner sidebar availability")
        }
        let previous = host.controllers[42]
        host.controllers[42] = child
        page.host = host
        defer {
          page.host = nil
          host.controllers[42] = previous
        }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        let before = probe_owner_calls()
        for _ in 0..<3 {
          host.tabBarController(tabs, sidebarAvailabilityDidChange: tabs.sidebar)
        }
        check(probe_owner_calls() == before, "reentered layout from sidebar callback")
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        check(probe_owner_calls() == before + 1, "sidebar changes did not coalesce")
      }
    #endif
  }
}

extension FoldHostProbeMain {
  static func verifyKeyboardEdges(_ root: UIView, _ child: UIView) {
    let keyboard = root.keyboardLayoutGuide
    let existing = root.widthAnchor.constraint(greaterThanOrEqualToConstant: 0)
    keyboard.setConstraints([existing], activeWhenNearEdge: .top)
    _ = KeyboardEdges.update(root)
    let nearTop = keyboard.constraints(activeWhenNearEdge: .top)
    check(nearTop.count == 2 && nearTop.contains(existing), "replaced a host constraint")
    let count = root.layoutGuides.count
    // Control the independent decisions on each side of UIKit's tracking boundary.
    for edge: NSDirectionalRectEdge in [.top, .trailing, .bottom, .leading] {
      keyboard.constraints(activeWhenNearEdge: edge).last!.isActive = edge == .leading
      keyboard.constraints(activeWhenAwayFrom: edge).last!.isActive = edge == .bottom
    }
    // A floating drag can change the active constraints without laying out the root.
    var moved = ExactNativeBand()
    KeyboardEdges.read(child, into: &moved)
    check(moved.keyboard_near == 8 && moved.keyboard_away == 4, "drag waited for root layout")
    func sample(_ direction: UISemanticContentAttribute, expected: UInt8) {
      root.semanticContentAttribute = direction
      _ = KeyboardEdges.update(root)
      var band = ExactNativeBand()
      KeyboardEdges.read(child, into: &band)
      check(
        band.keyboard_tracking == 1 && band.keyboard_near == expected && band.keyboard_away == 4,
        "tracking lost the physical side or inferred the opposite state")
      check(
        !KeyboardEdges.update(root) && root.layoutGuides.count == count,
        "duplicate markers or update")
    }
    sample(.forceLeftToRight, expected: 8)
    sample(.forceRightToLeft, expected: 2)
    root.semanticContentAttribute = .unspecified
    var detached = ExactNativeBand()
    KeyboardEdges.read(UIView(), into: &detached)
    check(detached.keyboard_tracking == 0, "detached view reported tracking")
  }

  static func verifyEmbeddedViewport() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let screen = ScreenController()
    let outer = SessionView(frame: .zero)
    screen.sessions = [outer]
    screen.view.addSubview(outer)
    window.rootViewController = screen
    window.isHidden = false
    let child = UIViewController()
    let host = SessionView(frame: .zero)
    screen.addChild(child)
    child.view = host
    outer.addSubview(host)
    child.didMove(toParent: screen)
    defer {
      FoldHost.detach(from: host)
      window.isHidden = true
    }
    func verify(_ allocation: CGRect, _ extra: UIEdgeInsets) {
      host.frame = allocation
      child.additionalSafeAreaInsets = extra
      window.layoutIfNeeded()
      let before = probe_sample_calls()
      if host.viewport == .zero {
        check(host.prepareOpeningViewport() == nil, "embedded session refused")
      } else {
        host.fitViewport(cover: false)
        host.scheduleViewportUpdate()
        host.publishPendingViewport()
      }
      check(host.frame == allocation, "screen took the embedded session's frame: \(host.frame)")
      let sent = probe_last_sample()
      let safe = host.safeAreaInsets
      check(
        safe == extra && sent.width == Float(allocation.width)
          && sent.height == Float(allocation.height) && sent.safe_area.top == Float(safe.top)
          && sent.safe_area.right == Float(safe.right)
          && sent.safe_area.bottom == Float(safe.bottom)
          && sent.safe_area.left == Float(safe.left),
        "embedded viewport disagrees with its controller: \(safe), \(sent.width) × \(sent.height)")
      host.scheduleViewportUpdate()
      host.publishPendingViewport()
      check(probe_sample_calls() == before + 1, "repeated embedded viewport report")
    }
    window.layoutIfNeeded()
    let slot = outer.frame
    let inset = UIEdgeInsets(top: 13, left: 5, bottom: 17, right: 7)
    let initial = CGRect(x: 40, y: 120, width: 240, height: 400)
    let resized = CGRect(x: 55, y: 140, width: 210, height: 310)
    verify(initial, .zero)
    verify(initial, inset)
    verify(resized, inset)
    verify(resized, .zero)
    check(
      slot == screen.view.bounds && outer.frame == slot,
      "embedded session displaced the screen's session")
  }

  static func verifyDocumentChain() {
    verifyEmbeddedViewport()
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let root = UIViewController()
    window.rootViewController = root
    window.isHidden = false
    let host = SessionView(frame: CGRect(x: 30, y: 210, width: 240, height: 400))
    root.view.addSubview(host)
    defer {
      FoldHost.detach(from: host)
      window.isHidden = true
    }
    func report() {
      window.layoutIfNeeded()
      check(host.prepareOpeningViewport() == nil, "document viewport refused")
    }
    report()
    let first = probe_band(0)
    check(
      first.vertical_bar_edge == expectedBarEdge(host)
        && probe_band(1).vertical_bar_edge == 0, "wrong session edge")
    let frame = host.convert(host.bounds, to: window)
    check(
      first.available == 1 && first.relation == 0 && first.frame.x == Float(frame.minX)
        && first.frame.y == Float(frame.minY) && first.insets.top == Float(host.safeAreaInsets.top),
      "session view did not supply document chain")
    check(
      probe_band(1).relation == 2 && probe_band(2).relation == 3
        && probe_band(3).relation == 4 && probe_band(3).available == 1
        && probe_band(3).frame.width == Float(window.bounds.width)
        && probe_band(3).frame.height == Float(window.bounds.height)
        && probe_band(3).insets.bottom == Float(window.safeAreaInsets.bottom)
        && probe_band(3).insets.top == Float(window.safeAreaInsets.top),
      "wrong document relations")
    verifyKeyboardEdges(root.view, host)
    verifyViewMargins(host)
    verifyViewGeometry(host)
    let calls = probe_sample_calls()
    let top = probe_band(2).insets.top
    root.additionalSafeAreaInsets.top = 23
    report()
    check(
      probe_sample_calls() == calls + 1 && probe_band(2).insets.top != top
        && probe_band(2).insets.top == Float(root.view.safeAreaInsets.top)
        && probe_band(0).insets.top == first.insets.top, "root-only change missed")
    host.frame.origin.y += 11
    report()
    check(
      probe_sample_calls() == calls + 2 && probe_band(0).frame.y == first.frame.y + 11,
      "session translation did not move the raw frame")
    report()
    check(probe_sample_calls() == calls + 2, "duplicate document report")

    // Supply four distinct edges at the viewport boundary. A second read of
    // the live view here would describe a different instant.
    let captured = ExactSafeAreaInsets(top: 7, right: 11, bottom: 13, left: 17)
    _ = FoldHost.ensure(on: host).sendSample(
      session: host.session!, view: host, size: host.viewport, font: host.font,
      insets: captured, changed: true)
    for i in [0, 1] {
      let safe = probe_band(i).insets
      check(
        safe.top == 7 && safe.right == 11 && safe.bottom == 13 && safe.left == 17,
        "session hierarchy resampled the viewport")
    }
    check(
      probe_band(2).insets.top == Float(root.view.safeAreaInsets.top),
      "viewport insets replaced the root")
    report()
    check(probe_band(0).insets.top == first.insets.top, "stale session safe area")

    // An embedded session can be the root controller's own view.
    host.removeFromSuperview()
    root.view = host
    window.layoutIfNeeded()
    check(host.window === window, "session root did not mount")
    let shared = documentBands(host, insets: captured, matching: nil)!
    check(shared.count == 4 && shared[2].relation == 3, "lost the named root")
    let edge = shared[2].insets
    check(
      edge.top == 7 && edge.right == 11 && edge.bottom == 13 && edge.left == 17,
      "session root resampled the viewport")
    check(
      documentBands(host, insets: captured, matching: shared) == nil,
      "shared root repeated an unchanged sample")
    var sample = probe_owner()
    sample.safe_area = captured
    _ = reportController(
      host, root, host.session!, ExactContentOwnerId(node: 7, generation: 2),
      &sample, 0, 0, nil, nil, captured)
    for i in 0...2 {
      let band = probe_band(i)
      check(
        band.insets.left == 17 && band.insets.right == 11 && band.insets.bottom == 13
          && band.insets.top == 7, "owner, session and root used different samples")
    }
  }
}

extension FoldHostProbeMain {
  static func verifyViewGeometry(_ host: SessionView) {
    let card = UIScrollView(frame: CGRect(x: 8, y: 28, width: 210, height: 80))
    card.contentSize = CGSize(width: 480, height: 620)
    card.layoutMargins = UIEdgeInsets(top: 8, left: 30, bottom: 5, right: 5)
    host.addSubview(card)
    host.views[93] = card
    defer { host.views.removeValue(forKey: 93) }
    for offset in [CGPoint.zero, CGPoint(x: 10, y: 55)] {
      card.contentOffset = offset
      card.layoutIfNeeded()
      check(sampleViewGeometry(host), "missing view geometry")
      let guide = probe_guide()
      check(
        guide.top == 8 && guide.right == 5 && guide.bottom == 5 && guide.left == 30,
        "readable guide followed the document")
      if #available(iOS 26.0, *) {
        let regions = probe_view_regions()
        check(
          regions.present && regions.edges.1.1 == 5 && regions.edges.3.1 == 17.5,
          "view margins and readable region collapsed")
      }
    }
    if #available(iOS 26.0, *) {
      let all = probe_view_regions().edges
      let zero: (Float, Float, Float, Float) = (0, 0, 0, 0)
      probe_view_fields(0b101)
      check(sampleViewGeometry(host), "missing margin-only sample")
      let margin = probe_view_regions().edges
      check(
        margin.1 == all.1 && margin.2 == zero && margin.3 == zero && margin.4 == zero
          && probe_guide().left == 0,
        "margin-only reader sampled unrelated regions")
      probe_view_fields(0b01_0011)
      check(sampleViewGeometry(host), "missing readable-only sample")
      let readable = probe_view_regions().edges
      check(
        readable.1 == zero && readable.2 == zero && readable.3 == all.3 && readable.4 == zero
          && probe_guide().left == 30,
        "readable region and guide lost their independent requests")
      probe_view_fields(0b01_0111)
      check(sampleViewGeometry(host), "missing combined regions")
      let combined = probe_view_regions().edges
      check(
        combined.0 == zero && combined.1 == all.1 && combined.2 == zero
          && combined.3 == all.3 && combined.4 == zero && probe_guide().left == 30,
        "ordinary regions and guide changed when sampled together")
      probe_view_fields(3)
    }
    card.frame.size.height = 6
    card.layoutIfNeeded()
    check(sampleViewGeometry(host) && probe_guide().bottom == 0, "empty readable guide lost")
    card.removeFromSuperview()
    check(
      sampleViewGeometry(host) && !probe_view_regions().present && probe_guide().left == 0,
      "detached view retained its measurements")
  }
}

@MainActor private final class MarginProbe: UIView {
  var writes = 0
  override var directionalLayoutMargins: NSDirectionalEdgeInsets {
    didSet { writes += 1 }
  }
}

extension FoldHostProbeMain {
  static func returningPage() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    let root = UIViewController()
    let page = SceneContent(frame: host.bounds)
    page.tag = 7
    root.view = page
    let nav = UINavigationController(rootViewController: root)
    host.controllers[42] = root
    host.addSubview(page)
    page.host = host
    let initial = probe_owner_calls()
    page.setNeedsLayout()
    page.layoutIfNeeded()
    drainOwnerReports()
    check(
      probe_owner_calls() == initial + 1 && probe_owner().width == 390, "missing initial page width"
    )

    for width: CGFloat in [390, 510] {
      let detail = UIViewController()
      let change = BackTransition(from: detail, to: root, interactive: false)
      host.controllers[43] = detail
      page.removeFromSuperview()
      let calls = probe_owner_calls()
      let takes = host.takes
      host.bounds.size.width = width
      // willShow posts Back. UIKit lays out the destination before the scene removes Detail.
      host.postedPops[ObjectIdentifier(nav)] = ObjectIdentifier(change)
      page.frame = host.bounds
      host.addSubview(page)
      page.safeAreaInsetsDidChange()
      check(probe_owner_calls() == calls, "Back sampled before layout")
      page.setNeedsLayout()
      page.layoutIfNeeded()
      let firstWidth = probe_owner().width
      let firstTakes = host.takes - takes
      host.controllers[43] = nil
      drainOwnerReports()
      check(probe_owner_calls() == calls + 1, "expected one report for the returning page")
      if width == 390 {
        check(firstTakes == 0, "Back at a fixed size forced a layout turn")
      } else {
        check(firstWidth == 510 && firstTakes == 1, "Back committed the previous page width")
      }
      host.postedPops.removeAll()
    }
  }

  // The first layout enqueues a report. Its take can enqueue a second one.
  static func displayOwner(_ host: SessionView, _ page: SceneContent) {
    host.rotatingFrom = nil
    let prior = probe_owner_calls()
    for replacing in [false, true] {
      host.viewport = CGSize(width: 466, height: 678)
      host.viewportUpdatePending = true
      host.scheduleOwnerReport(page)
      let before = probe_owner_calls()
      DispatchQueue.main.async {
        check(probe_owner_calls() == before, "page ran ahead of a pending display resize")
        host.viewport = host.bounds.size
        host.viewportUpdatePending = false
        if replacing {
          host.controllers[42] = nil
        } else {
          host.scheduleOwnerReport(page)
        }
      }
      drainOwnerReports()
      check(probe_owner_calls() == prior + 1, "display resize repeated or lost the mounted page")
    }
  }

  private static func windowPadding() {
    func update(
      _ mode: UIScrollView.ContentInsetAdjustmentBehavior,
      motion: ResizingStrip.Motion = .idle, left: Float = 172, top: Float = 278,
      delta: (Float, Float)? = nil
    ) -> CGPoint {
      let host = SessionView(frame: CGRect(x: 0, y: 0, width: 375, height: 667))
      host.snapshot?.header.revision = 9
      let list = ResizingStrip(frame: host.bounds)
      let window = UIWindow(frame: host.bounds)
      window.addSubview(host)
      defer { host.removeFromSuperview() }
      list.host = host
      list.tag = 11
      list.contentSize = CGSize(width: 900, height: 1600)
      host.addSubview(list)
      host.views[11] = list
      host.locateScrollInset(11, under: host)
      host.policy = .init(mode: mode)
      host.used = ExactSafeAreaInsets(top: 140, right: 0, bottom: 90, left: 100)
      host.terms.overlap.top = 86
      host.terms.overlap.left = 84
      host.padding.top = 28
      host.padding.left = 32
      host.applyReportedInsets()
      let requests = Snapshot()
      requests.publish(host, left: 172, top: 278)
      check(list.contentOffset == CGPoint(x: 120, y: 220), "wrong initial padded position")

      // UIKit can move both axes before the window report. A gesture
      // can finish or a new request can arrive in that interval.
      list.motion = motion
      host.viewportInsets.top = 28
      host.viewportInsets.left = 32
      host.scheduleViewportUpdate()
      list.contentOffset = CGPoint(x: 124, y: 224)
      list.motion = .idle
      if let (x, y) = delta {
        list.scrollBy(x, y)
      } else {
        requests.publish(host, left: left, top: top)
      }
      host.terms.overlap.top = 82
      host.terms.overlap.left = 80
      host.padding.top = 0
      host.padding.left = 0
      host.applyReportedInsets()
      drainOwnerReports()
      return list.contentOffset
    }
    let start = CGPoint(x: 120, y: 220)
    let moved = CGPoint(x: 124, y: 224)
    for mode in [UIScrollView.ContentInsetAdjustmentBehavior.automatic, .always, .scrollableAxes] {
      check(update(mode) == start, "window padding moved an adjusted reader")
    }
    check(update(.never) == moved, "window padding undid a manual scroll")
    for motion in [ResizingStrip.Motion.tracking, .dragging, .decelerating] {
      check(update(.always, motion: motion) == moved, "window padding replayed live motion")
    }
    check(update(.always, left: 300) == CGPoint(x: 248, y: 220), "window padding lost scrollLeft")
    check(update(.always, top: 400) == CGPoint(x: 120, y: 342), "window padding lost scrollTop")
    check(update(.always, left: 176, top: 282) == moved, "window padding lost a matching request")
    check(
      update(.always, left: 0) == CGPoint(x: -80, y: 220), "window padding lost the first column")
    check(update(.always, top: 0) == CGPoint(x: 120, y: -82), "window padding lost the first row")
    check(
      update(.always, delta: (16, 0)) == CGPoint(x: 140, y: 220),
      "horizontal scrollBy lost the pending window position")
    check(
      update(.always, delta: (0, -16)) == CGPoint(x: 120, y: 208),
      "vertical scrollBy lost the pending window position")
  }

  static func unchangedPlacement() {
    windowTransition()
    windowPadding()
    let old = CGSize(width: 466, height: 678)
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 951, height: 669))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    defer { FoldHost.detach(from: host) }
    func resize() {
      host.viewport = old
      host.scheduleViewportUpdate()
      drainOwnerReports()
    }
    probe_set_sample_result(1)
    resize()
    check(host.restoredPlacements == [old], "unchanged placement kept the temporary window size")
    let pending = pendingObserver()
    host.nextTake = { [weak host] in host?.acknowledgement = pending }
    resize()
    check(host.acknowledgement === pending, "resize did not take the new scene")
    check(host.restoredPlacements == [old], "pending scene replayed an old placement")
    host.acknowledgement = nil
    host.rotatingFrom = old
    resize()
    check(host.restoredPlacements == [old], "rotation lost its window placement")
    host.rotatingFrom = nil
    host.viewportInsets.top += 1
    host.scheduleViewportUpdate()
    drainOwnerReports()
    check(host.restoredPlacements == [old], "safe edge change replayed a placement")
    probe_set_sample_result(0)
    resize()
    check(host.restoredPlacements == [old, old], "unchanged resize skipped its placement")
    probe_set_sample_result(1)
  }

  static func drainOwnerReports() {
    var finished = false
    DispatchQueue.main.async {
      DispatchQueue.main.async { finished = true }
    }
    let deadline = Date(timeIntervalSinceNow: 2)
    while !finished && Date() < deadline {
      RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
    }
    check(finished, "main queue failed to drain owner reports")
  }

  static func verifyControllerMinimum(_ host: SessionView, _ controller: UIViewController) {
    check(probe_first_top() == 35, "a controller without a bar lost the opening gap")
    let page = UIViewController()
    let nav = UINavigationController(rootViewController: page)
    nav.navigationBar.prefersLargeTitles = true
    page.navigationItem.largeTitleDisplayMode = .always
    func gap() -> Float { controllerMargins(page, 0, 0).first_section_top }
    check(gap() == 0, "a large title kept the opening gap")
    if #available(iOS 17.0, *) {
      let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 667, height: 375))
      window.rootViewController = nav
      window.isHidden = false
      let bar = nav.navigationBar
      nav.traitOverrides.verticalSizeClass = .regular
      bar.traitOverrides.verticalSizeClass = .compact
      nav.view.layoutIfNeeded()
      check(page.traitCollection.verticalSizeClass == .regular, "missing regular page")
      check(bar.traitCollection.verticalSizeClass == .compact, "missing compact bar")
      if #available(iOS 27.1, *), page.traitCollection.verticalBarEdge != .unspecified {
        check(gap() == 0, "compact height overrode the vertical bar")
      } else {
        check(gap() == 35, "compact height lost the inline gap")
      }
      nav.traitOverrides.verticalSizeClass = .compact
      bar.traitOverrides.verticalSizeClass = .regular
      nav.view.layoutIfNeeded()
      check(page.traitCollection.verticalSizeClass == .compact, "missing compact page")
      check(bar.traitCollection.verticalSizeClass == .regular, "missing regular bar")
      check(gap() == 0, "returning to a large title kept the compact gap")
      bar.traitOverrides.remove(UITraitVerticalSizeClass.self)
      nav.traitOverrides.remove(UITraitVerticalSizeClass.self)
      window.isHidden = true
      window.rootViewController = nil
    }
    nav.setNavigationBarHidden(true, animated: false)
    check(gap() == 35, "a hidden bar suppressed the opening gap")
    nav.setNavigationBarHidden(false, animated: false)
    page.navigationItem.largeTitleDisplayMode = .never
    if #available(iOS 27.1, *), page.traitCollection.verticalBarEdge != .unspecified {
      check(gap() == 0, "a vertical bar kept the opening gap")
    } else {
      check(gap() == 35, "an inline title suppressed the opening gap")
    }
    let inlineGap = gap()
    let middle = UIViewController()
    let last = UIViewController()
    nav.setViewControllers([page, middle, last], animated: false)
    func inheritedGap() -> Float { controllerMargins(last, 0, 0).first_section_top }
    check(inheritedGap() == inlineGap, "automatic title lost the inline gap")
    middle.navigationItem.largeTitleDisplayMode = .always
    check(inheritedGap() == 0, "automatic title skipped the nearer large title")
    middle.navigationItem.largeTitleDisplayMode = .automatic
    page.navigationItem.largeTitleDisplayMode = .automatic
    check(inheritedGap() == 0, "automatic root lost the bar preference")
    last.navigationItem.largeTitleDisplayMode = .never
    check(gap() == 0, "a later title changed the root gap")
    nav.setViewControllers([page], animated: false)
    let split = UISplitViewController(style: .doubleColumn)
    if #available(iOS 17.0, *) { split.traitOverrides.horizontalSizeClass = .regular }
    split.setViewController(nav, for: .primary)
    split.setViewController(UIViewController(), for: .secondary)
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 951, height: 669))
    window.rootViewController = split
    window.isHidden = false
    split.view.layoutIfNeeded()
    nav.setNavigationBarHidden(true, animated: false)
    check(!split.isCollapsed && gap() == 0, "sidebar added a grouped gap")
    split.setViewController(nil, for: .primary)
    check(gap() == 35, "detached list kept the sidebar gap")
    window.isHidden = true
    var row = ExactSceneControllerMargins()
    row.node = 93
    row.minimum = 2
    func apply() {
      host.snapshot?.minimum = row
      syncControllerMargins(host, Revision(controller_margins: [row]), false)
    }
    apply()
    check(controller.viewRespectsSystemMinimumLayoutMargins, "descendant changed controller")
    row.node = 7
    apply()
    check(!controller.viewRespectsSystemMinimumLayoutMargins, "owner ignored minimum opt-out")
    drainOwnerReports()
    check(probe_min_left() == 0 && probe_min_right() == 0, "explicit zero minimums")
    let calls = probe_owner_calls()
    apply()
    drainOwnerReports()
    check(probe_owner_calls() == calls, "identical minimum policy resampled the controller")
    row.minimum = 1
    apply()
    check(controller.viewRespectsSystemMinimumLayoutMargins, "explicit minimum ignored")
    row.minimum = 2
    apply()
    row.minimum = 0
    apply()
    check(controller.viewRespectsSystemMinimumLayoutMargins, "unset did not restore minimums")
    row.minimum = 2
    apply()
    host.snapshot?.minimum = nil
    syncControllerMargins(host, Revision(), true)
    check(controller.viewRespectsSystemMinimumLayoutMargins, "retagged owner kept opt-out")
    let before = controller.additionalSafeAreaInsets
    controller.additionalSafeAreaInsets = UIEdgeInsets(top: 9, left: 1, bottom: 2, right: 3)
    row.additional_top = 20
    row.additional_left = 1.5
    row.additional_bottom = -4
    row.additional_right = 6
    apply()
    check(
      controller.additionalSafeAreaInsets == UIEdgeInsets(top: 29, left: 2.5, bottom: -2, right: 9),
      "incorrect physical route edges")
    controller.additionalSafeAreaInsets.top += 4
    apply()
    check(
      controller.additionalSafeAreaInsets.top == 33, "stable policy changed presenter contribution")
    for amount: Float in [-20, -200] {
      row.additional_top = amount
      apply()
      check(
        controller.additionalSafeAreaInsets.top == 13 + CGFloat(amount), "route delta accumulated")
    }
    host.snapshot?.minimum = nil
    syncControllerMargins(host, Revision(), true)
    check(
      controller.additionalSafeAreaInsets == UIEdgeInsets(top: 13, left: 1, bottom: 2, right: 3),
      "removal lost the presenter contribution")
    controller.additionalSafeAreaInsets = before
    drainOwnerReports()
  }

  static func verifyViewMargins(_ host: SessionView) {
    let parent = UIView(frame: CGRect(x: 8, y: 28, width: 210, height: 80))
    parent.layoutMargins = UIEdgeInsets(top: 3, left: 37, bottom: 3, right: 21)
    host.addSubview(parent)
    defer { parent.removeFromSuperview() }
    let card = MarginProbe(frame: parent.bounds)
    let original = card.directionalLayoutMargins
    let preserve = card.preservesSuperviewLayoutMargins
    let inset = card.insetsLayoutMarginsFromSafeArea
    var row = ExactSceneViewMargins()
    func write() {
      host.snapshot?.margins = row
      applyViewMargins(host, card, 93)
      card.layoutIfNeeded()
    }
    write()
    parent.addSubview(card)
    row.mode = 2
    row.right_or_leading = 30
    row.left_or_trailing = 5
    row.from_safe_area = 2
    row.preserve = 2
    card.semanticContentAttribute = .forceLeftToRight
    write()
    check(
      !card.insetsLayoutMarginsFromSafeArea && card.layoutMargins.left == 30
        && card.layoutMargins.right == 5, "logical margins lost")
    let writes = card.writes
    write()
    check(writes > 0 && card.writes == writes, "unchanged margins written")
    card.semanticContentAttribute = .forceRightToLeft
    check(card.layoutMargins.left == 5 && card.layoutMargins.right == 30, "logical margins frozen")
    row.mode = 1
    write()
    card.semanticContentAttribute = .forceLeftToRight
    check(
      card.layoutMargins.left == 5 && card.layoutMargins.right == 30, "physical margins reversed")
    row.preserve = 1
    write()
    check(
      card.preservesSuperviewLayoutMargins && card.layoutMargins.left == 37
        && card.layoutMargins.right == 30, "parent clearance added or ignored")
    func restored() -> Bool {
      card.directionalLayoutMargins == original && card.preservesSuperviewLayoutMargins == preserve
        && card.insetsLayoutMarginsFromSafeArea == inset
    }
    row = ExactSceneViewMargins()
    write()
    check(restored(), "unset did not restore this view's margins")
    row.mode = 2
    row.right_or_leading = 21
    write()
    resetViewMargins(host, card)
    check(restored(), "reused view retained margins")
    host.snapshot?.margins = nil
  }
}

extension FoldHostProbeMain {
  static func verifyScrollGuides(in parent: UIView) {
    let host = SessionView(frame: parent.bounds)
    let scroll = GeometryScroll(frame: CGRect(x: 4, y: 12, width: 240, height: 120))
    scroll.tag = 94
    host.views[94] = scroll
    parent.addSubview(scroll)
    defer {
      scroll.removeFromSuperview()
      probe_scroll_fields(0)
    }
    func settle() {
      scroll.layoutIfNeeded()
      RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
    }
    scroll.contentInsetAdjustmentBehavior = .never
    scroll.contentInset.top = 13
    scroll.contentSize = CGSize(width: 240, height: 504.5)
    settle()
    probe_scroll_mount(2)
    probe_scroll_fields(6)
    sampleScrollGeometry(host)
    settle()
    let initial = probe_scroll()
    check(initial.frame.height == 120 && initial.content.height == 504.5, "lost manual scroll size")
    check(initial.adjusted.top == 0, "sampled unrequested adjustment")
    let original = scroll.contentSize
    for size in [CGSize(width: 240, height: 505), CGSize(width: 280, height: 505), .zero, original]
    {
      let calls = probe_scroll_calls()
      scroll.contentSize = size
      drainOwnerReports()
      let content = probe_scroll().content
      check(
        content.width == Float(size.width) && content.height == Float(size.height)
          && probe_scroll_calls() == calls + 1, "missed a manual content size change")
    }
    let before = probe_scroll_calls()
    scroll.contentSize.height += 30
    scroll.contentSize = original
    drainOwnerReports()
    check(probe_scroll_calls() == before, "reported an intermediate content size")
    scroll.contentOffset.y = 40
    settle()
    check(probe_scroll_calls() == before, "size-only reader followed offset")
    probe_scroll_fields(127)
    sampleScrollGeometry(host)
    let reported = probe_scroll_calls()
    scroll.contentOffset.y = 80
    settle()
    let moved = probe_scroll()
    check(
      probe_scroll_calls() > reported
        && moved.frame.y == Float(scroll.frameLayoutGuide.layoutFrame.origin.y)
        && moved.adjusted.top == Float(scroll.adjustedContentInset.top),
      "stale scroll frame or adjustment")
    let item = UIView()
    item.translatesAutoresizingMaskIntoConstraints = false
    scroll.addSubview(item)
    let guide = scroll.contentLayoutGuide
    NSLayoutConstraint.activate([
      item.topAnchor.constraint(equalTo: guide.topAnchor),
      item.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
      item.bottomAnchor.constraint(equalTo: guide.bottomAnchor),
      item.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
      item.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor),
      item.heightAnchor.constraint(equalToConstant: 620),
    ])
    parent.layoutIfNeeded()
    settle()
    check(
      guide.layoutFrame.height == 620 && probe_scroll().content.height == 620,
      "missed native content guide change")
    let unchanged = probe_scroll_calls()
    host.snapshot?.header.revision += 1
    sampleScrollGeometry(host)
    check(probe_scroll_calls() == unchanged, "unchanged guides reported on the next scene")
    scroll.adjustedContentInsetDidChange()
    settle()
    check(probe_scroll_calls() == unchanged, "unchanged adjustment reported twice")
    scroll.contentInset.top = 13.5
    scroll.adjustedContentInsetDidChange()
    settle()
    check(probe_scroll().adjusted.top == 13.5, "missed a fractional inset change")
    scroll.adjustedContentInsetDidChange()
    host.snapshot?.header.revision += 1
    host.snapshot?.generation = 3
    probe_scroll_mount(3)
    sampleScrollGeometry(host)
    let mounted = probe_scroll_calls()
    scroll.contentInset.top = 17.5
    scroll.adjustedContentInsetDidChange()
    settle()
    check(
      probe_scroll_calls() == mounted + 1 && probe_scroll().adjusted.top == 17.5,
      "pending adjustment masked the new mount")
    let active = probe_scroll_calls()
    scroll.adjustedContentInsetDidChange()
    host.snapshot?.header.revision += 1
    probe_scroll_fields(0)
    sampleScrollGeometry(host)
    scroll.contentInset.top = 19
    settle()
    check(probe_scroll_calls() == active, "queued adjustment reached a retired reader")
    scroll.contentOffset.y = 110
    settle()
    check(probe_scroll_calls() == active, "retired reader followed scrolling")
    host.snapshot?.header.revision += 1
    probe_scroll_fields(127)
    sampleScrollGeometry(host)
    check(
      probe_scroll().frame.y == 110 && probe_scroll().adjusted.top == 19,
      "returning reader missed current geometry")
    let restored = probe_scroll_calls()
    probe_scroll_fields(0)
    host.snapshot?.header.revision += 1
    sampleScrollGeometry(host)
    probe_scroll_fields(127)
    host.snapshot?.header.revision += 1
    sampleScrollGeometry(host)
    check(probe_scroll_calls() == restored + 1, "lost a fresh reader at an unchanged offset")
    scroll.removeFromSuperview()
    settle()
    check(probe_scroll().frame.height == 0, "kept detached scroll measurement")
    let detached = probe_scroll_calls()
    host.snapshot?.header.revision += 1
    sampleScrollGeometry(host)
    check(probe_scroll_calls() == detached, "detachment reported twice")
    parent.addSubview(scroll)
    settle()
    check(probe_scroll().frame.height == 120, "reattachment lost scroll measurement")

    final class MovingDocument: GeometryScroll {
      let guide = FakeFoldSafeAreaGuide()
      override var contentLayoutGuide: UILayoutGuide { guide }
    }
    let port = MovingDocument(frame: scroll.frame)
    port.tag = 94
    host.views[94] = port
    parent.addSubview(port)
    defer { port.removeFromSuperview() }
    port.guide.overrideFrame = CGRect(x: -3.5, y: 7, width: 200, height: 440)
    for axes: UInt8 in [0, 32, 64, 96] {
      probe_scroll_fields(4 | axes)
      host.snapshot?.header.revision += 1
      sampleScrollGeometry(host)
      let value = probe_scroll().content
      check(
        value.x == (axes & 32 == 0 ? 0 : -3.5) && value.y == (axes & 64 == 0 ? 0 : 7)
          && value.height == 440, "wrong content guide axes")
    }
  }
}

extension FoldHostProbeMain {
  static func foldingIndicators() {
    final class Cover: UIWindow {
      var side: CGFloat = 0
      override var safeAreaInsets: UIEdgeInsets {
        UIEdgeInsets(top: 0, left: 0, bottom: 0, right: side)
      }
    }
    final class List: UIScrollView {
      var side: CGFloat = 0
      var writes = 0
      override var safeAreaInsets: UIEdgeInsets {
        UIEdgeInsets(top: 0, left: 0, bottom: 0, right: side)
      }
      override var verticalScrollIndicatorInsets: UIEdgeInsets { didSet { writes += 1 } }
      override var horizontalScrollIndicatorInsets: UIEdgeInsets { didSet { writes += 1 } }
    }
    let window = Cover(frame: CGRect(x: 0, y: 0, width: 466, height: 678))
    let host = SessionView(frame: window.bounds)
    let page = SceneContent(frame: CGRect(x: 0, y: 0, width: 951, height: 669))
    page.tag = 7
    page.extraRight = 172
    let list = List(frame: page.bounds)
    list.contentSize = CGSize(width: 951, height: 2400)
    window.addSubview(host)
    host.addSubview(page)
    page.addSubview(list)
    host.snapshot?.header.revision = 9
    host.views[11] = list
    host.locateScrollInset(11, under: page)
    host.policy = .init(mode: .never)
    host.terms.overlap.top = 140
    host.terms.overlap.right = Float(page.safeAreaInsets.right)
    func verify(_ right: CGFloat, _ reason: String, left: CGFloat = 0) {
      host.applyReportedInsets()
      check(list.contentInset.right == CGFloat(host.terms.overlap.right), "fold trimmed content")
      let v = list.verticalScrollIndicatorInsets
      let h = list.horizontalScrollIndicatorInsets
      check(v.top == 140 && h.top == 140, "fold trimmed the title")
      check(v.left == left && h.left == left, "wrong clearance on the left")
      let writes = list.writes
      host.applyReportedInsets()
      check(list.writes == writes, "repeated fold sample rewrote the tracks")
      check(v.right == right && h.right == right, "\(reason): \(v.right), \(h.right)")
    }
    verify(0, "stale side moved the indicator")
    check(host.scrollInsets.applied[11]?.indicators.right == 172, "fold trimmed accessibility")
    page.transform = CGAffineTransform(scaleX: 0.45, y: 1)
    verify(172, "a transformed page that fits lost its inset")
    page.transform = .identity
    window.side = 12
    verify(12, "fold lost the cover band")
    list.side = 5
    verify(7, "cover clearance counted the native adjustment twice")
    list.side = 0
    host.policy?.vertical.right = 3
    host.policy?.horizontal.right = 6
    host.applyReportedInsets()
    check(
      list.verticalScrollIndicatorInsets.right == 15
        && list.horizontalScrollIndicatorInsets.right == 18,
      "fold lost the independent track margins")
    host.policy?.automaticIndicators = false
    host.applyReportedInsets()
    check(
      list.verticalScrollIndicatorInsets.right == 3
        && list.horizontalScrollIndicatorInsets.right == 6,
      "fold adjusted fixed track margins")
    host.policy = .init(mode: .never)
    host.terms.overlap.right = 196
    verify(196, "fold trimmed an authored reservation")
    host.terms.overlap.right = 64
    verify(64, "fold replaced a smaller reservation")
    list.frame.size.width = 931
    host.terms.overlap.right = 152
    verify(12, "fold missed a nested port")
    list.frame = page.bounds
    host.terms.overlap.right = 172
    page.extraLeft = 84
    host.terms.overlap.left = 84
    verify(12, "fold changed the opposite edge", left: 84)
    page.frame.origin.x = window.bounds.width - page.bounds.width
    verify(172, "left overhang trimmed the right")
    page.frame = window.bounds
    list.frame = page.bounds
    verify(172, "settled page lost its side", left: 84)
  }

  static func indicatorOnly(_ host: SessionView, _ port: ProbeScroll, _ band: UIEdgeInsets) {
    foldingIndicators()
    let original = port.collectionViewLayout
    let layout = UICollectionViewFlowLayout()
    layout.scrollDirection = .horizontal
    port.collectionViewLayout = layout
    port.layoutIfNeeded()
    host.terms.overlap.right = 12
    let margin = UIEdgeInsets(top: 5, left: 0, bottom: 0, right: 3)
    for paid: Float in [0, 24, Float(band.right)] {
      host.padding.right = paid
      host.applyReportedInsets()
      let edge = port.adjustedContentInset.right
      check(edge == band.right - CGFloat(paid), "missing native side adjustment")
      port.contentOffset.x = 48
      let reader = port.contentOffset
      let writes = port.contentWrites
      for policy: ViewportScrollInsets.Policy? in [
        .init(vertical: margin), .init(automaticIndicators: false, horizontal: margin), nil,
      ] {
        host.policy = policy
        host.applyReportedInsets()
        let credit = host.scrollInsets.applied[11]?.reorder.edges.right ?? 0
        check(credit == CGFloat(paid), "indicator changed padding credit")
        check(
          port.adjustedContentInset.right == edge && port.contentWrites == writes,
          "indicator changed content from \(edge) to \(port.adjustedContentInset.right)")
        check(port.contentOffset == reader, "indicator moved the reader")
        check(
          port.verticalScrollIndicatorInsets == (policy?.vertical ?? .zero)
            && port.horizontalScrollIndicatorInsets == (policy?.horizontal ?? .zero),
          "indicator change did not reach its track")
      }
      host.policy = .init(content: margin)
      host.applyReportedInsets()
      check(port.adjustedContentInset.right == edge + margin.right, "margin replaced native space")
      host.policy = nil
      host.applyReportedInsets()
    }
    port.collectionViewLayout = original
    port.layoutIfNeeded()
    host.padding.right = 0
  }
}
