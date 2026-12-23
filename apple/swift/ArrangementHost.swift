import ObjectiveC
import UIKit

@MainActor
func arrangementCapability(_ host: SessionView) -> UInt32 {
  if #available(iOS 27.1, *) { return 1 << 31 }
  return 0
}

@MainActor
func arrangedParent(_ host: SessionView, _ id: UInt32) -> UIView? {
  if #available(iOS 27.1, *) { return Arrangements.installed(host)?.roots[id]?.view }
  return nil
}

@MainActor
func coveredArrangementRoots(_ host: SessionView) -> Set<UInt32>? {
  if #available(iOS 27.1, *) { return Arrangements.installed(host)?.covered() }
  return nil
}

@MainActor
func closeArrangements(_ host: SessionView) {
  if #available(iOS 27.1, *) { Arrangements.installed(host)?.close(host) }
}

@MainActor
func arrangementOwnsBar(_ host: SessionView, _ controller: UIViewController) -> Bool {
  if #available(iOS 27.1, *) {
    return Arrangements.installed(host)?.ownsBar(controller) == true
  }
  return false
}

@MainActor
func syncArrangements(_ host: SessionView, _ revision: Revision) {
  if #available(iOS 27.1, *), let scene = host.snapshot {
    Arrangements.sync(host, scene, revision)
  }
}

@MainActor
func reportArrangedOwners(_ host: SessionView, in tabs: UITabBarController? = nil) {
  guard #available(iOS 27.1, *), let state = Arrangements.installed(host) else { return }
  for pane in state.roots.values where tabs == nil || pane.tabBarController === tabs {
    pane.report()
  }
}

private final class SecondaryPaneView: UIView {
  var contentHeight: CGFloat? {
    didSet {
      if oldValue != contentHeight { invalidateIntrinsicContentSize() }
    }
  }

  override var intrinsicContentSize: CGSize {
    guard let contentHeight else { return super.intrinsicContentSize }
    return CGSize(
      width: UIView.noIntrinsicMetric,
      height: contentHeight + safeAreaInsets.top + safeAreaInsets.bottom)
  }

  override func safeAreaInsetsDidChange() {
    super.safeAreaInsetsDidChange()
    if contentHeight != nil { invalidateIntrinsicContentSize() }
  }
}

@available(iOS 27.1, *)
@MainActor
private final class Arrangements {
  private static let key = unsafeBitCast(Arrangements.self, to: UnsafeRawPointer.self)
  var roots: [UInt32: ContentPane] = [:]

  @MainActor
  private final class Pair {
    let controller = UIArrangementViewController()
    let panes: [ContentPane]
    let bar = ArrangementBar()
    var ownerNode: UInt32 = 0

    init(_ panes: [ContentPane]) {
      self.panes = panes
      controller.setViewController(panes[0], for: .primary)
      controller.setViewController(panes[1], for: .secondary)
    }
  }

  private var pairs: [UInt32: Pair] = [:]

  static func installed(_ host: SessionView) -> Arrangements? {
    objc_getAssociatedObject(host, key) as? Arrangements
  }

  func ownsBar(_ controller: UIViewController) -> Bool {
    pairs.values.contains { pair in
      guard pair.bar.settings?.title != nil, let owner = pair.controller.parent else {
        return false
      }
      return owner === controller || owner.navigationController === controller
    }
  }

