import UIKit

@MainActor
func splitPreference(_ host: SessionView) -> UInt32 {
  host.traitCollection.horizontalSizeClass == .compact ? 1 << 30 : 0
}

/// Instance-owned adaptive multi-column split presenter (`LLP 1212.000` D2, `LLP 1212.003` D2; `P9`).
@MainActor
final class SplitHost {
  // UIKit puts Show Sidebar on the secondary navigation item. A blank
  // controller supplies that item without creating a route or a Back step.
  private final class EmptyDetail: UIViewController {}

  private func showEmptyDetail(in navigation: UINavigationController) {
    guard !(navigation.topViewController is EmptyDetail) else { return }
    if let results = searchDetailStack(navigation, []) {
      if navigation.viewControllers != results {
        navigation.setViewControllers(results, animated: false)
      }
      return
    }
    navigation.setViewControllers([EmptyDetail()], animated: false)
    navigation.setNavigationBarHidden(false, animated: false)
  }

  // UIKit can unparent the secondary on collapse. Retire the same
  // container we mounted even while that navigation controller is offscreen.
  private var columnNavs: [UInt64: (nav: UINavigationController, host: UIViewController)] = [:]
  private var activeColumns: [UInt32: [UInt32]] = [:]
  private var fallbackWidths: [UInt32: [UInt32: (width: CGFloat, min: CGFloat, max: CGFloat)]] = [:]

  private func key(_ outlet: UInt32, _ column: UInt32) -> UInt64 {
    (UInt64(outlet) << 8) | UInt64(column)
  }

  func columnCount(outlet: UInt32) -> Int {
    activeColumns[outlet]?.count ?? 0
  }

  func allSecondaryNavs() -> [UINavigationController] {
    columnNavs.values.map(\.nav)
  }

  func nav(outlet: UInt32, column: UInt32, in view: SessionView? = nil) -> UINavigationController? {
    if column == 0, let view { return view.navigation[outlet] }
    return columnNavs[key(outlet, column)]?.nav
  }

  func owner(of nav: UINavigationController) -> (outlet: UInt32, column: UInt32)? {
    guard let entry = columnNavs.first(where: { $0.value.nav === nav }) else { return nil }
    return (outlet: UInt32(entry.key >> 8), column: UInt32(entry.key & 0xff))
  }

  // UIKit ends editing when the old stack detaches its page. Keep the app's
  // editing subtree in the same window until the new stack mounts that page.
  static func carryEditor(_ page: UIViewController, in host: SessionView)
    -> (body: UIView, input: UIView, restore: () -> Void)?
  {
    guard let root = page.viewIfLoaded as? SceneContent, let window = host.window,
      root.window === window
    else {
      return nil
    }
    var input: UIView?
    func editing(_ view: UIView) -> Bool {
      if view.isFirstResponder && (view is UITextField || view is UITextView) {
        input = view
        return true
      }
      return view.subviews.contains(where: editing)
    }
    let children = root.subviews
    guard let index = children.firstIndex(where: editing), let input else { return nil }
    let body = children[index]
    host.insertSubview(body, at: 0)
    return (
      body, input,
      { [weak host] in
        guard let host, body.superview === host else { return }
        // A new split can attach its navigation controller on the next layout.
        if root.window == nil, let nav = page.navigationController {
          columnContainer(nav).view.layoutIfNeeded()
        }
        root.insertSubview(body, at: min(index, root.subviews.count))
      }
    )
  }

