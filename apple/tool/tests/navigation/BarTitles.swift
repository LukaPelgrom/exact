import UIKit

// The harness links Chrome without the rest of the text presenter.
func textWeight(_ value: UInt32) -> UIFont.Weight {
  value == 500 ? .medium : .bold
}

@MainActor
func projectNativeNavigationItem(_ session: SessionView, _ controller: UIViewController) {
  if controller === session.controllers[3] { session.projectedModal = controller }
  guard controller === session.controllers[2] else { return }
  let item = controller.navigationItem
  session.projectedTint = item.rightBarButtonItem?.tintColor?.resolvedColor(
    with: UITraitCollection(userInterfaceStyle: .light))
  session.projectedBadge = item.leftBarButtonItem?.image != nil
  item.standardAppearance?.shadowColor = .magenta
  if #available(iOS 26, *) {
    session.projectedSubtitles.append(controller.navigationItem.subtitle)
  } else {
    session.projectedSubtitles.append(nil)
  }
  session.projectedButton = item.leftBarButtonItem?.title
}

private final class PushNavigation: UINavigationController {
  var calls: [String] = []
  override func pushViewController(_ page: UIViewController, animated: Bool) {
    calls.append("push \(page.title ?? "") \(animated)")
  }
  override func setNavigationBarHidden(_ hidden: Bool, animated: Bool) {
    calls.append("hidden \(hidden) \(animated)")
    super.setNavigationBarHidden(hidden, animated: animated)
  }
}

