import ObjectiveC
import UIKit

private func inheritShadowKeyframes(_: some CALayer, _: CALayer) {}

/// Session-owned outer and inset shadows (LLP 1258.003 D2).
@MainActor final class BoxShadowHost {
  private struct Carriers {
    var outer = [CALayer](), inset = [CALayer]()
    weak var owner: UIView?
    var unregister: (() -> Void)?
    var dynamic = false, dark = false
    var wire: String?
    var outerSpecs = [ShadowLayer](), insetSpecs = [ShadowLayer]()
    var size = CGSize(width: -1, height: -1)
    var baseCorner: CGFloat = -1

    @MainActor mutating func paint(for view: UIView, wireChanged: Bool = false) {
      let isDark = view.traitCollection.userInterfaceStyle == .dark
      guard wireChanged || dark != isDark else { return }
      dark = isDark
      func apply(_ layer: CALayer, _ spec: ShadowLayer) {
        let rgba = isDark ? spec.darkRgba : spec.lightRgba
        layer.shadowColor = CGColor(
          srgbRed: CGFloat((rgba >> 24) & 255) / 255, green: CGFloat((rgba >> 16) & 255) / 255,
          blue: CGFloat((rgba >> 8) & 255) / 255, alpha: 1)
        layer.shadowOpacity = Float(rgba & 255) / 255
        if wireChanged {
          layer.shadowOffset = CGSize(width: CGFloat(spec.offsetX), height: CGFloat(spec.offsetY))
          layer.shadowRadius = CGFloat(max(0, spec.blur)) * 0.5
        }
      }
      for (layer, spec) in zip(outer, outerSpecs.reversed()) { apply(layer, spec) }
      for (layer, spec) in zip(inset, insetSpecs) { apply(layer, spec) }
    }
  }