  func close(_ host: SessionView) {
    for pair in pairs.values {
      if let owner = pair.controller.parent { pair.bar.release(owner) }
      pair.controller.willMove(toParent: nil)
      pair.controller.view.removeFromSuperview()
      pair.controller.removeFromParent()
    }
    objc_setAssociatedObject(host, Self.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  // UIKit can mark both placements hidden across an animated change.
  // Only suppress a pane when a mounted, opaque sibling covers it.
  func covered() -> Set<UInt32> {
    var hidden = Set<UInt32>()
    for pair in pairs.values {
      let container = pair.controller.viewIfLoaded
      guard let container, container.window != nil else { continue }
      func path(_ pane: ContentPane) -> [UIView] {
        var views: [UIView] = []
        var current = pane.viewIfLoaded
        while let view = current, view !== container {
          guard !view.isHidden, view.alpha > 0.01 else { return [] }
          views.append(view)
          current = view.superview
        }
        return current === container ? views : []
      }
      let first = path(pair.panes[0])
      let second = path(pair.panes[1])
      if first.isEmpty { hidden.insert(pair.panes[0].root) }
      if second.isEmpty { hidden.insert(pair.panes[1].root) }
      guard let a = first.first, let b = second.first,
        let (left, right) = zip(first.reversed(), second.reversed()).first(where: { $0 !== $1 }),
        let siblings = left.superview?.subviews,
        let l = siblings.firstIndex(of: left), let r = siblings.firstIndex(of: right)
      else { continue }
      let inFront =
        left.layer.zPosition == right.layer.zPosition
        ? l > r : left.layer.zPosition > right.layer.zPosition
      let (upper, lower) = inFront ? (a, b) : (b, a)
      guard upper.isOpaque, upper.convert(upper.bounds, to: lower).contains(lower.bounds)
      else { continue }
      hidden.insert(pair.panes[inFront ? 1 : 0].root)
    }
    return hidden
  }

  static func sync(_ host: SessionView, _ scene: Snapshot, _ revision: Revision) {
    let current = installed(host)
    guard current != nil || !revision.native_views.isEmpty else { return }
    let state = current ?? Arrangements()
    if current == nil {
      objc_setAssociatedObject(host, key, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    let changed = Set(revision.native_views.map(\.node))
    for id in Set(state.pairs.keys).union(changed) {
      let pair = state.pairs[id]
      let binding: ExactSceneNativeViewData? = scene.row(id, .nativeviewdata)
      let settings = changed.contains(id) ? readSettings(scene, id) : pair?.bar.settings
      let children = scene.children(id)
      guard binding != nil, let settings, children.count == 2,
        let primary = host.views[children[0]] as? UIScrollView,
        let secondary = host.views[children[1]] as? UIScrollView,
        let (owner, ownerNode) = owner(host, scene, id),
        let (target, frame) = host.views[id].map({ ($0, $0.bounds) }) ?? host.placement(id)
      else {
        if let pair { state.remove(host, id, pair) }
        continue
      }
      if let pair,
        pair.controller.parent !== owner
          || !children.elementsEqual(pair.panes.map(\.root))
          || pair.panes.contains(where: { scene.node($0.root)?.generation != $0.generation })
      {
        state.remove(host, id, pair)
      }
      if state.pairs[id] == nil {
        guard let first = scene.node(children[0]), let second = scene.node(children[1]) else {
          continue
        }
        let pair = Pair([
          ContentPane(host, children[0], first.generation, mounted: arrangedParent),
          ContentPane(
            host, children[1], second.generation,
            makePaneView: { SecondaryPaneView() }, mounted: arrangedParent),
        ])
        state.pairs[id] = pair
        for pane in pair.panes { state.roots[pane.root] = pane }
        owner.addChild(pair.controller)
      }
      guard let pair = state.pairs[id] else { continue }
      let controller = pair.controller
      for pane in pair.panes where applyControllerMinimum(host, pane.root, pane) {
        pane.report()
      }
      let initial = pair.bar.settings == nil
      if controller.view.superview !== target { target.addSubview(controller.view) }
      if controller.view.frame != frame { controller.view.frame = frame }
      let fitted = settings.layout == "vertical-fit"
      (pair.panes[1].view as? SecondaryPaneView)?.contentHeight =
        fitted ? secondary.contentSize.height : nil
      if settings.resolvedLayout != pair.bar.settings?.resolvedLayout {
        let animated =
          !initial && controller.view.window != nil && !UIAccessibility.isReduceMotionEnabled
        switch settings.resolvedLayout {
        case "horizontal":
          controller.updateArrangement(.split.axes(.horizontal), animated: animated)
        case "vertical", "vertical-fit":
          var split = UISplitArrangement().axes(.vertical)
          if fitted {
            var properties = split.defaultViewProperties
            properties.height.minimum = .absolute(44)
            properties.height.preferred = .intrinsic
            properties.height.maximum = .fractional(1)
            split.setViewProperties(properties, for: .secondary)
          }
          controller.updateArrangement(split, animated: animated)
        case "overlay": controller.updateArrangement(.overlay, animated: animated)
        default: controller.updateArrangement(.split, animated: animated)
        }
      }
      if initial {
        controller.didMove(toParent: owner)
        for child in children { host.mount(child, ordering: false) }
      }
      pair.bar.apply(settings, to: owner, primary: primary, secondary: secondary)
      pair.ownerNode = ownerNode
      syncArrangementTitle(host, owner, ownerNode)
    }
    if state.pairs.isEmpty {
      objc_setAssociatedObject(host, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
  }

  private static func owner(_ host: SessionView, _ scene: Snapshot, _ id: UInt32)
    -> (UIViewController, UInt32)?
  {
    var at = Int64(id)
    while at >= 0 {
      if let entry = host.entryByNode[UInt32(at)] {
        return host.controllers[entry.visit].map { ($0, entry.node) }
      }
      at = scene.parent(at)
    }
    return nil
  }

  private static func readSettings(_ scene: Snapshot, _ id: UInt32) -> ArrangementSettings? {
    let payload = stringBytes {
      exact_snapshot_side_text(scene.raw, SceneTable.nativeviewdata.rawValue, UInt64(id), $0)
    }
    return ArrangementSettings.decode(payload, prefix: "arranged-panes\0")
  }

  private func remove(_ host: SessionView, _ id: UInt32, _ pair: Pair) {
    pairs[id] = nil
    if let owner = pair.controller.parent {
      pair.bar.release(owner)
      if pair.ownerNode != 0, let entry = host.entryByNode[pair.ownerNode],
        host.controllers[entry.visit] === owner
      {
        syncArrangementTitle(host, owner, entry.node)
      }
    }
    pair.controller.willMove(toParent: nil)
    for pane in pair.panes where roots[pane.root] === pane {
      roots[pane.root] = nil
      host.mount(pane.root)
      pane.releaseOwner()
    }
    pair.controller.view.removeFromSuperview()
    pair.controller.removeFromParent()
  }
}

@MainActor
private func syncArrangementTitle(_ host: SessionView, _ c: some UIViewController, _ node: UInt32) {
  syncBlankLargeTitle(host, c, node)
}
@MainActor private func syncBlankLargeTitle(_: some UIView, _: UIViewController, _: UInt32) {}
