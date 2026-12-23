import UIKit

// The old container is sometimes reused before UIKit moves the row. Check
// the insertion order even when the pool happens to return a different view.
private final class MaterialSibling: UIView {
  weak var row: UIView?
  weak var destination: UIView?
  var movedInOrder: Bool?
  var detached = false

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window == nil, movedInOrder != nil { detached = true }
  }

  override func didMoveToSuperview() {
    super.didMoveToSuperview()
    if superview != nil, movedInOrder == nil, let row {
      movedInOrder = row.superview === destination
    }
  }
}

final class SceneAdmissionObserver {
  private var deliveryRevision: UInt64?
  private var rotating = false
  private var portraitRequested = false
  private var rotationError: String?
  private var changing = false
  private var changeError: String?
  private var changeStart = 0.0
  private var mountReport: [String: Any]?
  private var headOrder: [String] = []
  private var backTitles: [[String]] = []
  private var firstHeadDepths: [Int] = []
  private var materialViews: [UInt32: UIView] = [:]
  private var materialChanges = 0
  private var groupReads = 0
  private var innerHits = [Bool]()
  private var openedAlert = false
  private var settledScope = false
  private var showingPlain = false
  private var restoringPortrait = false
  private var scrolled = false
  private var reopened = false
  #if VIEWPORT
    private var embedded = false
  #endif
  private weak var presentation: UIViewController?
  #if DEVELOPMENT
    private var scopeReads = 0
    private var scopeRows = 0
    private var scopeVisits = 0
    private var scopePaints = 0
    private var publications = 0
    private var attempts = 0
    private var sharedWalks = [0, 0, 0]
  #endif

