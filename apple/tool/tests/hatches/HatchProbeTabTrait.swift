import Foundation
import UIKit

@MainActor var accPrevRects: [CGRect] = []
@MainActor var accLayerObservedInCallback: [CGRect] = []
@MainActor var accNestedMountTarget: (SessionView, UInt32, UIView, CGRect)?
@MainActor var observedTraitStyles: [UIUserInterfaceStyle] = []
@MainActor var endHatchPlaceDuringDispose: (() -> Void)?

final class FrameReentryAccessoryView: UIView {
  var on320: (() -> Void)?
  override var frame: CGRect { didSet { fireIf320(frame.width) } }
  override var bounds: CGRect { didSet { fireIf320(bounds.width) } }
  override var center: CGPoint { didSet { if Int(center.x) == 160 { fireIf320(320) } } }
  private func fireIf320(_ width: CGFloat) {
    if Int(width) == 320, let hook = on320 {
      on320 = nil
      hook()
    }
  }
}

final class SceneContent: HatchSceneContentBase {
  weak var host: SessionView?
}

final class MockSceneContent: UIView {
  weak var host: SessionView?
  override func traitCollectionDidChange(_ previous: UITraitCollection?) {
    super.traitCollectionDidChange(previous)
    if previous?.userInterfaceStyle != traitCollection.userInterfaceStyle {
      host?.scheduleAppearanceRefresh()
    }
  }
}

final class TraitReentryView: UIView {
  var onTraitChange: (() -> Void)?
  override func traitCollectionDidChange(_ previous: UITraitCollection?) {
    super.traitCollectionDidChange(previous)
    if let hook = onTraitChange,
      traitCollection.hasDifferentColorAppearance(comparedTo: previous)
    {
      onTraitChange = nil
      hook()
    }
  }
}

@MainActor
func configureTabAccessorySession(
  _ session: SessionView, accId: UInt32, view: UIView, layer: CALayer,
  origin: CGPoint = .zero, size: CGSize = CGSize(width: 200, height: 44), hatch: String?
) {
  view.tag = Int(accId)
  session.addSubview(view)
  session.views[accId] = view
  session.layers[accId] = layer
  session.snapshot?.nodes[10] = ExactSceneNode(
    node: 10, generation: 1, kind: SceneKind.box.rawValue, flags: 0, x: 0, y: 0, width: 390,
    height: 844, children_offset: 0, children_count: 0)
  session.snapshot?.nodes[11] = ExactSceneNode(
    node: 11, generation: 1, kind: SceneKind.button.rawValue, flags: 0, x: 0, y: 0, width: 100,
    height: 44, children_offset: 0, children_count: 0)
  session.snapshot?.nodes[12] = ExactSceneNode(
    node: 12, generation: 1, kind: SceneKind.button.rawValue, flags: 0, x: 100, y: 0, width: 100,
    height: 44, children_offset: 0, children_count: 0)
  session.snapshot?.nodes[accId] = ExactSceneNode(
    node: accId, generation: 1, kind: SceneKind.box.rawValue, flags: 0, x: Float(origin.x),
    y: Float(origin.y), width: Float(size.width), height: Float(size.height), children_offset: 0,
    children_count: 0)
  session.snapshot?.childMap[10] = [11, 12]
  session.snapshot?.tabBars[10] = ExactSceneTabBar(
    node: 10, outlet: 99, accessory: accId, hidden: 0, selected_index: 0, item_count: 2,
    minimize: 0)
  session.snapshot?.tabBarItems[11] = ExactSceneTabBarItem(
    node: 11, bar: 10, ordinal: 0, flags: 1, spec_offset: 0, spec_count: 0)
  session.snapshot?.tabBarItems[12] = ExactSceneTabBarItem(
    node: 12, bar: 10, ordinal: 1, flags: 0, spec_offset: 0, spec_count: 0)
  session.snapshot?.set(.tabbaritem, 11, "4:Home0:0:")
  session.snapshot?.set(.tabbaritem, 12, "8:Settings0:0:")
  session.snapshot?.set(.hatch, accId, hatch)
}

