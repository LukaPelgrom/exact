import UIKit

extension NavigationChecks {
    private func routeLabel(_ text: String, in controller: UIViewController, on host: SessionView) -> UILabel? {
        guard let view = controller.viewIfLoaded else { return nil }
        return host.views.values.compactMap { $0 as? UILabel }.first {
            $0.text == text && $0.isDescendant(of: view)
        }
    }

    func captureFirstLateScrollFrame() {
        captureRetainedScrollFrame()
        guard firstLateScrollFrame == nil, argument("--late-navigation-scroll") != nil,
              let host, let snapshot = host.snapshot else { return }
        host.window?.layoutIfNeeded()
        let controller = host.navigation.values.first {
            $0.viewIfLoaded?.window != nil && $0.viewIfLoaded?.isHidden == false
        }?.topViewController
        let loading = "Loading document"
#if DEVELOPMENT
        if let controller, host.seeded("late-scroll-covered-first-frame"),
           let label = routeLabel(loading, in: controller, on: host), let parent = label.superview {
            let cover = UIView(frame: label.convert(label.bounds, to: parent))
            cover.backgroundColor = .black
            parent.insertSubview(cover, aboveSubview: label)
            DispatchQueue.main.async { cover.removeFromSuperview() }
        }
#endif
        let label = controller.flatMap { routeLabel(loading, in: $0, on: host) }
        let children = controller.map { snapshot.children(UInt32($0.view.tag)).count }
        firstLateScrollFrame = (snapshot.header.revision, label != nil,
                                label.flatMap { visibleCentre($0) } != nil, children)
    }

    private func checkFirstLateScrollFrame() {
        check(firstLateScrollFrame?.revision == 1 && firstLateScrollFrame?.loadingVisible == true,
              "first presented revision shows the loading label in its route")
    }