  func syncColumns(
    _ view: SessionView,
    outlet: UInt32,
    entries: [ExactSceneEntry],
    animatePush: Bool = false,
    buildController: (ExactSceneEntry) -> UIViewController,
    makeNavController: (UInt32) -> UINavigationController
  ) -> Bool {
    let previous = activeColumns[outlet]?.last ?? 0
    var restore: (() -> Void)?
    if let detail = entries.last, detail.column != previous,
      let top = nav(outlet: outlet, column: previous, in: view)?.topViewController,
      top === buildController(detail)
    {
      restore = Self.carryEditor(top, in: view)?.restore
    }
    defer { restore?() }
    guard entries.contains(where: { $0.column != 0 }) else {
      if let split = compactPrimary(view, outlet),
        let secondary = split.viewController(for: .secondary) as? UINavigationController
      {
        showEmptyDetail(in: secondary)
        return false
      }
      // Keep the sidebar attached when the selection clears. Layout checks
      // the current projection even when no route changed.
      if activeColumns[outlet] == [0, 1], entries.count == 1, let root = entries.first,
        let secondary = nav(outlet: outlet, column: 1), let primary = view.navigation[outlet],
        primary.topViewController === buildController(root),
        secondary.splitViewController != nil,
        view.routeSplitWidths()[root.route] != nil
      {
        showEmptyDetail(in: secondary)
        return false
      }
      teardownSecondaryColumns(outlet: outlet)
      guard restore != nil, let primary = view.navigation[outlet] else { return false }
      primary.setViewControllers(entries.map(buildController), animated: false)
      primary.view.layoutIfNeeded()
      return true
    }
    var grouped: [UInt32: [UIViewController]] = [:]
    var specs: [UInt32: (width: CGFloat, min: CGFloat, max: CGFloat)] = [:]
    let authored = view.routeSplitWidths()
    for entry in entries {
      grouped[entry.column, default: []].append(buildController(entry))
      if specs[entry.column] == nil, let spec = authored[entry.route] {
        specs[entry.column] = spec
      }
    }
    let activeCols = grouped.keys.sorted()
    let canAnimate = animatePush && activeColumns[outlet] == activeCols
    activeColumns[outlet] = activeCols
    fallbackWidths[outlet] = specs
    for existing in Array(columnNavs.keys)
    where (existing >> 8) == UInt64(outlet) && !activeCols.contains(UInt32(existing & 0xff)) {
      removeNav(forKey: existing)
    }
    let frames = computeFrames(view: view, outlet: outlet, activeCols: activeCols)
    for (col, frame) in zip(activeCols, frames) {
      let stack = grouped[col] ?? []
      let primary = col == 0 ? view.navigation[outlet] : nil
      let nav =
        primary ?? self.nav(outlet: outlet, column: col)
        ?? makeNav(makeNavController(outlet), in: view, frame: frame, key: key(outlet, col))
      let visible = view.columnStack(stack, on: nav, column: col)
      guard nav.viewControllers != visible else { continue }
      if canAnimate, col != 0, let entry = entries.last, entry.column == col,
        let current = view.settledTop(nav)
      {
        if view.stagePop(visible, on: nav, from: current, outlet: outlet) { continue }
        if let destination = view.singlePush(visible, on: nav), destination === stack.last {
          view.pushAnimated(destination, entry, on: nav)
          continue
        }
      }
      if nav.topViewController == nil, resizingColumns(view),
        hidesNavigationBar(view, entries.filter { $0.column == col })
      {
        nav.isNavigationBarHidden = true
      }
      nav.setViewControllers(visible, animated: false)
    }
    place(view, outlet, activeCols, frames)
    for col in activeCols {
      nav(outlet: outlet, column: col, in: view)?.view.layoutIfNeeded()
    }
    return true
  }

  // Once UIKit collapses onto the primary it owns compact navigation,
  // including dismissal and pushes from the results, until expansion.
  private func compactPrimary(_ view: SessionView, _ outlet: UInt32) -> UISplitViewController? {
    guard let split = view.navigation[outlet]?.splitViewController, split.isCollapsed,
      split.viewController(for: .compact) == nil,
      let secondary = nav(outlet: outlet, column: 1),
      split.viewController(for: .secondary) === secondary
    else { return nil }
    return split
  }

  func layoutColumns(_ view: SessionView, outlet: UInt32) {
    if let split = compactPrimary(view, outlet) {
      if split.view.frame != view.bounds { split.view.frame = view.bounds }
      return
    }
    let secondary = nav(outlet: outlet, column: 1)
    let empty =
      activeColumns[outlet] == [0, 1]
      && (secondary?.topViewController is EmptyDetail
        || searchDetailBase(secondary?.topViewController) != nil)
    // A visible result list belongs to the primary on collapse, even when
    // it covers a selection. A page pushed above the list still wins.
    var searching = false
    if let secondary, let primary = view.navigation[outlet],
      let split = primary.splitViewController, split.viewController(for: .secondary) === secondary
    {
      searching =
        empty && primary.viewControllers.count == 1
        && primary.topViewController?.navigationItem.searchController?.isActive == true
      let compact = searching ? nil : secondary
      if !split.isCollapsed && split.viewController(for: .compact) !== compact {
        split.setViewController(compact, for: .compact)
      }
    }
    if activeColumns[outlet] == nil || empty {
      // A projected detail needs a native stack, even before its first visit.
      guard
        let frames = emptyDetailFrames(
          view, outlet: outlet, searching: searching,
          projected: {
            engineSplitColumnFrames(view, activeCols: [0, 1], height: view.bounds.height)
          })
      else {
        if secondary != nil { teardownSecondaryColumns(outlet: outlet) }
        return
      }
      if frames.isEmpty { return }
      if secondary == nil {
        activeColumns[outlet] = [0, 1]
        let navigation = makeNav(
          view.makeNavigationController(outlet: outlet), in: view, frame: frames[1],
          key: key(outlet, 1))
        showEmptyDetail(in: navigation)
      }
      return place(view, outlet, [0, 1], frames)
    }
    guard let activeCols = activeColumns[outlet], activeCols.count > 1 else { return }
    let frames = computeFrames(view: view, outlet: outlet, activeCols: activeCols)
    guard frames.count == activeCols.count else { return }
    place(view, outlet, activeCols, frames)
  }