@MainActor
func runTabBarAccessoryProbes() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect

  guard #available(iOS 26.0, *) else {
    fputs("FAIL: iOS 26+ runtime required for TabBarHost accessory verification\n", stderr)
    exit(2)
  }
  let expectedRot = CGAffineTransform(rotationAngle: .pi / 4)
  let sameTransform: (CGAffineTransform, CGAffineTransform) -> Bool = { a, b in
    abs(a.a - b.a) < 1e-4 && abs(a.b - b.b) < 1e-4
      && abs(a.c - b.c) < 1e-4 && abs(a.d - b.d) < 1e-4
  }

  // 1. Adoption with nonzero scene origin, rotation, wrapper resize, nested mount in callback,
  // unchanged-layout layer attachment, and ordering-only layer sizing.
  do {
    let sTab = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let acc = UIView()
    let accLayer = CALayer()
    configureTabAccessorySession(
      sTab, accId: 50, view: acc, layer: accLayer, origin: CGPoint(x: 12, y: 40),
      hatch: "acc-rot\0{\"v\":\"a\"}")
    accPrevRects.removeAll()
    let sceneInit = CGRect(x: 12, y: 40, width: 200, height: 44)
    withHatchApply(sTab) {
      withHatchFrame(sTab, 50, acc, sceneInit) { sTab.frameView(acc, sceneInit) }
      hatchFace(sTab, 50)
      sTab.syncTabBarHost()
    }
    let wrap = acc.superview!
    check(wrap !== sTab, "tab host must adopt accessory into wrapper")
    let adoptedRect = CGRect(origin: .zero, size: wrap.bounds.size)
    expect(
      ["A:update:acc-rot:50:1", "A:frame:acc-rot:50:0->\(Int(adoptedRect.width))"],
      "initial tab accessory adoption notifies once from zero origin")
    check(accPrevRects == [.zero], "first accessory callback prev rect: \(accPrevRects)")
    check(
      acc.bounds == adoptedRect && acc.center == CGPoint(x: adoptedRect.midX, y: adoptedRect.midY)
        && sameTransform(acc.transform, expectedRot) && accLayer.frame == adoptedRect,
      "adopted accessory geometry, rotation, and backing layer must match wrapper")

    sTab.layoutTabBarHost()
    expect([], "unchanged tab bar layout must skip redundant accessory notification")

    accLayerObservedInCallback.removeAll()
    let resizedRect = CGRect(x: 0, y: 0, width: 320, height: 48)
    let nextRect = CGRect(x: 0, y: 0, width: 280, height: 52)
    accNestedMountTarget = (sTab, 50, acc, CGRect(x: 18, y: 64, width: 280, height: 52))
    wrap.bounds = resizedRect
    sTab.layoutTabBarHost()
    expect(
      ["A:frame:acc-rot:50:\(Int(adoptedRect.width))->320", "A:frame:acc-rot:50:320->280"],
      "wrapper resize notifies once, then nested mount notifies once")
    check(
      accLayerObservedInCallback == [resizedRect],
      "backing layer must already be settled at 320 inside callback: \(accLayerObservedInCallback)")
    check(
      accPrevRects == [.zero, adoptedRect, resizedRect],
      "previous rects must follow 0 -> adopted -> 320: \(accPrevRects)")
    check(
      acc.bounds == nextRect && acc.center == CGPoint(x: 140, y: 26)
        && sameTransform(acc.transform, expectedRot) && accLayer.frame == nextRect,
      "outer wrapper resize must not overwrite nested 280 geometry or backing layer")

    wrap.bounds = nextRect
    sTab.frameView(acc, nextRect)
    let replacementLayer = CALayer()
    sTab.layers[50] = replacementLayer
    sTab.layoutTabBarHost()
    expect([], "unchanged layout attaches new backing layer with zero callbacks")
    check(
      replacementLayer.superlayer === wrap.layer && replacementLayer.frame == nextRect,
      "new backing layer must attach at settled bounds on unchanged layout")

    let orderingLayer = CALayer()
    sTab.layers[50] = orderingLayer
    check(
      sTab.mountTabBarAccessory(50, acc, CGRect(x: 18, y: 64, width: 999, height: 999), false),
      "ordering-only mountTabBarAccessory claims owned accessory")
    expect([], "ordering-only mount emits zero hatch callbacks")
    check(
      orderingLayer.superlayer === wrap.layer && orderingLayer.frame == nextRect,
      "ordering-only layer must use settled child bounds, not unframed scene size")
    sTab.dispose()
    expect(["A:end:acc-rot:50", "A:destroy"], "tab accessory session clean teardown")
  }

  // 2. Setter reentry on both untransformed (frame.didSet) and rotated (bounds/center.didSet)
  // accessories with controlled 200x44 starting size, verifying exact full previous rectangles.
  for rotated in [false, true] {
    let word = rotated ? "acc-rot" : "marker"
    let sSet = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let rInit = CGRect(x: 0, y: 0, width: 200, height: 44)
    let r280 = CGRect(x: 0, y: 0, width: 280, height: 52)
    let r300 = CGRect(x: 0, y: 0, width: 300, height: 52)
    let rAcc = FrameReentryAccessoryView(frame: rInit)
    let rLayer = CALayer()
    configureTabAccessorySession(
      sSet, accId: 51, view: rAcc, layer: rLayer, hatch: "\(word)\0{\"v\":\"a\"}")
    accPrevRects.removeAll()
    withHatchApply(sSet) {
      hatchFace(sSet, 51)
      sSet.syncTabBarHost()
    }
    let rAdopted = CGRect(origin: .zero, size: rAcc.superview!.bounds.size)
    expect(
      ["A:update:\(word):51:1", "A:frame:\(word):51:0->\(Int(rAdopted.width))"],
      "setter-reentry initial adoption (rotated=\(rotated))")
    check(accPrevRects == [.zero], "adoption prev rect is zero (rotated=\(rotated))")
    // Place explicitly at controlled 200x44 before testing 320 -> 280 -> 300 transitions.
    _ = sSet.mountTabBarAccessory(51, rAcc, rInit, true)
    expect(["A:frame:\(word):51:\(Int(rAdopted.width))->200"], "settle 200x44 (rotated=\(rotated))")
    let wantXform = rotated ? expectedRot : .identity
    rAcc.on320 = { _ = sSet.mountTabBarAccessory(51, rAcc, r280, true) }
    _ = sSet.mountTabBarAccessory(51, rAcc, CGRect(x: 0, y: 0, width: 320, height: 48), true)
    expect(
      ["A:frame:\(word):51:200->280"],
      "only winning 280 delivered on setter reentry (rotated=\(rotated))")
    check(
      rAcc.bounds == r280 && rAcc.center == CGPoint(x: 140, y: 26)
        && sameTransform(rAcc.transform, wantXform) && rLayer.frame == r280,
      "setter reentry settles bounds, center, transform, and layer at 280 (rotated=\(rotated))")
    _ = sSet.mountTabBarAccessory(51, rAcc, r300, true)
    expect(["A:frame:\(word):51:280->300"], "next callback sees previous 280 (rotated=\(rotated))")
    check(
      accPrevRects == [.zero, rAdopted, rInit, r280],
      "full previous rects (rotated=\(rotated)): \(accPrevRects)")
    sSet.dispose()
    expect(["A:end:\(word):51", "A:destroy"], "setter-reentry teardown (rotated=\(rotated))")
  }

  // 3. Setter reentry requesting 280 followed by a binding switch before unwind:
  // child and layer must still settle at 280x52, while B suppresses A's frame and starts at prev zero.
  do {
    let sSw = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let r280 = CGRect(x: 0, y: 0, width: 280, height: 52)
    let r300 = CGRect(x: 0, y: 0, width: 300, height: 52)
    let swAcc = FrameReentryAccessoryView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    let swLayer = CALayer()
    configureTabAccessorySession(
      sSw, accId: 51, view: swAcc, layer: swLayer, hatch: "marker\0{\"v\":\"a\"}")
    withHatchApply(sSw) {
      hatchFace(sSw, 51)
      sSw.syncTabBarHost()
    }
    _ = HatchProbeMain.takeEvents()
    swAcc.on320 = {
      _ = sSw.mountTabBarAccessory(51, swAcc, r280, true)
      sameNameUsesAlternate = true
      sSw.snapshot?.set(.hatch, 51, "switch-mod\0{\"v\":\"rep\"}")
      hatchFace(sSw, 51)
    }
    _ = sSw.mountTabBarAccessory(51, swAcc, CGRect(x: 0, y: 0, width: 320, height: 48), true)
    expect(
      ["A:end:marker:51", "B:update:switch-mod:51"],
      "binding switch during setter reentry suppresses stale frame")
    check(
      swAcc.bounds == r280 && swAcc.center == CGPoint(x: 140, y: 26) && swLayer.frame == r280,
      "binding switch must not cancel child's latest 280x52 resize or backing layer")
    _ = sSw.mountTabBarAccessory(51, swAcc, r300, true)
    expect(["B:frame:switch-mod:51:0->300"], "incoming provider starts from zero previous rect")
    sSw.dispose()
    let swDone = HatchProbeMain.takeEvents()
    check(
      swDone.first == "B:end:switch-mod:51"
        && Array(swDone.dropFirst()).sorted() == ["A:destroy", "B:destroy"],
      "setter-switch teardown: \(swDone)")
  }

  // 4. Setter calls dispose() and endHatch requests a same-view placement capturing a weak sentinel:
  // neither the sentinel nor the disposed SessionView may be retained after unwind.
  do {
    weak var weakDisposedSession: SessionView?
    weak var weakTeardownSentinel: FrameSentinel?
    autoreleasepool {
      let sDisp = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
      weakDisposedSession = sDisp
      let dAcc = FrameReentryAccessoryView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
      let dLayer = CALayer()
      configureTabAccessorySession(
        sDisp, accId: 51, view: dAcc, layer: dLayer, hatch: "marker\0{\"v\":\"a\"}")
      withHatchApply(sDisp) {
        hatchFace(sDisp, 51)
        sDisp.syncTabBarHost()
      }
      _ = HatchProbeMain.takeEvents()
      let sentinel = FrameSentinel("teardown-placement")
      weakTeardownSentinel = sentinel
      endHatchPlaceDuringDispose = {
        let r280 = CGRect(x: 0, y: 0, width: 280, height: 52)
        withHatchFrame(sDisp, 51, dAcc, r280) {
          _ = sentinel.label
          sDisp.frameView(dAcc, r280)
        }
      }
      dAcc.on320 = { sDisp.dispose() }
      _ = sDisp.mountTabBarAccessory(51, dAcc, CGRect(x: 0, y: 0, width: 320, height: 48), true)
      endHatchPlaceDuringDispose = nil
      expect(
        ["A:end:marker:51", "A:destroy"],
        "dispose during setter ends once, destroys once, and delivers no late frame")
    }
    check(
      weakTeardownSentinel == nil,
      "placement queued during teardown must release captured sentinel on unwind")
    check(
      weakDisposedSession == nil,
      "placement queued during teardown must not retain disposed SessionView")
  }
}