  func read(_ observer: FrameObserver, _ controller: ScreenController, _ name: String) -> Bool {
    if name.hasPrefix("delivery-"), let session = controller.sessions.first {
      let press = observer.document(name + ".press")
      if FileManager.default.fileExists(atPath: press.path),
        let button = control("Check Now", in: session)
      {
        try? FileManager.default.removeItem(at: press)
        button.sendActions(for: .touchUpInside)
      }
      if let revision = session.snapshot?.header.revision, revision != deliveryRevision {
        deliveryRevision = revision
        observer.write(name, controller)
      }
      return true
    }
    guard CommandLine.arguments.contains("--scene-admission") else { return false }
    guard let window = controller.view.window else { return true }
    #if VIEWPORT
      if CommandLine.arguments.contains("--refused-embed"), !embedded,
        let current = controller.sessions.first
      {
        embedded = true
        controller.sessions.removeFirst()
        current.dispose()
        current.removeFromSuperview()
        let session = SessionView(frame: current.frame, identity: current.identity)
        controller.sessions.append(session)
        controller.view.addSubview(session)
        session.open("exact3:///missing")
        observer.ticks = 0
        return true
      }
    #endif
    #if DEVELOPMENT && COLOUR_SCOPES
      if controller.sessions.first?.seeded("scheme-window") == true {
        window.overrideUserInterfaceStyle = .dark
        if #available(iOS 17, *) { window.updateTraitsIfNeeded() }
      }
    #endif
    if #available(iOS 26, *), CommandLine.arguments.contains("--glass-group"),
      let session = controller.sessions.first, let button = control("Toggle", in: session)
    {
      let views = session.views
      let open = groupReads % 2 == 1
      guard (views[12] != nil) == open else { return true }
      func effect(_ id: UInt32) -> UIVisualEffectView? {
        views[id]?.subviews.first { $0 is UIVisualEffectView } as? UIVisualEffectView
      }
      func hit(_ view: UIView) -> UIView? {
        let point = CGPoint(x: view.bounds.midX, y: view.bounds.midY)
        return window.hitTest(view.convert(point, to: window), with: nil)
      }
      let spacing: [CGFloat] = [8, 4, 4, 4, 5, 4, 8, 5]
      // Box 7 can be recycled as 12 while row 8 still contains the group.
      if let group = effect(11),
        observer.glassSpacing(group.effect) == spacing[groupReads % spacing.count],
        views[8]?.superview === views[open ? 5 : 7],
        group.contentView.subviews.map(\.tag) == (open ? [12, 13, 16] : [13, 16]),
        let inner = views[14], inner.superview === effect(13)?.contentView, hit(inner) === inner,
        let other = views[16], let target = effect(16)?.contentView.subviews.first as? UIControl,
        hit(other) === target, !target.isAccessibilityElement,
        groupReads == 0 || [8, 11, 13, 14, 16].allSatisfy({ views[$0] === materialViews[$0] })
      {
        if groupReads == 0 { materialViews = views }
        groupReads += 1
        if groupReads <= 16 * spacing.count {
          (open ? button : target).sendActions(for: .touchUpInside)
          return true
        }
      }
      observer.write(name, controller)
      observer.link?.invalidate()
      return true
    }
    if CommandLine.arguments.contains("--material-row"), let session = controller.sessions.first,
      let scroll = session.views[4] as? UIScrollView, let button = control("Toggle", in: session),
      let inner = session.views[15] as? UIControl
    {
      let open = !materialViews.isEmpty && materialChanges == 0
      guard (session.views[12] != nil) == open else { return true }
      let point = CGPoint(x: inner.bounds.midX, y: inner.bounds.midY)
      let hit = window.hitTest(inner.convert(point, to: window), with: nil)
      let glass =
        session.views[14]?.subviews.first { $0 is UIVisualEffectView } as? UIVisualEffectView
      innerHits.append(hit === inner && (glass != nil) == open)
      if materialViews.isEmpty {
        scroll.contentOffset.y = 48
        let sibling = MaterialSibling()
        sibling.tag = 13
        session.views[13]?.removeFromSuperview()
        session.views[11]?.addSubview(sibling)
        session.views[13] = sibling
        sibling.row = session.views[8]
        sibling.destination = session.views[5]
      } else {
        let views = session.views
        let effect = views[11]?.subviews.first { $0 is UIVisualEffectView } as? UIVisualEffectView
        let content = effect?.contentView ?? views[11]
        let valid =
          (effect != nil) == open && (views[7] == nil) == open
          && views[5]?.subviews.map(\.tag) == (open ? [6, 8] : [6, 7])
          && views[8]?.superview === views[open ? 5 : 7] && views[10]?.superview === views[8]
          && views[11]?.superview === views[10]
          && content?.subviews.map(\.tag) == (open ? [12, 13] : [13])
          && [4, 5, 6, 8, 10, 11, 13, 14, 15, 17].allSatisfy({ views[$0] === materialViews[$0] })
          && (views[17] as? UILabel)?.text == "Row" && scroll.contentOffset.y == 48
          && (views[13] as? MaterialSibling)?.movedInOrder == true
        if valid { materialChanges += 1 }
        if !valid || !open {
          observer.write(name, controller)
          observer.link?.invalidate()
          return true
        }
      }
      materialViews = session.views
      button.sendActions(for: .touchUpInside)
      return true
    }
    if CommandLine.arguments.contains("--head-order"), let session = controller.sessions.first {
      let buttons = ["Remove title", "Push detail", "Pop detail", "Clear title"]
      let step = headOrder.count
      if step == 0, let snapshot = session.snapshot {
        firstHeadDepths = snapshot.all.filter { snapshot.node($0)?.kind == SceneKind.head.rawValue }
          .map { id in
            var depth = 0
            var parent = snapshot.parent(id)
            while parent >= 0 {
              depth += 1
              parent = snapshot.parent(parent)
            }
            return depth
          }
      }
      headOrder.append(window.windowScene?.title ?? "")
      #if NAVIGATION
        let stack = session.navigation.values.first?.viewControllers ?? []
        backTitles.append(
          stack.map { page in
            let item = page.navigationItem
            let title = item.backButtonTitle
            guard item.backButtonDisplayMode == (title == nil ? .default : .minimal) else {
              return "incorrect Back display mode"
            }
            return title ?? ""
          })
      #endif
      if step < buttons.count {
        if let button = control(buttons[step], in: session) {
          button.sendActions(for: .touchUpInside)
          observer.ticks = 0
          return true
        }
        headOrder.append("missing \(buttons[step])")
      }
      observer.write(name, controller)
      observer.link?.invalidate()
      observer.link = nil
      return true
    }
    #if COLOUR_SCOPES
      if CommandLine.arguments.contains(where: { ["--scope-mounts", "--scope-whole"].contains($0) }
      ),
        let session = controller.sessions.first
      {
        do { mountReport = try scopeMounts(session) } catch {
          mountReport = ["error": String(describing: error)]
        }
        observer.write(name, controller)
        observer.link?.invalidate()
        observer.link = nil
        return true
      }
    #endif
    #if NAVIGATION
      if CommandLine.arguments.contains("--header-head"), headOrder.count < 2,
        let session = controller.sessions.first
      {
        let projected = session.navigation.values.map(\.isNavigationBarHidden) == [false]
        headOrder.append(projected ? (window.windowScene?.title ?? "") : "bar missing")
        if let button = control("Change inertness", in: session) {
          button.sendActions(for: .touchUpInside)
          observer.ticks = 0
          return true
        }
        headOrder.append("missing inert control")
      }
    #endif
    if CommandLine.arguments.contains("--change-admission"),
      let session = controller.sessions.first
    {
      let dialog =
        argument("--open-admission-dialog")
        ?? (CommandLine.arguments.contains("--with-alert") ? "Open alert" : nil)
      if let dialog, !openedAlert {
        if CommandLine.arguments.contains("--presettle-dialog-scope"), !settledScope {
          settledScope = true
          control("Default control", in: session)?.sendActions(for: .touchUpInside)
          observer.ticks = 0
          return true
        }
        openedAlert = true
        control(dialog, in: session)?.sendActions(for: .touchUpInside)
        observer.ticks = 0
        return true
      }
      if !changing {
        presentation = controller.presentedViewController
        observer.write(name, controller)
        if CommandLine.arguments.contains("--header-head") {
          // Both bar modes have the same winner. Make a skipped refresh observable.
          window.windowScene?.title = "Stale title"
        }
        changing = true
        changeStart = CACurrentMediaTime()
        #if DEVELOPMENT
          session.afterPresentation = { [weak self, weak session] in
            guard let self, let session else { return }
            #if COLOUR_SCOPES
              if session.revisionWork.removeValue(forKey: "scope-attempt") != nil {
                self.attempts += 1
                for index in self.sharedWalks.indices {
                  self.sharedWalks[index] += session.scopeTraversals[index]
                }
              }
            #endif
            if let reads = session.revisionWork.removeValue(forKey: "scope-read") {
              self.scopeReads += reads.count
              self.scopeRows += session.revisionWork["colour-scope"]?.count ?? 0
              self.scopeVisits += session.revisionWork["scope-visit"]?.count ?? 0
              self.scopePaints += session.revisionWork["scope-paint"]?.count ?? 0
              self.publications += 1
            }
          }
          session.revisionWork["scope-read"] = nil
        #endif
        let name = CommandLine.arguments.contains("--colour-only") ? "Recolour" : "Default control"
        if let button = control(name, in: session) {
          button.sendActions(for: .touchUpInside)
        } else {
          changeError = "no UIKit control can change the scoped scheme"
        }
        observer.ticks = 0
      } else {
        observer.write(name + "-changed", controller)
        observer.link?.invalidate()
        observer.link = nil
      }
      return true
    }
    let landscape = window.bounds.width > window.bounds.height
    #if VIEWPORT && IMAGES
      if CommandLine.arguments.contains("--press-before-viewport"), !showingPlain,
        let session = controller.sessions.first
      {
        guard session.acknowledgement == nil else { return true }
        guard let button = control("Show plain", in: session) else { return true }
        showingPlain = true
        controller.additionalSafeAreaInsets.top += 100
        session.safeAreaInsetsDidChange()
        // Post the press before the scheduled sample can reach the image session.
        button.sendActions(for: .touchUpInside)
        observer.ticks = 0
        return true
      }
    #endif
    if CommandLine.arguments.contains("--reopen-viewport"), !reopened,
      let session = controller.sessions.first
    {
      reopened = true
      observer.write(name + "-contained", controller)
      session.open("/covered")
      observer.ticks = 0
      return true
    }
    let rotates = CommandLine.arguments.contains("--rotate-admission")
    if restoringPortrait {
      guard !landscape || rotationError != nil else { return true }
      if !scrolled {
        observer.write(name + "-restored", controller)
        scrolled = true
        let scroll =
          controller.sessions.first?.views.values.first { $0 is UIScrollView } as? UIScrollView
        scroll?.setContentOffset(CGPoint(x: 0, y: 48), animated: false)
        observer.ticks = 0
      } else {
        observer.write(name + "-scrolled", controller)
        observer.link?.invalidate()
        observer.link = nil
      }
      return true
    }
    if rotates, !rotating, landscape, rotationError == nil {
      if !portraitRequested {
        portraitRequested = true
        request(.portrait, window)
      }
      return true
    }
    if rotating && !landscape && rotationError == nil { return true }
    if rotating, landscape, CommandLine.arguments.contains("--safe-area-check"),
      let session = controller.sessions.first
    {
      if !showingPlain {
        observer.write(name + "-landscape", controller)
        guard let button = control("Show plain", in: session) else { return true }
        showingPlain = true
        button.sendActions(for: .touchUpInside)
        observer.ticks = 0
      } else {
        observer.write(name + "-plain", controller)
        restoringPortrait = true
        request(.portrait, window)
        observer.ticks = 0
      }
      return true
    }
    observer.write(rotating ? name + "-landscape" : name, controller)
    if !rotating && rotates && !landscape {
      rotating = true
      observer.ticks = 0
      request(.landscapeRight, window)
    } else {
      observer.link?.invalidate()
      observer.link = nil
    }
    return true
  }