    func emptyFirstScroll(_ host: SessionView) {
        if stage == 0 {
            checkFirstLateScrollFrame()
            check(firstLateScrollFrame?.routeChildren == 0, "the first published route has no children")
            let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            do {
                try Data().write(to: documents.appendingPathComponent("empty-route-presented"), options: .atomic)
            } catch {
                check(false, "record the empty route frame: \(error)")
                finish()
                return
            }
            stage = 1
            replyDeadline = CACurrentMediaTime() + 6
        } else if let controller = host.navigation.values.first?.topViewController,
                  visible("Loading document", in: controller, on: host),
                  let revision = host.snapshot?.header.revision {
            geometry.append(["populatedRevision": revision])
            check(revision > (firstLateScrollFrame?.revision ?? revision),
                  "the loading label is visible in a later publication")
            finish()
            return
        } else if CACurrentMediaTime() >= replyDeadline {
            check(false, "the reply did not publish the loading label")
            finish()
            return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
    }

    private func visible(_ text: String, in controller: UIViewController, on host: SessionView) -> Bool {
        routeLabel(text, in: controller, on: host).flatMap { visibleCentre($0) } != nil
    }

    func lateScroll(_ host: SessionView) {
        let visibleNav = host.navigation.values.filter { $0.viewIfLoaded?.window != nil }
        guard let nav = visibleNav.first(where: { $0.viewIfLoaded?.isHidden == false }),
              let controller = nav.topViewController, let window = host.window else {
            check(false, "no visible navigation controller")
            finish()
            return
        }
        window.layoutIfNeeded()
        if [1, 6, 9].contains(stage), !visible("Document ready", in: controller, on: host), CACurrentMediaTime() < replyDeadline {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
            return
        }
        let followed = controller.contentScrollView(for: .top)
        let target = host.chrome(UInt32(controller.view.tag))?.scroll
        let body = host.views.values.compactMap { $0 as? UIScrollView }.first {
            $0.accessibilityLabel == "Document body" && $0.window === window
        }
        let height = nav.navigationBar.bounds.height
#if DEVELOPMENT
        let eagerTab = stage == 0 && host.seeded("late-scroll-eager-tab")
        if eagerTab { host.controllers[UInt64.max] = UIViewController() }
        defer { if eagerTab { host.controllers.removeValue(forKey: UInt64.max) } }
#endif
        geometry.append(["url": url(), "stack": nav.viewControllers.count,
                         "controllers": host.controllers.count,
                         "inactiveEntries": host.snapshot?.entries.filter { $0.presented_stack == 0 }
                            .map { ["visit": $0.visit, "node": UInt64($0.node)] } ?? [],
                         "height": height, "follows": followed != nil,
                         "revision": host.snapshot?.header.revision ?? 0,
                         "milliseconds": (CACurrentMediaTime() - start) * 1_000])
        switch stage {
        case 0, 3, 5, 8:
            let path = stage == 5 ? "/detail" : stage == 8 ? "/other" : "/"
            check(url() == path, "loading route \(path)")
            check(visible("Loading document", in: controller, on: host), "loading text is visible in its route")
            check(target == 0 && followed == nil, "loading controller follows no scroll view")
            if stage == 0 {
                checkFirstLateScrollFrame()
                host.withZeroScrollView(in: controller) {
                    host.applyNavigationChrome(changed: true, coverage: [])
                    check(controller.contentScrollView(for: .top) == nil,
                          "an absent scroll target ignores a view at node zero")
                }
                host.applyNavigationChrome(changed: true, coverage: [])
                originalEntry = controller
                check(host.navigation.count == 1, "unvisited tab has no navigation stack")
                check(host.controllers.count == 1 && host.controllers.values.first === controller,
                      "unvisited tab has no page controller")
            }
            if stage == 3 {
                check(controller === originalEntry, "reload keeps the same entry controller")
                check(retiredScroll == nil, "unmounted scroll view was released")
            }
            if stage == 5 {
                check(nav.viewControllers.count == 2, "loading detail was pushed")
            }
            if stage == 8 {
                let selected = host.snapshot?.entries.first { $0.node == UInt32(controller.view.tag) }
                let created = selected.map {
                    visitsBeforeSelectingOther?.contains($0.visit) == false
                        && host.controllers[$0.visit] === controller
                }
                check(created == true, "first tab selection creates the displayed page controller")
            }
            let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            do {
                try Data().write(to: documents.appendingPathComponent("late-scroll-\(stage)"), options: .atomic)
            } catch {
                check(false, "publish loading checkpoint: \(error)")
                finish()
                return
            }
            replyDeadline = CACurrentMediaTime() + 6
        case 1, 6, 9:
            check(visible("Document ready", in: controller, on: host), "loaded text is visible in its route")
            check(body != nil && followed === body, "follows mounted document scroller")
            check(body.map { UInt32($0.tag) } == target && target != nil, "scene names the mounted scroll view")
            if stage == 1 {
                check(controller === originalEntry, "resource settlement keeps the same entry controller")
                retiredScroll = body
                expandedBarHeight = height
                if let body {
                    body.setContentOffset(CGPoint(x: 0, y: 250), animated: false)
                }
            }
            if stage == 9 { finish(); return }
        case 2:
            check(height < expandedBarHeight, "scrolling collapses the large title (\(height), \(expandedBarHeight))")
            press("Reload")
        case 4:
            press("Open detail")
        case 7:
            check(host.controllers.count == 2 && host.controllers.values.contains { $0 === originalEntry }
                    && host.controllers.values.contains { $0 === controller },
                  "only visited page controllers exist before selecting the other tab")
            visitsBeforeSelectingOther = Set(host.controllers.keys)
            press("Other")
        default:
            finish()
            return
        }
        stage += 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { self.next() }
    }
}

extension NavigationChecks {
    func captureRetainedScrollFrame() {
        guard let expected = reselectScroll, let host, let controller = originalEntry,
              host.navigation.values.contains(where: { $0.topViewController === controller }) else {
            return
        }
        reselectScroll = nil
        let target = host.chrome(UInt32(controller.view.tag))?.scroll ?? 0
        let followed = controller.contentScrollView(for: .top)
        let current = target != 0 && host.views[target] === followed && followed != nil
        geometry.append(["phase": "first frame", "target": target, "follows": followed != nil])
        check(expected ? current : target == 0 && followed == nil,
              "reselected tab's first frame follows the current scroller")
    }