@MainActor
func runAppearanceAndRouteTraitProbes() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect

  guard #available(iOS 17.0, *) else { return }
  for syncMode in [false, true] {
    let parent = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    let sTrait = SessionView(frame: parent.bounds)
    sTrait.syncTraitRefresh = syncMode
    let tChild = TraitReentryView(frame: parent.bounds)
    tChild.tag = 60
    parent.addSubview(sTrait)
    sTrait.addSubview(tChild)
    sTrait.views[60] = tChild
    parent.traitOverrides.userInterfaceStyle = .light
    parent.updateTraitsIfNeeded()
    parent.layoutIfNeeded()
    sTrait.snapshot?.set(.hatch, 60, "trait-probe\0{\"v\":\"a\"}")
    observedTraitStyles.removeAll()
    hatchFace(sTrait, 60)
    expect(["A:update:trait-probe:60:1"], "mount trait-probe (sync=\(syncMode))")
    check(observedTraitStyles == [.light], "initial mount observes .light: \(observedTraitStyles)")
    observedTraitStyles.removeAll()
    parent.traitOverrides.userInterfaceStyle = .dark
    parent.updateTraitsIfNeeded()
    sTrait.layoutIfNeeded()
    expect(
      ["A:update:trait-probe:60:1"], "inherited dark refresh delivers once (sync=\(syncMode))")
    check(
      observedTraitStyles == [.dark] && tChild.traitCollection.userInterfaceStyle == .dark,
      "provider must see settled .dark traits (sync=\(syncMode)): \(observedTraitStyles)")
    tChild.onTraitChange = { retireHatch(sTrait, tChild) }
    observedTraitStyles.removeAll()
    parent.traitOverrides.userInterfaceStyle = .light
    parent.updateTraitsIfNeeded()
    sTrait.layoutIfNeeded()
    expect(["A:end:trait-probe:60"], "retire during updateTraitsIfNeeded suppresses stale refresh")
    check(observedTraitStyles.isEmpty, "retired view must not receive updateHatch after reentry")
    sTrait.dispose()
    expect(["A:destroy"], "trait session clean teardown (sync=\(syncMode))")
  }

  // Late route/sheet override release through production Applier.swift scheduleAppearanceRefresh()
  // (scoped) AND production HatchHost.swift HatchSceneContentBase (unscoped).
  for unscoped in [false, true] {
    let win = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    let sRoute = SessionView(frame: win.bounds)
    let routeBox: UIView
    if unscoped {
      let sc = SceneContent(frame: win.bounds)
      sc.host = sRoute
      routeBox = sc
    } else {
      let sc = MockSceneContent(frame: win.bounds)
      sc.host = sRoute
      routeBox = sc
    }
    let rChild = UIView(frame: win.bounds)
    rChild.tag = 61
    win.addSubview(sRoute)
    sRoute.addSubview(routeBox)
    routeBox.addSubview(rChild)
    sRoute.views[61] = rChild
    win.traitOverrides.userInterfaceStyle = .light
    routeBox.overrideUserInterfaceStyle = .light
    win.updateTraitsIfNeeded()
    win.layoutIfNeeded()
    sRoute.snapshot?.set(.hatch, 61, "trait-probe\0{\"v\":\"a\"}")
    observedTraitStyles.removeAll()
    hatchFace(sRoute, 61)
    expect(
      ["A:update:trait-probe:61:1"], "mount routed child pinned to light (unscoped=\(unscoped))")
    observedTraitStyles.removeAll()
    win.traitOverrides.userInterfaceStyle = .dark
    win.updateTraitsIfNeeded()
    sRoute.layoutIfNeeded()
    expect(
      ["A:update:trait-probe:61:1"],
      "session dark refresh sees pinned light route (unscoped=\(unscoped))")
    check(
      observedTraitStyles == [.light], "pinned route still observes .light (unscoped=\(unscoped))")
    observedTraitStyles.removeAll()
    routeBox.overrideUserInterfaceStyle = .unspecified
    routeBox.updateTraitsIfNeeded()
    sRoute.layoutIfNeeded()
    let label =
      unscoped
      ? "released unscoped route override updates provider once"
      : "released route override updates provider once"
    expect(["A:update:trait-probe:61:1"], label)
    check(
      observedTraitStyles == [.dark] && rChild.traitCollection.userInterfaceStyle == .dark,
      "released route provider must observe .dark (unscoped=\(unscoped)): \(observedTraitStyles)")
    // Force a second layout pass to verify coalescing emits zero callbacks when unchanged.
    sRoute.setNeedsLayout()
    sRoute.layoutIfNeeded()
    expect(
      [], "forced unchanged layout after route release emits zero callbacks (unscoped=\(unscoped))")
    sRoute.dispose()
    expect(
      ["A:end:trait-probe:61", "A:destroy"],
      "route trait session clean teardown (unscoped=\(unscoped))")
  }
}