  private var entries: [UInt32: Carriers] = [:]
  private static let token = NSObject()
  private static let key = UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())

  static func attached(to view: SessionView) -> BoxShadowHost? {
    objc_getAssociatedObject(view, key) as? BoxShadowHost
  }
  static func ensure(on view: SessionView) -> BoxShadowHost {
    if let existing = attached(to: view) { return existing }
    let host = BoxShadowHost()
    objc_setAssociatedObject(view, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }
  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    for id in Array(host.entries.keys) { host.retire(id) }
    objc_setAssociatedObject(view, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  fileprivate func sync(_ id: UInt32, on session: SessionView, snapshot: Snapshot) {
    guard let node = snapshot.node(id) else { return retire(id) }
    let wire = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.boxshadow.rawValue, UInt64(id), $0)
    }
    var entry = entries[id] ?? Carriers()
    let (targetView, paintLayer) = (session.views[id], session.independentPaint(id))
    let targetHostLayer = paintLayer ?? targetView?.layer
    let wireChanged = entry.wire != wire
    if wireChanged {
      guard let parsed = ShadowWire.decode(wire), !parsed.isEmpty else { return retire(id) }
      entry.wire = wire
      entry.dynamic = parsed.contains { $0.lightRgba != $0.darkRgba }
      entry.outerSpecs = parsed.filter { !$0.inset }
      entry.insetSpecs = parsed.filter(\.inset)
      func resize(_ layers: inout [CALayer], count: Int, inset: Bool) {
        while layers.count > count { layers.removeLast().removeFromSuperlayer() }
        while layers.count < count {
          let layer = CALayer()
          suppressLayerActions(layer)
          if inset {
            layer.masksToBounds = true
            layer.cornerCurve = .continuous
          } else if let owner = targetHostLayer {
            layer.opacity = owner.opacity
            inheritShadowKeyframes(owner, layer)
            if let fade = owner.animation(forKey: "exact.opacity") {
              layer.add(fade, forKey: "exact.opacity")
            }
          }
          layers.append(layer)
        }
      }
      resize(&entry.outer, count: entry.outerSpecs.count, inset: false)
      resize(&entry.inset, count: entry.insetSpecs.count, inset: true)
    }

    let placement = session.placement(id)
    let frame = placement?.1 ?? node.frame
    let owner = targetView ?? placement?.0 ?? session
    entry.paint(for: owner, wireChanged: wireChanged)
    // UIKit can deliver an inherited scheme after the scene and scope walks have finished.
    let observed = entry.dynamic ? owner : nil
    if entry.owner !== observed {
      entry.unregister?()
      entry.owner = observed
      entry.unregister = observed.map { observeAppearance(of: $0, id: id) }
    }
    let paint: ExactScenePaint? = snapshot.row(id, .paint)
    let baseCorner =
      paint.map {
        CGFloat(max(0, $0.top_left_x, $0.top_right_x, $0.bottom_right_x, $0.bottom_left_x))
      } ?? 0
    let sizeChanged = wireChanged || entry.size != frame.size
    let geometryChanged = sizeChanged || entry.baseCorner != baseCorner
    let (z, transform) = (targetHostLayer?.zPosition ?? 0, targetHostLayer?.transform)
    let anchor = paintLayer?.superlayer == nil ? targetView?.layer : paintLayer

    // Render outer layers in reverse authored order so layer 0 paints topmost behind the box.
    for (layer, spec) in zip(entry.outer, entry.outerSpecs.reversed()) {
      session.frameLayer(layer, frame)
      if let transform, !CATransform3DEqualToTransform(layer.transform, transform) {
        layer.transform = transform
      }
      if layer.zPosition != z { layer.zPosition = z }
      if geometryChanged {
        let spread = CGFloat(spec.spread)
        let shadowBounds = CGRect(origin: .zero, size: frame.size).insetBy(dx: -spread, dy: -spread)
        let corner = Self.clampedCorner(baseCorner, shadowBounds.size, spread)
        layer.shadowPath =
          corner <= 0 && shadowBounds.width > 0 && shadowBounds.height > 0
          ? CGPath(rect: shadowBounds, transform: nil)
          : UIBezierPath(roundedRect: shadowBounds, cornerRadius: corner).cgPath
      }
      if let anchor, let parent = anchor.superlayer {
        session.placeLayer(layer, below: anchor, in: parent)
      } else if let target = placement?.0, layer.superlayer !== target.layer {
        target.layer.insertSublayer(layer, at: 0)
      }
    }

    // Keep inset carriers in authored order so the first inset paints on top, even after reuse.
    if let hostLayer = groupedPaint(session, id) ? session.layers[id] : targetHostLayer,
      !entry.insetSpecs.isEmpty
    {
      let localBounds = CGRect(origin: .zero, size: frame.size)
      let clampedBase = Self.clampedCorner(baseCorner, localBounds.size, 0)
      for (layer, spec) in zip(entry.inset, entry.insetSpecs) {
        let mounting = layer.superlayer == nil
        if sizeChanged || mounting { layer.frame = localBounds }
        if geometryChanged || mounting {
          layer.cornerRadius = clampedBase
          let spread = CGFloat(spec.spread)
          let pad = max(CGFloat(spec.blur) * 2 + abs(spread) + 16, 32)
          let outerRect = localBounds.insetBy(
            dx: -pad - abs(CGFloat(spec.offsetX)), dy: -pad - abs(CGFloat(spec.offsetY)))
          let cutoutRect = localBounds.insetBy(dx: spread, dy: spread)
          // Only cast the shadow: Core Animation uses nonzero winding for shadowPath.
          let path = UIBezierPath(rect: outerRect)
          if !cutoutRect.isEmpty {
            let corner = max(
              0, min(clampedBase - spread, min(cutoutRect.width, cutoutRect.height) * 0.5))
            path.append(UIBezierPath(roundedRect: cutoutRect, cornerRadius: corner).reversing())
          }
          layer.shadowPath = path.cgPath
        }
        if layer.superlayer !== hostLayer { hostLayer.insertSublayer(layer, at: 0) }
      }
    } else {
      for l in entry.inset { l.removeFromSuperlayer() }
    }

    (entry.size, entry.baseCorner) = (frame.size, baseCorner)
    entries[id] = entry
  }

  func outerLayers(for id: UInt32) -> [CALayer] { entries[id]?.outer ?? [] }
  func retire(_ id: UInt32) {
    guard !entries.isEmpty, let entry = entries.removeValue(forKey: id) else { return }
    entry.unregister?()
    for l in entry.outer { l.removeFromSuperlayer() }
    for l in entry.inset { l.removeFromSuperlayer() }
  }

  func refreshAppearance(on session: SessionView) {
    for id in Array(entries.keys) {
      if session.snapshot?.row(id, .boxshadow) as ExactSceneBoxShadow? == nil {
        retire(id)
      } else if let owner = entries[id]?.owner {
        entries[id]?.paint(for: owner)
      }
    }
  }

  fileprivate func refreshAppearance(_ id: UInt32) {
    if #available(iOS 17, *) { entries[id]?.owner?.updateTraitsIfNeeded() }
  }

  // Before iOS 17 the observer inherits its owner's scheme. Only repaint the
  // shadows sharing this owner when UIKit delivers the new traits.
  private final class AppearanceObserver: UIView {
    weak var host: BoxShadowHost?
    var ids = Set<UInt32>()

    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
      super.traitCollectionDidChange(previous)
      guard previous?.userInterfaceStyle != traitCollection.userInterfaceStyle else { return }
      for id in ids { host?.entries[id]?.paint(for: self) }
    }
  }

  private func observeAppearance(of owner: UIView, id: UInt32) -> () -> Void {
    if #available(iOS 17, *) {
      let token = owner.registerForTraitChanges([UITraitUserInterfaceStyle.self]) {
        [weak self] (view: UIView, _) in
        guard self?.entries[id]?.owner === view else { return }
        self?.entries[id]?.paint(for: view)
      }
      return { [weak owner] in owner?.unregisterForTraitChanges(token) }
    }
    let observer =
      owner.subviews.lazy.compactMap { $0 as? AppearanceObserver }.first { $0.host === self }
      ?? AppearanceObserver()
    if observer.ids.isEmpty {
      observer.host = self
      observer.isHidden = true
      observer.isUserInteractionEnabled = false
      owner.addSubview(observer)
    }
    observer.ids.insert(id)
    return { [weak observer] in
      guard let observer else { return }
      observer.ids.remove(id)
      if observer.ids.isEmpty { observer.removeFromSuperview() }
    }
  }

  private static func clampedCorner(_ base: CGFloat, _ size: CGSize, _ spread: CGFloat) -> CGFloat {
    base <= 0 ? 0 : min(max(0, base + spread), min(size.width, size.height) * 0.5)
  }
}

// The scope walk reaches shadow owners without a scoped paint layer.
@MainActor func refreshScopedShadow(_ session: SessionView, _ id: UInt32) {
  BoxShadowHost.attached(to: session)?.refreshAppearance(id)
}

extension SessionView {
  func syncBoxShadow(_ id: UInt32) {
    guard let snapshot, snapshot.row(id, .boxshadow) as ExactSceneBoxShadow? != nil else {
      return retireBoxShadow(id)
    }
    BoxShadowHost.ensure(on: self).sync(id, on: self, snapshot: snapshot)
  }
  func retireBoxShadow(_ id: UInt32) { BoxShadowHost.attached(to: self)?.retire(id) }
  func refreshBoxShadowAppearance() {
    BoxShadowHost.attached(to: self)?.refreshAppearance(on: self)
  }
  func syncBoxShadowTransform(_ id: UInt32, _ transform: CATransform3D) {
    guard let host = BoxShadowHost.attached(to: self) else { return }
    for layer in host.outerLayers(for: id) { layer.transform = transform }
  }
  func detachBoxShadowHost() { BoxShadowHost.detach(from: self) }
}
