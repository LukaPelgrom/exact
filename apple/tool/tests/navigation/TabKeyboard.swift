import UIKit

// Shortens a session to the top of a docked keyboard, as ScreenController does. The tab bar must
// stay where it was, and the page and its content must end at the keyboard.
@main
@MainActor
struct TabKeyboardMain {
  static func main() {
    let window = UIWindow(frame: UIScreen.main.bounds)
    let owner = UIViewController()
    window.rootViewController = owner
    window.isHidden = false
    // A device without a home indicator has no bottom inset of its own.
    owner.additionalSafeAreaInsets.bottom = 20
    let root = owner.view!
    let floor = root.bounds.maxY
    let toolbar = root.safeAreaLayoutGuide.layoutFrame.maxY - 16
    var failures: [String] = []

    func run(
      _ name: String, cover: Bool = false, owners: Bool = false, inner: Bool = false,
      open: Bool = false, _ rest: CGRect
    ) {
      ownerViewport = owners
      let session = SessionView(frame: rest)
      defer {
        session.detachTabBarHost()
        session.removeFromSuperview()
      }
      session.owner = owner
      session.viewportCover = cover
      root.addSubview(session)
      let mount = inner ? UIView(frame: session.bounds) : session
      if inner {
        session.addSubview(mount)
        session.outletMount = mount
      }
      let nav = UINavigationController(rootViewController: UIViewController())
      nav.setNavigationBarHidden(true, animated: false)
      session.navigation[10] = nav
      mount.addSubview(nav.view)
      let scene = Snapshot()
      scene.all = [1, 10, 2, 3, 4]
      scene.parents = [1: -1, 10: 1, 2: 1, 3: 2, 4: 2]
      scene.kids = [1: [10, 2], 2: [3, 4]]
      scene.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 0, hidden: 0, accessory: 0)
      for id: UInt32 in [3, 4] {
        scene.itemRows[id] = ExactSceneTabBarItem(
          node: id, bar: 2, ordinal: id - 3, flags: id == 3 ? 1 : 0)
        scene.sideTexts.texts[UInt64(id)] = "4:Page5:house0:"
      }
      session.snapshot = scene
      if open {
        keyboardTop = floor - 300
        session.frame.size.height = floor - 300 - rest.minY
      }
      session.syncTabBarHost()
      let tabs = owner.children.compactMap { $0 as? UITabBarController }.first!

      func bottom(of view: UIView) -> CGFloat { view.convert(view.bounds, to: root).maxY }
      func content() -> CGFloat {
        session.convert(session.tabBarContentRect()!, to: root).maxY
      }
      func settle(_ top: CGFloat?) {
        keyboardTop = top
        session.frame = rest
        if let top { session.frame.size.height = top - rest.minY }
        session.layoutTabBarHost()
        root.layoutIfNeeded()
      }
      func expect(_ value: CGFloat, _ wanted: CGFloat, _ what: String) {
        if abs(value - wanted) > 0.5 { failures.append("\(name): \(what) \(value), not \(wanted)") }
      }
      let page = nav.topViewController!.view!
      if inner {
        // Tabs inside another view keep the size that the scene gives that view.
        for keyboard in [floor - 300, toolbar, nil] {
          settle(keyboard)
          for (y, height) in [(0, 400), (0, 350), (50, 350)] as [(CGFloat, CGFloat)] {
            mount.frame = CGRect(x: 0, y: y, width: rest.width, height: height)
            session.layoutTabBarHost()
            root.layoutIfNeeded()
            expect(bottom(of: tabs.view), rest.minY + y + height, "the inner tabs end at")
            expect(bottom(of: nav.view), rest.minY + y + height, "the inner page ends at")
          }
        }
        return
      }
      if open {
        root.layoutIfNeeded()
        expect(bottom(of: tabs.view), rest.maxY, "mounted behind the keyboard the tabs end at")
        expect(bottom(of: page), floor - 300, "mounted above the keyboard the page ends at")
      }
      settle(nil)
      let bar = bottom(of: tabs.tabBar)
      let pageEnd = bottom(of: page)
      let clear = content()
      let hidden = UINavigationController(rootViewController: UIViewController())
      var slots = tabs.viewControllers ?? []
      if #available(iOS 18.0, *), slots.isEmpty { slots = tabs.tabs.compactMap(\.viewController) }
      let slot = slots[1]
      slot.addChild(hidden)
      slot.view.addSubview(hidden.view)
      hidden.view.frame = slot.view.bounds
      settle(floor - 300)
      expect(bottom(of: tabs.tabBar), bar, "behind the keyboard the bar ends at")
      expect(bottom(of: page), floor - 300, "above the keyboard the page ends at")
      expect(content(), floor - 300, "above the keyboard the content ends at")
      session.splitCounts[10] = 2
      expect(content(), floor - 300, "above the keyboard the columns end at")
      let shown = nav.view.superview!.bounds.height - nav.view.frame.height
      func hiddenTab(_ when: String) {
        expect(
          slot.view.bounds.height - hidden.view.frame.height, shown, "\(when) a hidden tab gives up"
        )
      }
      hiddenTab("beside a page")
      hidden.view.frame = slot.view.bounds
      session.layoutTabBarHost()
      hiddenTab("beside columns")
      session.splitCounts[10] = nil
      var resizes = 0
      let watch = nav.view.observe(\.frame) { _, _ in resizes += 1 }
      session.syncTabBarHost()
      watch.invalidate()
      expect(CGFloat(resizes), 0, "times a sync resized the page")
      // The window can change size with the keyboard open, as in rotation.
      let window = root.frame
      for wider: CGFloat in [0, 100] {
        root.frame.size.height += 60
        root.frame.size.width += wider
        keyboardTop! += 60
        session.frame.size.height += 60
        session.frame.size.width += wider
        session.layoutTabBarHost()
        root.layoutIfNeeded()
        expect(bottom(of: tabs.view), rest.maxY + root.frame.maxY - floor, "resized tabs end at")
        expect(bottom(of: page), keyboardTop!, "above the keyboard a resized page ends at")
      }
      root.frame = window
      // A hardware keyboard's toolbar is shorter than an iPhone's bar, so the bar still limits the
      // content. An iPad's bar is not over the content.
      settle(toolbar)
      expect(bottom(of: tabs.tabBar), bar, "behind the toolbar the bar ends at")
      if !cover { expect(content(), min(clear, toolbar), "above the toolbar the content ends at") }
      settle(floor - 300)
      settle(nil)
      expect(bottom(of: tabs.tabBar), bar, "after dismissal the bar ends at")
      expect(bottom(of: page), pageEnd, "after dismissal the page ends at")
      // A first visit prepares the stack of its tab before UIKit selects that tab.
      hidden.willMove(toParent: nil)
      hidden.view.removeFromSuperview()
      hidden.removeFromParent()
      settle(floor - 300)
      scene.tabBarRow = ExactSceneTabBar(
        node: 2, outlet: 10, selected_index: 1, hidden: 0, accessory: 0)
      prepareTabStack(
        session, 10,
        [ExactSceneEntry(visit: 2, node: 20, outlet: 10, presented_stack: 1, column: 0)])
      let first = session.navigation[10]!
      if first.parent !== slot { failures.append("\(name): the first visit has no stack") }
      expect(slot.view.bounds.height - first.view.frame.height, shown, "a first visit gives up")
      session.splitCounts[10] = 2
      session.columnWidth = 150
      session.layoutTabBarHost()
      expect(first.view.frame.width, 150, "before its tab is selected a column is as wide as")
    }
    run("inset", root.safeAreaLayoutGuide.layoutFrame)
    run("cover", cover: true, root.bounds)
    run("owners", owners: true, root.bounds)
    run("open", open: true, root.safeAreaLayoutGuide.layoutFrame)
    run("inner", inner: true, root.safeAreaLayoutGuide.layoutFrame)
    if failures.isEmpty {
      print("TAB_KEYBOARD_PASSED")
      exit(0)
    }
    for failure in failures { fputs("FAIL: \(failure)\n", stderr) }
    exit(2)
  }
}