  private func control(_ name: String, in session: SessionView) -> UIButton? {
    session.views.values.compactMap { $0 as? UIButton }.first { $0.accessibilityLabel == name }
  }

  private func request(_ mask: UIInterfaceOrientationMask, _ window: UIWindow) {
    window.windowScene?.requestGeometryUpdate(.iOS(interfaceOrientations: mask)) {
      [weak self] error in
      self?.rotationError = error.localizedDescription
    }
  }

  func observation(_ controller: ScreenController) -> [String: Any] {
    guard let session = controller.sessions.first, let window = controller.view.window else {
      return [:]
    }
    var row: [String: Any] = [
      "admission": session.admissionObservation(window), "rotationError": rotationError as Any,
    ]
    if CommandLine.arguments.contains("--glass-group") {
      row["groupChanges"] = groupReads - 1
    } else if !materialViews.isEmpty {
      row["materialChanges"] = materialChanges
      row["innerHits"] = innerHits
      row["detached"] = (session.views[13] as? MaterialSibling)?.detached
    }
    if CommandLine.arguments.contains("--safe-area-check"),
      let scroll = session.views.values.first(where: { $0 is UIScrollView }) as? UIScrollView,
      let marker = session.views.first(where: { $0.value.accessibilityLabel == "Scroll content" })?
        .key
    {
      row["sideTravel"] = scroll.contentSize.width > scroll.bounds.width
      row["scrollGeometry"] = session.scrollGeometry(scroll, marker: marker, in: window)
      row["dark"] = window.traitCollection.userInterfaceStyle == .dark
      #if DEVELOPMENT
        row["insetWrites"] = session.operationWork["scroll-inset-writes", default: 0]
      #endif
    }
    #if VIEWPORT
      row["viewportFrames"] = session.viewportFrames
    #endif
    if CommandLine.arguments.contains("--inset-colours") {
      row["insetColours"] = ["Role border", "Literal border"].map { name in
        session.views.first { $0.value.accessibilityLabel == name }.map { id, view in
          guard let paint = session.layers[id] else { return [] }
          let inks =
            paint.borderColor.map { [$0] } ?? paint.sublayers?.compactMap { layer in
              (layer as? CAShapeLayer)?.fillColor ?? layer.backgroundColor
            } ?? []
          return inks.map { rgba(UIColor(cgColor: $0), on: view) }
        } ?? []
      }
    }
    func fixture(_ name: String) throws -> Revision? {
      let directory = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      let bytes = try Data(contentsOf: directory.appendingPathComponent(name + ".json"))
      let raw = bytes.withUnsafeBytes {
        exact_revision_fixture($0.bindMemory(to: UInt8.self).baseAddress, $0.count)
      }
      guard let raw else { return nil }
      return Revision(raw)
    }
    if CommandLine.arguments.contains("--move-row") {
      let list = SessionView(frame: session.bounds, holding: Snapshot())
      session.addSubview(list)
      defer { list.removeFromSuperview() }
      do {
        guard let whole = try fixture("list"), let delta = try fixture("move") else {
          throw NSError(domain: "cannot decode row move", code: 1)
        }
        try list.apply(whole)
        let old = list.views
        try list.apply(delta)
        row["rowMove"] =
          [
            "reused": old[3] != nil && list.views[9] === old[3],
            "retained": [1, 2, 4, 6, 7, 8].allSatisfy {
              old[$0] != nil && list.views[$0] === old[$0]
            },
            "scroll": list.views[1]?.subviews.filter { $0.tag > 0 }.map(\.tag) ?? [],
            "nested": list.views[6]?.superview === list.views[4]
              && list.views[7]?.superview === list.views[6] && list.views[5] == nil,
            "control": list.views[7]?.subviews.map(\.tag) ?? [],
          ] as [String: Any]
      } catch { row["rowMove"] = String(describing: error) }
    }
    if CommandLine.arguments.contains("--literal-colour-fixture") {
      row["fixtureAccepted"] = ["literal", "role"].map { name in
        do { return try fixture(name) == nil ? "refused" : "accepted" } catch { return "missing" }
      }
    }
    #if IMAGES
      if CommandLine.arguments.contains("--image-corner"),
        let image = session.views.values.compactMap({ $0 as? SceneImageView }).first,
        image.isUserInteractionEnabled, image.bounds.width > 1, image.bounds.height > 1
      {
        let point = image.convert(CGPoint(x: 1, y: 1), to: window)
        let hit = window.hitTest(point, with: nil)
        row["imageCornerHit"] = hit === image ? "image" : hit?.accessibilityLabel ?? ""
      }
    #endif
    if openedAlert, let alert = controller.presentedViewController as? UIAlertController {
      row["alert"] = ["title": alert.title ?? "", "actions": alert.actions.map { $0.title ?? "" }]
    }
    if argument("--open-admission-dialog") != nil, let shown = controller.presentedViewController {
      let view = shown.view!
      row["dialogAppearance"] = [
        "scheme": view.traitCollection.userInterfaceStyle.rawValue,
        "tint": rgba(view.tintColor, on: view),
      ]
      row["samePresentation"] = shown === presentation
    }
    row["scopeMounts"] = mountReport
    if !headOrder.isEmpty {
      row["headOrder"] = headOrder
      row["backTitles"] = backTitles
      row["firstHeadDepths"] = firstHeadDepths
    }
    if CommandLine.arguments.contains("--header-head"), let snapshot = session.snapshot {
      row["coveredHeads"] =
        snapshot.all.filter {
          snapshot.node($0)?.kind == SceneKind.head.rawValue && snapshot.inert($0)
        }.count
      #if NAVIGATION
        row["navigationBarsHidden"] = session.navigation.values.map(\.isNavigationBarHidden)
      #endif
    }
    if CommandLine.arguments.contains("--native-without-admissions") {
      row["sceneSchema"] = session.snapshot?.header.schema
      #if DEVELOPMENT
        row["colourScopeReads"] = session.revisionWork["scope-read"]?.count ?? 0
      #endif
    }
    #if IMAGES
      if CommandLine.arguments.contains("--symbol-foreground") {
        row["symbolForeground"] = symbolForeground(in: session)
      }
    #endif
    if changing {
      row["changeError"] = changeError
      row["changeMilliseconds"] = (CACurrentMediaTime() - changeStart) * 1000
      #if DEVELOPMENT
        row["work"] = [
          "attempts": attempts, "publications": publications,
          "scopeReads": scopeReads, "scopeRows": scopeRows, "scopeVisits": scopeVisits,
          "scopePaints": scopePaints,
          "readingOrder": sharedWalks[0], "allOrder": sharedWalks[1],
          "oldRootFilter": sharedWalks[2],
        ]
      #endif
    }
    return row
  }
}