  private func place(
    _ view: SessionView, _ outlet: UInt32, _ activeCols: [UInt32], _ frames: [CGRect]
  ) {
    if let primary = view.navigation[outlet], let secondary = nav(outlet: outlet, column: 1),
      shareSplitColumns(primary, secondary, activeCols == [0, 1] ? frames : [])
    {
      return
    }
    for (col, frame) in zip(activeCols, frames) {
      guard let nav = nav(outlet: outlet, column: col, in: view) else { continue }
      let host = columnNavs[key(outlet, col)]?.host ?? columnContainer(nav)
      if host.view.frame != frame {
        host.view.frame = frame
        host.view.layoutIfNeeded()
      }
    }
  }

  func teardownSecondaryColumns(outlet: UInt32) {
    activeColumns.removeValue(forKey: outlet)
    fallbackWidths.removeValue(forKey: outlet)
    for k in Array(columnNavs.keys) where (k >> 8) == UInt64(outlet) { removeNav(forKey: k) }
  }

  func dispose() {
    for k in Array(columnNavs.keys) { removeNav(forKey: k) }
    activeColumns.removeAll()
    fallbackWidths.removeAll()
  }

  private func computeFrames(view: SessionView, outlet: UInt32, activeCols: [UInt32]) -> [CGRect] {
    let totalWidth = max(0, view.bounds.width)
    let height = max(0, view.bounds.height)
    let engineFrames = engineSplitColumnFrames(view, activeCols: activeCols, height: height)
    if engineFrames.count == activeCols.count {
      fallbackWidths.removeValue(forKey: outlet)
      return engineFrames
    }
    // After a measured placement, missing rows can mean the engine
    // has folded the stack but the host still has two controllers.
    guard let specs = fallbackWidths[outlet] else { return [] }
    let rtl = view.effectiveUserInterfaceLayoutDirection == .rightToLeft
    var cursor: CGFloat = 0
    return activeCols.enumerated().map { index, column in
      let remaining = activeCols.count - index - 1
      let available = max(0, totalWidth - cursor - CGFloat(remaining))
      var width = available
      if remaining > 0 {
        let spec = specs[column]
        var preferred = spec?.width ?? min(320, totalWidth / CGFloat(activeCols.count))
        if let spec, spec.min > 0 { preferred = max(preferred, spec.min) }
        if let spec, spec.max > 0 { preferred = min(preferred, spec.max) }
        width = min(preferred, available)
      }
      let x = rtl ? max(0, totalWidth - cursor - width) : cursor
      cursor += width
      return CGRect(x: x, y: 0, width: width, height: height)
    }
  }

  private func makeNav(
    _ nav: UINavigationController, in view: SessionView, frame: CGRect, key: UInt64
  ) -> UINavigationController {
    nav.delegate = view
    let host = makeColumnContainer(view, nav)
    view.hostViewController()?.addChild(host)
    view.addSubview(host.view)
    host.view.frame = frame
    host.didMove(toParent: host.parent)
    if host !== nav { host.view.layoutIfNeeded() }
    columnNavs[key] = (nav, host)
    return nav
  }

  private func removeNav(forKey k: UInt64) {
    guard let column = columnNavs.removeValue(forKey: k) else { return }
    detachStack(column.host)
  }
}

private func resizingColumns(_: some UIView) -> Bool { false }
private func emptyDetailFrames<T: UIView>(
  _ host: T, outlet: UInt32, searching: Bool, projected: () -> [CGRect]
) -> [CGRect]? { nil }

private func shareSplitColumns<T: UIViewController>(
  _ primary: T, _ secondary: T, _ frames: [CGRect]
) -> Bool { false }

@inline(__always) private func makeColumnContainer<T: UIView>(
  _ view: T, _ nav: UINavigationController
) -> UIViewController { nav }

// Default zero-cost split column rect hook when `FoldHost.swift` is not linked (`P9`).
private func engineSplitColumnFrames(_: some UIView, activeCols: [UInt32], height: CGFloat)
  -> [CGRect]
{ [] }