    func retainedScroll(_ host: SessionView) {
        func retainedBinding() -> (UInt32, Bool)? {
            guard let controller = originalEntry, host.controllers.values.contains(where: { $0 === controller }),
                  let target = host.chrome(UInt32(controller.view.tag))?.scroll else { return nil }
            return (target, controller.contentScrollView(for: .top) != nil)
        }
        switch stage {
        case 0:
            press("Other")
        case 1:
            originalEntry = host.navigation.values.first?.topViewController
            let binding = retainedBinding()
            check(url() == "/other" && binding?.0 != 0 && binding?.1 == true,
                  "first selection attaches the mounted scroller")
            press("Home")
        case 2, 5:
            check(url() == "/", "the other tab is off screen")
            press("Toggle body")
        case 3, 6:
            let mounted = stage == 6
            guard let (target, follows) = retainedBinding() else {
                check(false, "the unselected tab keeps its page controller")
                finish()
                return
            }
            geometry.append(["phase": "off screen", "target": target, "follows": follows])
            check((target != 0) == mounted, "off-screen scene holds the current scroll target")
#if DEVELOPMENT
            if mounted && host.seeded("retained-scroll-reselection") { host.seedOverride = "chrome-scroll" }
#endif
            reselectScroll = mounted
            press("Other")
        case 4, 7:
            check(url() == "/other" && reselectScroll == nil, "the reselection first frame was observed")
            if stage == 7 { finish(); return }
            press("Home")
        default:
            finish()
            return
        }
        stage += 1
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { self.next() }
    }
}

extension SessionView {
  func listAndHeading(_ text: String, in page: UIView) -> (UIScrollView, UILabel)? {
    guard
      let list = views.values.compactMap({ $0 as? UIScrollView }).first(where: {
        $0.isDescendant(of: page)
      }),
      let heading = views.values.compactMap({ $0 as? UILabel }).first(where: {
        $0.text == text && $0.isDescendant(of: list)
      })
    else { return nil }
    return (list, heading)
  }

  func withZeroScrollView(in controller: UIViewController, check: () -> Void) {
    let scroll = UIScrollView()
    let previous = views.updateValue(scroll, forKey: 0)
    controller.view.addSubview(scroll)
    defer {
      views[0] = previous
      scroll.removeFromSuperview()
    }
    check()
  }
}

// The link retains this probe from before the press until the first settled frame.
final class PanelPush {
  private let checks: NavigationChecks
  private let deadline = CACurrentMediaTime() + 7
  private var frames: [(list: CGFloat, card: CGFloat, heading: CGFloat)] = []

  init(_ checks: NavigationChecks) {
    self.checks = checks
  }