#if IMAGES
  private func symbolForeground(in host: SessionView) -> [String: Any] {
    guard
      let view = host.views.values.first(where: { $0.accessibilityLabel == "Scoped symbol" })
        as? UIImageView,
      let image = view.image
    else { return [:] }
    let width = Int(view.bounds.width * 3)
    let height = Int(view.bounds.height * 3)
    var rgba = [UInt8](repeating: 0, count: width * height * 4)
    guard width > 0, height > 0 else { return [:] }
    let sampled = rgba.withUnsafeMutableBytes { buffer in
      guard
        let context = CGContext(
          data: buffer.baseAddress, width: width, height: height,
          bitsPerComponent: 8, bytesPerRow: width * 4,
          space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      else { return false }
      context.scaleBy(x: 3, y: 3)
      view.layer.render(in: context)
      return true
    }
    guard sampled else { return [:] }
    let pixels = stride(from: 0, to: rgba.count, by: 4)
    let index = pixels.max(by: { rgba[$0 + 3] < rgba[$1 + 3] })!
    return ["installed": image.isSymbolImage, "rgba": Array(rgba[index..<index + 4])]
  }
#endif

#if COLOUR_SCOPES
  private func scopeMounts(_ host: SessionView) throws -> [String: Any] {
    struct Shape {
      var paintParent: UInt32?
      var keepsDarkScope = true
      var paintGeneration: UInt32 = 1
      var button = false
      var overrides = false
      var rootScopes = true
    }
    let schema = host.snapshot!.header
    let light: UInt32 = 1
    let dark: UInt32 = 2
    let painted: UInt32 = 3
    let direct: UInt32 = 4
    func scope(_ id: UInt32, _ scheme: SceneScopeScheme, accent: UInt32 = 0) -> [String: UInt32] {
      [
        "node": id, "scheme": scheme.rawValue,
        "accent": accent == 0 ? 0 : SceneScopeAccent.rgba.rawValue,
        "light": accent, "dark": accent,
      ]
    }
    func revision(_ shape: Shape, after old: Shape? = nil, wholeAt: Int = 1) throws -> Revision {
      let roots = shape.keepsDarkScope ? [light, dark] : [light]
      var children = roots
      func node(_ id: UInt32, _ members: [UInt32], _ generation: UInt32 = 1) -> [String: UInt32] {
        let button = id == painted && shape.button
        let row = [
          "node": id, "generation": generation,
          "kind": button ? SceneKind.button.rawValue : SceneKind.box.rawValue,
          "flags": button ? SceneFlag.pressable : 0, "x": 0, "y": 0, "width": 24, "height": 24,
          "children_offset": UInt32(children.count), "children_count": UInt32(members.count),
        ]
        children += members
        return row
      }
      let moved = old?.paintParent != shape.paintParent
      let replaced = old.map { $0.paintGeneration != shape.paintGeneration } ?? false
      var rows: [[String: UInt32]] = []
      for id in roots
      where old == nil || (moved && (old?.paintParent == id || shape.paintParent == id)) {
        let kids: [UInt32] =
          shape.paintParent == id ? (shape.button ? [painted] : [painted, direct]) : []
        rows.append(node(id, kids))
      }
      if shape.paintParent != nil && (old == nil || moved || replaced) {
        rows.append(node(painted, [], shape.paintGeneration))
        if !shape.button { rows.append(node(direct, [], shape.paintGeneration)) }
      }
      // Keep node 3 bordered so it exercises ScopedPaintLayer mounts and the mount seed,
      // while node 4 is borderless so it exercises direct UIView.backgroundColor mounts.
      let paint: [String: UInt32] = [
        "node": painted, "background_light": 0x1122_33ff, "background_dark": 0xddee_ffff,
        "top": shape.button ? 0 : 1, "right": shape.button ? 0 : 1,
        "bottom": shape.button ? 0 : 1, "left": shape.button ? 0 : 1,
        "top_light": 0x1122_33ff, "top_dark": 0xddee_ffff,
        "right_light": 0x1122_33ff, "right_dark": 0xddee_ffff,
        "bottom_light": 0x1122_33ff, "bottom_dark": 0xddee_ffff,
        "left_light": 0x1122_33ff, "left_dark": 0xddee_ffff,
        "top_left_x": 0, "top_left_y": 0, "top_right_x": 0, "top_right_y": 0,
        "bottom_left_x": 0, "bottom_left_y": 0, "bottom_right_x": 0, "bottom_right_y": 0,
      ]
      let directPaint: [String: UInt32] = [
        "node": direct, "background_light": 0x1122_33ff, "background_dark": 0xddee_ffff,
        "top": 0, "right": 0, "bottom": 0, "left": 0,
        "top_light": 0, "top_dark": 0, "right_light": 0, "right_dark": 0,
        "bottom_light": 0, "bottom_dark": 0, "left_light": 0, "left_dark": 0,
        "top_left_x": 0, "top_left_y": 0, "top_right_x": 0, "top_right_y": 0,
        "bottom_left_x": 0, "bottom_left_y": 0, "bottom_right_x": 0, "bottom_right_y": 0,
      ]
      var removals = [
        old?.keepsDarkScope == true && !shape.keepsDarkScope ? (dark, UInt32(1)) : nil,
        replaced ? (painted, old!.paintGeneration) : nil,
        replaced && !shape.button ? (direct, old!.paintGeneration) : nil,
      ].compactMap { $0 }.map { id, generation in
        ["key": UInt64(generation) << 32 | UInt64(id), "table": UInt64(SceneTable.node.rawValue)]
      }
      if old?.overrides == true && !shape.overrides {
        removals.append(["key": UInt64(painted), "table": UInt64(SceneTable.colourscope.rawValue)])
      }
      let empty = [
        "texts", "labels", "roles", "fonts", "slops", "entries", "sites", "stacking",
        "colours", "clips", "headings", "typography", "fields", "dialogs", "dialogparts",
        "invocations", "effects", "snapports", "snapareas", "hrefs", "gestures", "chrome",
        "viewports", "covered", "titles", "utf8",
      ]
      var fixture = Dictionary(uniqueKeysWithValues: empty.map { ($0, [] as Any) })
      fixture["header"] =
        [
          "session": 91, "generation": 1, "schema": schema.schema, "tables": schema.tables,
          "base": old == nil ? 0 : 1, "revision": old == nil ? wholeAt : 2,
          "whole": old == nil ? 1 : 0, "roots": roots.count,
        ] as [String: Any]
      fixture["nodes"] = rows
      fixture["children"] = children
      var scopes =
        old == nil && shape.rootScopes ? roots.map { scope($0, $0 == dark ? .dark : .light) } : []
      if shape.overrides { scopes.append(scope(painted, .dark, accent: 0xaa22_11ff)) }
      fixture["scopes"] = scopes
      fixture["paints"] =
        shape.paintParent != nil && (old?.paintParent == nil || replaced)
        ? (shape.button ? [paint] : [paint, directPaint]) : []
      fixture["removals"] = removals
      let data = try JSONSerialization.data(withJSONObject: fixture)
      guard
        let raw = data.withUnsafeBytes({ bytes in
          exact_revision_fixture(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
        })
      else { throw NSError(domain: "could not decode scope mount fixture", code: 1) }
      return Revision(raw)
    }
    func mounted() -> SessionView {
      let branch = SessionView(
        frame: CGRect(x: 0, y: 0, width: 32, height: 32), holding: Snapshot())
      host.addSubview(branch)
      #if DEVELOPMENT
        branch.seedOverride = host.seed
      #endif
      return branch
    }
    if CommandLine.arguments.contains("--scope-whole") {
      func face(_ view: UIView) -> [String: Any] {
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        let tint = view.tintColor.resolvedColor(with: view.traitCollection)
        let rgba =
          tint.getRed(&r, green: &g, blue: &b, alpha: &a)
          ? [r, g, b, a].map { Int(($0 * 255).rounded()) } : []
        return ["scheme": view.traitCollection.userInterfaceStyle.rawValue, "tint": rgba]
      }
      let start = Shape(paintParent: light, button: true, overrides: true)
      let end = Shape(paintParent: light, button: true)
      let live = mounted()
      let cold = mounted()
      defer {
        live.removeFromSuperview()
        cold.removeFromSuperview()
      }
      try live.apply(revision(start))
      guard let button = live.views[painted] as? UIButton else { return [:] }
      let before = face(button)
      var refusal = ""
      do { try live.apply(revision(end)) } catch { refusal = String(describing: error) }
      let refused = face(button)
      try live.apply(revision(end, wholeAt: 2))
      try cold.apply(revision(end))

      func work(_ branch: SessionView) -> [Int] {
        #if DEVELOPMENT
          return ["scope-attempt", "scope-read", "scope-visit"].map {
            branch.revisionWork[$0]?.count ?? 0
          }
        #else
          return []
        #endif
      }
      let only = Shape(paintParent: light, button: true, overrides: true, rootScopes: false)
      let none = Shape(paintParent: light, button: true, rootScopes: false)
      let last = mounted()
      let plain = mounted()
      defer {
        last.removeFromSuperview()
        plain.removeFromSuperview()
      }
      try last.apply(revision(only))
      let lastButton = last.views[painted]!
      let lastBefore = face(lastButton)
      try last.apply(revision(none, after: only))
      let lastAfter = face(lastButton)
      let removalWork = work(last)
      try last.apply(revision(none, wholeAt: 3))
      try plain.apply(revision(none))
      return [
        "before": before, "refused": refused, "refusal": refusal,
        "after": face(button), "cold": face(cold.views[painted]!),
        "retained": live.views[painted] === button,
        "last": [
          "before": lastBefore, "after": lastAfter, "next": face(lastButton),
          "cold": face(plain.views[painted]!), "retained": last.views[painted] === lastButton,
          "removalWork": removalWork, "nextWork": work(last), "coldWork": work(plain),
        ],
      ]
    }
    func colour(_ shape: Shape, after old: Shape?) throws -> ([Int], [Int]) {
      let branch = mounted()
      defer { branch.removeFromSuperview() }
      if let old { try branch.apply(revision(old)) }
      try branch.apply(revision(shape, after: old))
      let layerRgb =
        branch.layers[painted]?.backgroundColor?.components?.map { Int(($0 * 255).rounded()) } ?? []
      let directRgb =
        branch.layers[direct] == nil
        ? (branch.views[direct]?.layer.backgroundColor?.components?.map {
          Int(($0 * 255).rounded())
        } ?? []) : []
      return (layerRgb, directRgb)
    }
    var results: [String: Any] = [:]
    for (name, old, new) in [
      ("enters-dark", Shape(paintParent: nil), Shape(paintParent: dark)),
      ("moves-to-light", Shape(paintParent: dark), Shape(paintParent: light)),
      ("outlives-dark", Shape(paintParent: dark), Shape(paintParent: light, keepsDarkScope: false)),
      ("new-generation", Shape(paintParent: dark), Shape(paintParent: dark, paintGeneration: 2)),
    ] {
      let (live, directLive) = try colour(new, after: old)
      let (cold, directCold) = try colour(new, after: nil)
      results[name] = [
        "live": live, "cold": cold, "directLive": directLive, "directCold": directCold,
      ]
    }
    return results
  }
#endif

#if VIEWPORT
  private final class ViewportFrameRecorder {
    var frames: [[String: Any]] = []
  }
#endif

extension SessionView {
  #if VIEWPORT
    var viewportFrames: [[String: Any]] {
      get { acceptanceSuite(ViewportFrameRecorder.self)?.frames ?? [] }
      set {
        if let recorder = acceptanceSuite(ViewportFrameRecorder.self) {
          recorder.frames = newValue
        } else {
          let recorder = ViewportFrameRecorder()
          recorder.frames = newValue
          acceptanceSuites.append(recorder)
        }
      }
    }

    func captureViewportFrame(_ revision: UInt64) {
      guard CommandLine.arguments.contains("--viewport-frames"), let window else { return }
      var row = safeAreaGeometry(window)
      row["revision"] = revision
      viewportFrames.append(row)
    }
  #endif

  func admissionObservation(_ window: UIWindow) -> [String: Any] {
    func nodes(_ objects: [Any]?) -> [[String: Any]] {
      (objects ?? []).compactMap {
        guard let object = $0 as? NSObject else { return nil }
        return [
          "name": object.accessibilityLabel ?? "", "element": object.isAccessibilityElement,
          "type": object.accessibilityContainerType.rawValue,
          "children": nodes(object.accessibilityElements),
        ]
      }
    }
    let byName: [String: UIView] = views.values.reduce(into: [:]) { names, view in
      guard let name = view.accessibilityLabel, !name.isEmpty else { return }
      if names[name] == nil || view is UIButton { names[name] = view }
    }
    let ids = snapshot?.all.filter { snapshot?.node($0)?.kind == SceneKind.head.rawValue } ?? []
    let labels = ["Dark ink", "Light ink"]
    var access = accessibilityElements
    #if ALERTS && ACCESSIBILITY
      if CommandLine.arguments.contains("--with-alert") { access = accessibleTree(nil) }
    #endif
    let system = UIButton(type: .system)
    system.isHidden = true
    window.addSubview(system)
    defer { system.removeFromSuperview() }
    func backing(_ name: String) -> [Int] {
      #if APPEARANCE
        byName[name].flatMap { view in
          (layers[UInt32(clamping: view.tag)] ?? view.layer).backgroundColor.map {
            rgba(UIColor(cgColor: $0), on: view)
          }
        } ?? []
      #else
        []
      #endif
    }
    let appearance: [String: Any] = [
      "backing": backing("Normal backing"),
      "sceneRefusal": snapshot.map { scene in stringBytes { exact_snapshot_error(scene.raw, $0) } }
        ?? "",
      "title": window.windowScene?.title ?? "",
      "heads": ids.map {
        ["view": views[$0] != nil, "frame": rect(snapshot?.node($0)?.frame ?? .zero)]
      },
      "access": nodes(access),
      "landmark": UIAccessibilityContainerType.landmark.rawValue,
      "tints": byName.compactMapValues { ($0 is UIButton) ? rgba($0.tintColor, on: $0) : nil },
      "symbolTint": (byName["Scoped symbol"] as? UIImageView).map { rgba($0.tintColor, on: $0) }
        ?? [],
      "symbolBacking": backing("Scoped symbol"),
      "system": rgba(system.tintColor, on: byName["Default control"] ?? system),
      "windowStyle": window.traitCollection.userInterfaceStyle.rawValue,
      "styles": byName.mapValues { $0.traitCollection.userInterfaceStyle.rawValue },
      "ink": Dictionary(
        uniqueKeysWithValues: labels.compactMap { name in
          (byName[name] as? UILabel).map { (name, rgba($0.textColor, on: $0)) }
        }),
    ]
    return appearance.merging(safeAreaGeometry(window)) { kept, _ in kept }
  }
}

private func rgba(_ color: UIColor?, on view: UIView) -> [Int] {
  var r: CGFloat = 0
  var g: CGFloat = 0
  var b: CGFloat = 0
  var a: CGFloat = 0
  guard
    color?.resolvedColor(with: view.traitCollection).getRed(&r, green: &g, blue: &b, alpha: &a)
      == true
  else { return [] }
  return [r, g, b, a].map { Int(($0 * 255).rounded()) }
}