extension ChromeBarItemsMain {
  static func checkRouteChanges(_ session: SessionView, _ snap: Snapshot, _ item: UINavigationItem)
  {
    func projected(_ subtitle: String) -> Bool {
      if #available(iOS 26, *) { return session.projectedSubtitles == [subtitle] }
      return session.projectedSubtitles == [nil]
    }
    let entries = session.entriesByOutlet[1]
    let button = UInt64(SceneTable.chromeitem.rawValue) << 32 | 22
    let previous = snap.store.texts[button]
    let subtitle = snap.subtitles[31]
    session.projectedSubtitles.removeAll()
    let nav = session.navigation[1]!
    let stack = nav.viewControllers
    let edge = nav.navigationBar.scrollEdgeAppearance
    nav.setViewControllers([stack[0]], animated: false)
    check(stack[1].navigationController == nil, "inactive tab stayed attached")
    session.refreshChromeTitles(nil)
    check(session.projectedSubtitles.isEmpty, "module received a detached controller")
    check(
      item.scrollEdgeAppearance?.backgroundEffect != nil
        && item.scrollEdgeAppearance?.shadowColor == .systemOrange,
      "detachment before projection lost bar material")
    nav.setViewControllers(stack, animated: false)
    session.applyNavigationChrome(changed: true, coverage: [])
    session.projectedSubtitles.removeAll()
    nav.setViewControllers([stack[0]], animated: false)
    snap.subtitles[31] = "While searching"
    session.refreshChromeTitles([31])
    session.refreshChromeTitles(nil, restored: nav)
    check(session.projectedSubtitles.isEmpty, "search notified a detached page")
    nav.setViewControllers(stack, animated: false)
    session.refreshChromeTitles(nil, restored: UINavigationController())
    check(session.projectedSubtitles.isEmpty, "another bar consumed the deferred title")
    session.refreshChromeTitles(nil, restored: nav)
    session.refreshChromeTitles(nil, restored: nav)
    check(
      projected("While searching"), "search lost the deferred subtitle or repeated its callback")
    check(item.standardAppearance?.shadowColor == .magenta, "search lost module appearance")
    session.projectedSubtitles.removeAll()
    session.entriesByOutlet[1]?.removeLast()
    session.applyNavigationChrome(changed: true, coverage: [])
    snap.subtitles[31] = "Retained"
    snap.store.texts[button] = "4:Done0:4:Done"
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20], touched: [31])
    check(session.projectedSubtitles.isEmpty, "module received an inactive route")
    nav.setViewControllers([stack[0]], animated: false)
    let changed = edge!.copy()
    changed.shadowColor = .systemIndigo
    nav.navigationBar.scrollEdgeAppearance = changed
    session.refreshChromeTitles(nil)
    check(
      item.scrollEdgeAppearance?.backgroundEffect != nil
        && item.scrollEdgeAppearance?.shadowColor == .systemOrange,
      "detached title lost its bar material")
    nav.setViewControllers(stack, animated: false)
    session.entriesByOutlet[1] = entries
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      projected("Retained") && session.projectedButton == "Done",
      "reactivated route mixed revisions")
    check(
      item.scrollEdgeAppearance?.backgroundEffect != nil
        && item.scrollEdgeAppearance?.shadowColor == .systemIndigo,
      "reactivated title missed the new bar material")
    nav.navigationBar.scrollEdgeAppearance = edge

    let beforeRetag = item.leftBarButtonItem?.primaryAction
    let headerItems = snap.kids[21]!
    func retag(_ route: UInt32) {
      session.entriesByOutlet[1]![1].node = route
      snap.entries[1].node = route
      snap.chromes[route] = snap.chromes[20]
      snap.chromes[route]?.node = route
      for id in headerItems { snap.chromeItems[id]?.route = route }
      session.applyNavigationChrome(changed: true, coverage: [])
    }
    retag(40)
    beforeRetag?.performWithSender(nil, target: nil)
    check(beforeRetag != nil && session.pressed.isEmpty, "retag kept the old route action")
    item.leftBarButtonItem?.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.map(\.0) == [22], "retag lost the current button action")
    session.pressed.removeAll()
    retag(20)
    snap.chromes[40] = nil

    beforeRetag?.performWithSender(nil, target: nil)
    check(session.pressed.isEmpty, "returning to a route revived a stale action")
    let previousButton = item.leftBarButtonItem!
    snap.store.texts[button] = "6:Delete0:6:Delete"
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    previousButton.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.isEmpty, "replaced action reached a button on the same route")
    check(item.leftBarButtonItem?.title == "Delete", "replacement lost its current title")
    item.leftBarButtonItem?.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.map(\.0) == [22], "replacement lost its current action")
    session.pressed.removeAll()

    let key = UInt64(7) << 32 | 22
    let removal = ExactSceneRemoval(table: SceneTable.node.rawValue, key: key)
    let explicit = ExactSceneRemoval(table: SceneTable.chromeitem.rawValue, key: 22)
    let routes = session.chromeItemRoutes([removal], [])
    check(
      routes == [20] && session.chromeItemRoutes([explicit], []) == routes,
      "removed button lost its route")
    let stale = item.leftBarButtonItem?.primaryAction
    var moved = snap.chromeItems[22]!
    moved.route = 10
    moved.header = 11
    let affected = session.chromeItemRoutes([], [moved])
    check(affected == [10, 20], "button move missed a route")
    let original = snap.chromeItems[22]
    snap.chromeItems[22] = moved
    stale?.performWithSender(nil, target: nil)
    check(session.pressed.isEmpty, "old route dispatched a moved button")
    snap.kids[11] = [22]
    snap.chromes[10] = ExactSceneChrome(
      node: 10, bar: 0, mode: 0, title_mode: 0, scroll: 0, header: 11)
    snap.subtitles[31] = "Moved"
    session.projectedSubtitles.removeAll()
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: affected, touched: [31])
    check(
      projected("Moved") && session.projectedButton == nil
        && item.leftBarButtonItem == nil, "old route kept a moved button")
    stale?.performWithSender(nil, target: nil)
    check(stale != nil && session.pressed.isEmpty, "retired route dispatched a moved button")
    session.controllers[1]?.navigationItem.leftBarButtonItem?.primaryAction?.performWithSender(
      nil, target: nil)
    check(session.pressed.count == 1 && session.pressed[0].0 == 22, "new route lost a moved button")
    session.pressed.removeAll()
    snap.chromeItems[22] = original
    snap.kids[11] = nil
    snap.chromes[10] = nil
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: affected)

    let kids = snap.kids[21]
    let row = snap.chromeItems.removeValue(forKey: 22)
    snap.kids[21]?.removeAll { $0 == 22 }
    snap.subtitles[31] = "Removed"
    session.projectedSubtitles.removeAll()
    session.applyNavigationChrome(
      changed: false, coverage: [], itemRoutes: routes,
      nodesRemoved: true, touched: [31])
    check(
      projected("Removed") && session.projectedButton == nil
        && item.leftBarButtonItem == nil && session.projectedBarItems[22] == nil,
      "removed button survived its node")

    snap.kids[21] = kids
    snap.chromeItems[22] = row
    snap.store.texts[button] = previous
    snap.subtitles[31] = subtitle
    session.applyNavigationChrome(changed: true, coverage: [])
  }

  static func checkButtonOwners() {
    let session = SessionView()
    let scene = Snapshot()
    session.snapshot = scene
    let a = UIViewController()
    let b = UIViewController()
    let nav = UINavigationController()
    session.navigation[1] = nav
    session.controllers = [1: a, 2: b, 3: UIViewController()]
    func show(_ visits: [UInt64], swapped: Bool = false) {
      scene.entries = [
        ExactSceneEntry(visit: 1, node: swapped ? 30 : 20, outlet: 1, column: 0),
        ExactSceneEntry(visit: 2, node: swapped ? 20 : 30, outlet: 1, column: 0),
        ExactSceneEntry(visit: 3, node: 40, outlet: 1, column: 0),
      ]
      session.entriesByOutlet[1] = visits.map { scene.entries[Int($0) - 1] }
      nav.setViewControllers(visits.map { session.controllers[$0]! }, animated: false)
      session.applyNavigationChrome(changed: true, coverage: [])
      session.pressed.removeAll()
    }
    func button(_ id: UInt32, on route: UInt32, title: String) {
      let header = route + 1
      scene.kids[header] = [id]
      scene.chromes[route] = ExactSceneChrome(
        node: route, bar: 0, mode: 0, title_mode: 0, scroll: 0, header: header)
      scene.chromeItems[id] = ExactSceneChromeItem(
        node: id, route: route, header: header, ordinal: 0, flags: 0)
      scene.store.texts[UInt64(SceneTable.chromeitem.rawValue) << 32 | UInt64(id)] =
        "\(title.utf8.count):\(title)0:0:"
    }
    func tap(_ controller: UIViewController) {
      controller.navigationItem.leftBarButtonItem?.primaryAction?.performWithSender(
        nil, target: nil)
    }

    button(22, on: 20, title: "Edit")
    show([1])
    let first = a.navigationItem.leftBarButtonItem
    button(22, on: 30, title: "Done")
    show([2])
    tap(b)
    check(session.pressed.map(\.0) == [22], "second tab lost its action")
    button(22, on: 20, title: "Edit")
    show([1])
    tap(a)
    check(session.pressed.map(\.0) == [22], "reactivated tab lost its action")
    first?.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.count == 1, "reactivation revived a displaced button")

    let retained = a.navigationItem.leftBarButtonItem!
    button(22, on: 30, title: "Done")
    show([3])
    button(22, on: 20, title: "Edit")
    show([1])
    tap(a)
    retained.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.map(\.0) == [22], "inactive move revived the old action")

    let beforeSwap = a.navigationItem.leftBarButtonItem!
    show([3], swapped: true)
    show([1])
    tap(a)
    beforeSwap.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.map(\.0) == [22], "inactive visit swap revived the old action")

    let removed = a.navigationItem.leftBarButtonItem!
    show([3])
    scene.chromeItems[22] = nil
    session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
    button(22, on: 20, title: "Edit")
    show([1])
    tap(a)
    removed.primaryAction?.performWithSender(nil, target: nil)
    check(session.pressed.map(\.0) == [22], "inactive removal revived the old action")

    button(32, on: 30, title: "Save")
    show([1, 2])
    show([1, 2], swapped: true)
    tap(a)
    tap(b)
    check(session.pressed.map(\.0) == [32, 22], "swapping routes evicted a live action")
  }

  private static func checkPush(_ session: SessionView, _ snap: Snapshot) {
    let nav = PushNavigation()
    let stack = session.navigation[1]
    let entry = session.entriesByOutlet[1]!.last!
    let bar = snap.chromes[entry.node]?.bar
    defer {
      session.navigation[1] = stack
      if let bar { snap.chromes[entry.node]?.bar = bar }
    }
    func push() -> [String] {
      nav.calls.removeAll()
      session.pushWithChrome(UIViewController(), entry, on: nav)
      return nav.calls
    }
    nav.setNavigationBarHidden(true, animated: false)
    let pushed = ["push Detail true"]
    check(push() == pushed, "sheet push changed its bar")
    session.navigation[1] = nav
    snap.chromes[entry.node]?.bar = 2
    check(push() == pushed, "hidden destination revealed a bar")
    snap.chromes[entry.node]?.bar = 0
    check(push() == pushed + ["hidden false true"], "push missed the animated bar reveal")
    check(push() == pushed, "nested push revealed an already visible bar")
  }

  private static func checkPop(_ session: SessionView, _ snap: Snapshot) {
    let nav = PushNavigation()
    let original = session.navigation[1]
    let entries = session.entriesByOutlet[1]!
    let root = session.controllers[1]!
    let detail = session.controllers[2]!
    let first = snap.chromes[10]
    defer {
      session.navigation[1] = original
      snap.chromes[10] = first
    }
    func pop(_ page: UIViewController, _ source: [ExactSceneEntry]) -> [String] {
      nav.calls.removeAll()
      session.preparePopChrome(nav, page, stack: (1, source))
      return nav.calls
    }
    check(pop(root, entries).isEmpty, "a detached stack took the root bar")
    session.navigation[1] = nav
    check(pop(detail, entries).isEmpty, "showing the current page hid the bar")
    check(pop(root, Array(entries.prefix(1))).isEmpty, "model pop hid the bar twice")
    check(pop(root, entries) == ["hidden true true"], "pop left the Back button over the root")
    check(pop(root, entries).isEmpty, "pop hid an already hidden bar")
    nav.setNavigationBarHidden(false, animated: false)
    nav.calls.removeAll()
    session.preparePopChrome(nav, root, stack: (1, entries), animated: false)
    check(nav.calls == ["hidden true false"], "reduced motion left the Back button over the root")
    snap.chromes[10] = ExactSceneChrome(
      node: 10, bar: 0, mode: 0, title_mode: 0, scroll: 0, header: 0)
    check(pop(root, entries) == ["hidden false true"], "pop missed a visible root bar")
    let nested = entries + [ExactSceneEntry(visit: 3, node: 30, outlet: 1, column: 0)]
    check(pop(detail, nested).isEmpty, "nested pop disturbed a visible bar")
    snap.chromes[10]?.bar = 2
    check(pop(root, entries) == ["hidden true true"], "pop missed an authored hidden bar")
    check(pop(detail, nested) == ["hidden false true"], "pop missed its visible parent")
    check(session.entriesByOutlet[1]?.count == 2, "preparing a pop changed route depth")
  }

  static func checkLeadingTitle(_ session: SessionView, _ snap: Snapshot, _ item: UINavigationItem)
  {
    let key = (UInt64(SceneTable.chrome.rawValue) << 32) | 20
    let original = snap.chromes[20]
    let buttons = item.leftBarButtonItems
    item.backButtonTitle = "Document"
    snap.chromes[20]?.title_mode = 2
    snap.chromes[20]?.title_weight = 500
    snap.chromes[20]?.subtitle = 31
    snap.subtitles[31] = "  In progress "
    session.applyNavigationChrome(changed: true, coverage: [])
    let title = item.leftBarButtonItems?.last
    let stack = title?.customView as? UIStackView
    let labels = stack?.arrangedSubviews.compactMap { $0 as? UILabel } ?? []
    check(labels.count == 2 && labels.first?.text == "Detail", "missing leading heading")
    check(labels.last?.text == "In progress", "missing leading subtitle")
    if #available(iOS 26, *) {
      check(
        item.subtitle == nil && title?.hidesSharedBackground == true,
        "leading heading kept the centered subtitle or shared the button background")
    }
    check(
      item.leftBarButtonItem === buttons?.first && item.titleView != nil, "heading displaced Edit")
    check(item.backButtonTitle == "Document", "heading replaced the document title")
    if #available(iOS 17, *) {
      let original = labels[0].font.pointSize
      session.traitOverrides.preferredContentSizeCategory =
        session.traitCollection.preferredContentSizeCategory == .accessibilityLarge
        ? .large : .accessibilityLarge
      session.updateTraitsIfNeeded()
      session.refreshChromeTitles(nil)
      let expected = item.standardAppearance?.titleTextAttributes[.font] as? UIFont
      check(
        expected?.pointSize != original && labels[0].font == expected,
        "leading title missed a change in text size")
      session.traitOverrides.remove(UITraitPreferredContentSizeCategory.self)
      session.updateTraitsIfNeeded()
      session.refreshChromeTitles(nil)
    }
    snap.subtitles[31] = "Ready"
    session.refreshChromeTitles([31])
    check(
      labels.last?.text == "Ready" && item.leftBarButtonItems?.last === title,
      "live subtitle replaced the leading item")
    item.backButtonTitle = nil
    snap.store.texts[key] = "Revised"
    snap.chromes[20]?.subtitle = 0
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      labels.first?.text == "Revised" && labels.last?.isHidden == true,
      "leading heading retained old text")
    check(item.backButtonTitle == nil && item.title == "Revised", "stale Back title")
    snap.chromes[20] = original
    snap.store.texts[key] = "Detail"
    session.applyNavigationChrome(changed: true, coverage: [])
    check(
      item.titleView == nil && item.title == "Detail" && item.leftBarButtonItems == buttons,
      "centered title did not return")
  }

  static func checkTitles(_ session: SessionView, _ bar: UINavigationBar, _ item: UINavigationItem)
  {
    guard let snap = session.snapshot else { fatalError() }
    checkPush(session, snap)
    checkPop(session, snap)
    let original = bar.standardAppearance.titleTextAttributes[.font] as? UIFont
    let edge = UINavigationBarAppearance()
    edge.backgroundEffect = UIBlurEffect(style: .systemMaterial)
    edge.shadowColor = .systemOrange
    bar.scrollEdgeAppearance = edge
    let medium = UIFont.systemFont(
      ofSize: UIFont.preferredFont(forTextStyle: .headline, compatibleWith: bar.traitCollection)
        .pointSize,
      weight: .medium)
    session.projectedSubtitles.removeAll()
    snap.subtitles[31] = "  Current\nrun "
    snap.chromes[20]?.title_weight = 500
    snap.chromes[20]?.subtitle = 31
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) {
      print("CHROME_NATIVE_SUBTITLE")
      check(item.subtitle == "Current run", "missing native subtitle")
      snap.subtitles[31] = "Build\u{a0}7"
      session.refreshChromeTitles([32])
      check(item.subtitle == "Current run", "unrelated text changed subtitle")
      let button = UInt64(SceneTable.chromeitem.rawValue) << 32 | 22
      let originalButton = snap.store.texts[button]
      snap.store.texts[button] = "4:Done0:4:Done"
      session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20], touched: [31])
      check(item.subtitle == "Build\u{a0}7", "subtitle update lost nonbreaking space")
      check(
        session.projectedSubtitles == ["Current run", "Build\u{a0}7"],
        "module missed a projected title or received unrelated text")
      check(session.projectedButton == "Done", "module saw a stale button")
      snap.store.texts[button] = originalButton
      session.applyNavigationChrome(changed: false, coverage: [], itemRoutes: [20])
      check(session.projectedSubtitles.count == 2, "button change projected a title")
      session.projectedSubtitles.removeAll()
      item.standardAppearance?.shadowColor = .cyan
      session.refreshChromeTitles(nil)

      check(
        session.projectedSubtitles == [item.subtitle], "module missed a title appearance change")
    }
    for a in [
      item.standardAppearance, item.compactAppearance, item.scrollEdgeAppearance,
      item.compactScrollEdgeAppearance,
    ] {
      check(a?.titleTextAttributes[.font] as? UIFont == medium, "inline heading lost its weight")
    }
    if #available(iOS 26, *) {
      check(
        item.standardAppearance?.shadowColor == .magenta,
        "appearance refresh erased module decoration")
    }
    checkRouteChanges(session, snap, item)
    check(
      item.scrollEdgeAppearance?.backgroundEffect != nil, "styled title lost the bar's material")
    check(
      bar.standardAppearance.titleTextAttributes[.font] as? UIFont == original,
      "one route styled the whole bar")
    // The destination has no parent when UIKit first reads the item.
    let pending = UIViewController()
    let pendingChrome = session.projectChromeTitle(pending, 20, in: snap, on: bar)
    let pendingItem = pending.navigationItem
    check(pending.title == "Detail", "push began without its heading")
    check(
      pendingItem.scrollEdgeAppearance?.backgroundEffect != nil
        && pendingItem.scrollEdgeAppearance?.shadowColor == edge.shadowColor,
      "unattached item lost the destination bar's material")
    check(
      pendingItem.standardAppearance?.titleTextAttributes[.font] as? UIFont == medium,
      "push began without its heading weight")
    if #available(iOS 26, *) {
      check(pendingItem.subtitle == "Build\u{a0}7", "push began without its subtitle")
    }
    let prePush = UIViewController()
    let prePushSnap = Snapshot()
    prePushSnap.kids[91] = [92]
    prePushSnap.chromes[90] = ExactSceneChrome(
      node: 90, bar: 1, mode: 1, title_mode: 0, scroll: 0, header: 91)
    prePushSnap.chromeItems[92] = ExactSceneChromeItem(
      node: 92, route: 90, header: 91, ordinal: 0, flags: 1)
    prePushSnap.store.texts[(UInt64(SceneTable.chromeitem.rawValue) << 32) | 92] = "4:Save0:0:"
    let prePushSession = SessionView(frame: .zero)
    prePushSession.snapshot = prePushSnap
    let preBar = prePushSession.projectChromeTitle(prePush, 90, in: prePushSnap, on: bar)
    prePushSession.applyChromeBarItems(prePush, routeNode: 90, chrome: preBar, in: prePushSnap)
    check(
      prePush.navigationItem.rightBarButtonItems?.first?.title == "Save",
      "push began without its bar items")
    _ = pendingChrome
    let previous = item.standardAppearance
    session.applyNavigationChrome(changed: true, coverage: [])
    check(item.standardAppearance === previous, "an unchanged title rewrote its appearance")
    snap.chromes[20]?.mode = 2
    snap.chromes[20]?.title_mode = 1
    snap.chromes[20]?.title_weight = 700
    session.applyNavigationChrome(changed: true, coverage: [])
    let key = (UInt64(SceneTable.chrome.rawValue) << 32) | 20
    for blank in ["", "\u{00A0}", "   ", "\u{200B}"] {
      snap.store.texts[key] = blank
      session.applyNavigationChrome(changed: true, coverage: [])
      check(
        session.controllers[2]?.title == "",
        "a blank title must stay empty for accessibility")
      if #available(iOS 26, *) {
        check(
          item.largeTitle == (blank.isEmpty ? nil : blank),
          "reserve the blank large title line")
      }
    }
    // Transition directly from a non-empty blank large title to inline mode.
    snap.chromes[20]?.title_mode = 0
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) {
      check(item.largeTitle == nil, "clearing large title must drop blank largeTitle")
    }
    // Restore a non-empty blank large title, then transition directly to a visible large title.
    snap.chromes[20]?.title_mode = 1
    snap.store.texts[key] = "\u{00A0}"
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) {
      check(
        item.largeTitle == "\u{00A0}", "restoring blank large title must keep nonbreaking space")
    }
    snap.store.texts[key] = "Detail"
    session.applyNavigationChrome(changed: true, coverage: [])
    check(session.controllers[2]?.title == "Detail", "restore native title fallback")
    if #available(iOS 26, *) {
      check(item.largeTitle == nil, "restore native title fallback")
    }
    if #available(iOS 27.1, *) {
      guard let owner = session.controllers[2] else {
        check(false, "missing route owner for arrangement blank title check")
        return
      }
      let arr = ArrangementBar()
      let largeSettings = try! JSONDecoder().decode(
        ArrangementSettings.self,
        from: Data("{\"pane-layout\":\"horizontal\",\"title-display\":\"large\"}".utf8))
      let inlineSettings = try! JSONDecoder().decode(
        ArrangementSettings.self,
        from: Data("{\"pane-layout\":\"horizontal\",\"title-display\":\"inline\"}".utf8))
      snap.chromes[20]?.title_mode = 0
      snap.store.texts[key] = "\u{00A0}"
      session.applyNavigationChrome(changed: true, coverage: [])
      check(
        owner.title == "" && item.largeTitle == nil, "inline blank must start with nil largeTitle")
      arr.apply(largeSettings, to: owner, primary: nil, secondary: nil)
      syncArrangementTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == "\u{00A0}",
        "arrangement large mode must reserve blank largeTitle")
      arr.apply(inlineSettings, to: owner, primary: nil, secondary: nil)
      syncArrangementTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == nil,
        "arrangement inline mode must clear blank largeTitle")
      arr.apply(largeSettings, to: owner, primary: nil, secondary: nil)
      syncArrangementTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == "\u{00A0}",
        "arrangement large mode restore must reserve blank largeTitle")
      arr.release(owner)
      syncArrangementTitle(session, owner, 20)
      check(
        owner.title == "" && item.largeTitle == nil,
        "arrangement release must restore nil largeTitle")
      snap.store.texts[key] = "Detail"
      snap.chromes[20]?.title_mode = 2
      session.applyNavigationChrome(changed: true, coverage: [])
      check(item.titleView != nil, "missing leading heading")
      let leading = item.leftBarButtonItems?.last
      session.projectedSubtitles.removeAll()
      session.arrangementOwner = owner
      arr.apply(largeSettings, to: owner, primary: nil, secondary: nil)
      syncArrangementTitle(session, owner, 20)
      check(
        item.titleView == nil && item.leftBarButtonItems?.last !== leading,
        "arrangement kept a second heading beside its large title")
      check(
        session.projectedSubtitles == [item.subtitle] && item.subtitle != nil,
        "module missed the arranged subtitle")
      arr.apply(inlineSettings, to: owner, primary: nil, secondary: nil)
      session.applyNavigationChrome(changed: true, coverage: [])
      check(item.titleView == nil, "a header update displaced the arranged title")
      arr.release(owner)
      session.projectedSubtitles.removeAll()
      session.arrangementOwner = nil
      syncArrangementTitle(session, owner, 20)
      check(item.titleView != nil, "releasing the arrangement lost the leading title")
      check(session.projectedSubtitles == [nil], "module missed the restored leading title")
    } else {
      print("CHROME_ARRANGEMENT_REQUIRES_IOS_27_1")
    }
    let large = UIFont.systemFont(
      ofSize: UIFont.preferredFont(forTextStyle: .largeTitle, compatibleWith: bar.traitCollection)
        .pointSize,
      weight: .bold)
    check(
      item.scrollEdgeAppearance?.largeTitleTextAttributes[.font] as? UIFont == large,
      "transparent edge lost large title weight")
    check(
      item.scrollEdgeAppearance?.backgroundEffect == nil, "styled edge stopped being transparent")
    snap.chromes[20]?.mode = 0
    snap.chromes[20]?.title_mode = 0
    snap.chromes[20]?.title_weight = 0
    snap.chromes[20]?.subtitle = 0
    session.applyNavigationChrome(changed: true, coverage: [])
    if #available(iOS 26, *) {
      check(item.subtitle == nil, "old subtitle survived removal")
      check(session.projectedSubtitles.last == .some(nil), "module missed subtitle removal")
    }
    check(
      item.standardAppearance == nil && item.compactAppearance == nil
        && item.scrollEdgeAppearance == nil && item.compactScrollEdgeAppearance == nil,
      "clearing heading weight kept a styled appearance")
    checkButtonOwners()
    checkLeadingTitle(session, snap, item)
  }
}