  func start() {
    let link = CADisplayLink(target: self, selector: #selector(sample(_:)))
    link.add(to: .main, forMode: .common)
  }

  @objc private func sample(_ link: CADisplayLink) {
    func finish(_ error: String? = nil) {
      link.invalidate()
      if let error { checks.check(false, error) }
      checks.finish()
    }
    guard link.timestamp < deadline else { return finish("panel push did not settle") }
    if checks.stage == 1 {
      checks.stage = 2
      checks.press("Show amount")
      return
    }
    guard let host = checks.host, let nav = host.navigation.values.first,
      let page = nav.topViewController, let view = page.viewIfLoaded, let window = view.window,
      nav.viewControllers.count == 3, view.layer.presentation() != nil
    else {
      if !frames.isEmpty { finish("panel disappeared during push") }
      return
    }
    guard let snapshot = host.snapshot,
      let (list, heading) = host.listAndHeading("Amount", in: view),
      let section = UInt32(exactly: snapshot.parent(snapshot.parent(heading.tag))),
      let id = snapshot.children(section).last,
      let card = host.views[id]?.layer ?? host.layers[id]
    else { return finish("missing panel list, card or heading") }
    guard let port = list.layer.presentation(), let box = card.presentation(),
      let title = heading.layer.presentation(), let screen = window.layer.presentation()
    else { return finish("missing panel presentation") }

    func inset(_ layer: CALayer, in port: CALayer) -> CGFloat {
      layer.convert(layer.bounds, to: port).minX - port.bounds.minX
    }
    let x = inset(port, in: screen)
    frames.append((x, inset(box, in: port), inset(title, in: port)))
    guard nav.transitionCoordinator == nil, host.acknowledgement == nil, !host.barsMoving()
    else { return }

    let cardX = inset(card, in: list.layer)
    let headingX = inset(heading.layer, in: list.layer)
    checks.geometry.append([
      "respectsMinimum": page.viewRespectsSystemMinimumLayoutMargins,
      "minimum": page.systemMinimumLayoutMargins.leading, "window": screen.bounds.width,
      "card": cardX, "heading": headingX,
      "frames": frames.map { [$0.list, $0.card, $0.heading] },
    ])
    checks.check(
      (frames.first?.list ?? 0) > screen.bounds.midX && abs(x - 16) <= 0.5
        && frames.contains { $0.list < screen.bounds.width && $0.list > x + 1 },
      "expected to see the panel slide in and settle at its list margin")
    for (index, frame) in frames.enumerated() {
      checks.check(abs(frame.card - cardX) <= 0.5, "card moved at frame \(index)")
      checks.check(abs(frame.heading - headingX) <= 0.5, "heading moved at frame \(index)")
    }
    finish()
  }
}

extension NavigationChecks {
  func checkHeadingMotion(
    _ nav: UINavigationController, _ header: UIView, _ row: UIView, _ scroll: UIScrollView,
    _ window: UIWindow, _ bar: CGFloat, advance: @escaping () -> Void
  ) {
    geometry[stage]["height"] = scroll.bounds.height
    if stage == 9 {
      let red = UIColor(red: 1, green: 0, blue: 0, alpha: 1)
      check(header.layer.backgroundColor == red.cgColor, "heading missed list paint during resize")
      return advance()
    }
    if stage > 6 {
      // Binding rewrites the layer order even when the heading stays at the same edge.
      check(header.layer.zPosition == 1001, "viewport resize rebound the pinned heading")
      header.layer.zPosition = 1001
      return advance()
    }
    guard stage >= 5, let page = nav.topViewController else { return advance() }
    let changes: [CGFloat] = [8, 32, 56, 24, 0]
    var samples: [[String: CGFloat]] = []
    func move(_ i: Int) {
      guard i < changes.count else {
        geometry[stage]["motion"] = samples
        if stage == 6 { header.layer.zPosition = 1001 }
        return advance()
      }
      let top = changes[i]
      page.additionalSafeAreaInsets.top = top
      func read() {
        let pinned = header.convert(header.bounds, to: window).minY
        let safe = page.view.convert(page.view.safeAreaLayoutGuide.layoutFrame, to: window).minY
        check(
          header.window === window && row.window === window && scroll.window === window,
          "detached heading, row or scroll")
        check(
          abs(pinned - safe) <= 0.5 && abs(safe - bar - top) <= 0.5,
          "sample \(samples.count), heading \(pinned), safe \(safe), expected \(bar + top)")
        samples.append([
          "extra": top, "top": pinned, "safe": safe,
          "inset": scroll.adjustedContentInset.top,
          "marker": row.convert(row.bounds, to: window).minY,
        ])
      }
      afterFrameCommit {
        read()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
          read()
          move(i + 1)
        }
      }
    }
    move(0)
  }

  func searchSwitch(_ h: SessionView, _ mode: String) {
    Task { @MainActor in
      defer {
        if let failure = h.failure { check(false, failure.text ?? "native refusal") }
        finish()
      }
      let pages = h.controllers.values
      guard let window = h.window, let root = h.superview,
        let page = pages.first(where: { $0.navigationItem.titleView?.window === window }),
        let segments = page.navigationItem.titleView as? UISegmentedControl
      else { return check(false, "missing title segments") }
      let keyboard = WalkKeyboard()
      weak var editor: UITextField?
      @MainActor func height() -> CGFloat { dockedKeyboardFrame(in: root)?.height.rounded() ?? 0 }
      @MainActor func closed() -> Bool {
        keyboard.hides > 0 && height() == 0 && visible("Keyboard 0 pt", in: page, on: h)
      }
      @MainActor func table() -> UITableView? {
        h.views.values.lazy.flatMap { $0.subviews }.compactMap { $0 as? UITableView }
          .first { $0.isDescendant(of: page.view) }
      }
      @MainActor func typeSearch() {
        guard let field = (table()?.tableHeaderView as? UISearchBar)?.searchTextField,
          let point = visibleCentre(field)
        else { return check(false, "missing search") }
        check(window.hitTest(point, with: nil)?.isDescendant(of: field) == true, "hittable search")
        field.becomeFirstResponder()
        field.insertText("map")
        check(field.text == "map" && field.isFirstResponder, "search accepts typing")
        editor = field
      }
      @MainActor func record(_ summary: Bool) {
        guard let scene = h.snapshot, let owner = scene.node(UInt32(page.view.tag)),
          let target = h.chrome(owner.node)?.scroll
        else { return check(false, "missing route") }
        let followed = page.contentScrollView(for: .top)
        geometry.append([
          "owner": owner.node, "generation": owner.generation, "revision": scene.header.revision,
          "target": target, "keyboard": height(), "focused": editor?.isFirstResponder == true,
          "windowGuide": window.keyboardLayoutGuide.layoutFrame.height,
        ])
        check(page.navigationController?.topViewController === page, "same route controller")
        if summary {
          check(table() == nil && editor?.isFirstResponder != true, "focused table retired")
          check(target != 0 && followed != nil && h.views[target] === followed, "follows summary")
        } else {
          check(target == 0 && followed != nil && followed === table(), "follows table")
        }
      }
      @MainActor func select(_ index: Int) {
        let point = CGPoint(
          x: segments.bounds.width * (index == 1 ? 0.75 : 0.25), y: segments.bounds.midY)
        let hit = window.hitTest(segments.convert(point, to: window), with: nil)
        check(hit?.isDescendant(of: segments) == true && segments.isEnabled, "hittable segment")
        segments.selectedSegmentIndex = index
        segments.sendActions(for: .valueChanged)
        stage += 1
      }
      typeSearch()
      let shown = await waitUntil {
        keyboard.shows > 0 && height() > 0
          && visible("Keyboard \(Int(height())) pt", in: page, on: h)
      }
      guard shown else { return check(false, "missing software keyboard") }
      if mode == "dismissed" {
        editor?.resignFirstResponder()
        check(await waitUntil { closed() }, "keyboard dismissed")
      }
      record(false)
      check(editor?.isFirstResponder == (mode == "focused"), "focus at switch")
      select(1)
      check(await waitUntil { closed() && button("Count") != nil }, "missing summary")
      record(true)
      press("Count")
      check(await waitUntil { visible("Count 1", in: page, on: h) }, "counter changed")
      select(0)
      check(await waitUntil { table() != nil }, "restored list")
      record(false)
      typeSearch()
    }
  }
}
