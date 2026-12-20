import ObjectiveC
import UIKit

// A layer holds a resolved colour. This marker hears UIKit dim and restore the view's tint.
@MainActor private final class AccentMarker: UIView {
  private static let key = unsafeBitCast(AccentMarker.self, to: UnsafeRawPointer.self)

  private weak var host: SessionView?
  private weak var owner: UIView?
  var painted = UIView.TintAdjustmentMode.normal

  static func ensure(in view: UIView, _ host: SessionView) -> AccentMarker {
    let held = objc_getAssociatedObject(view, key) as? AccentMarker
    let marker = held ?? AccentMarker(frame: .zero)
    if held == nil {
      (marker.host, marker.owner) = (host, view)
      (marker.isUserInteractionEnabled, marker.accessibilityElementsHidden) = (false, true)
      objc_setAssociatedObject(view, key, marker, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    }
    // Glass can move the marker into its content view and detach it on reuse.
    if !marker.isDescendant(of: view) {
      marker.painted = view.tintAdjustmentMode
      ((view as? UIVisualEffectView)?.contentView ?? view).insertSubview(marker, at: 0)
    }
    return marker
  }

  static func clear(_ view: UIView) {
    guard let marker = objc_getAssociatedObject(view, key) as? AccentMarker else { return }
    objc_setAssociatedObject(view, key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    marker.removeFromSuperview()
  }

  override func tintColorDidChange() {
    super.tintColorDidChange()
    repaint()
  }

  // A view can join a hierarchy that a presentation already dims.
  override func didMoveToWindow() {
    super.didMoveToWindow()
    repaint()
  }

  private func repaint() {
    guard window != nil, tintAdjustmentMode != painted, let host, let owner else { return }
    let id = UInt32(truncatingIfNeeded: owner.tag)
    // Removing a recycled marker while UIKit walks the subviews would mutate that walk.
    guard host.views[id] === owner, accentMask(host, id) != 0 else { return }
    host.style(id)
  }
}

@MainActor private func accentMask(_ host: SessionView, _ id: UInt32) -> UInt32 {
  let row: ExactSceneBorderPattern? = host.snapshot?.row(id, .borderpattern)
  return row?.accentMask ?? 0
}

@MainActor func clearAccent(_ host: SessionView, _ id: UInt32) {
  if let view = host.views[id] { AccentMarker.clear(view) }
}

@MainActor func dimAccent(_ host: SessionView, _ id: UInt32, _ paint: inout ExactScenePaint) {
  guard let view = host.views[id] else { return }
  let mask = accentMask(host, id)
  guard mask != 0 else { return AccentMarker.clear(view) }
  let marker = AccentMarker.ensure(in: view, host)
  marker.painted = marker.tintAdjustmentMode
  guard marker.painted == .dimmed else { return }
  // Let UIKit dim themed colours just as it dims a control.
  let probe = UIView()
  probe.tintAdjustmentMode = .dimmed
  func dimmedTint(_ rgba: UInt32) -> UInt32 {
    probe.tintColor = host.packedColour(rgba, rgba)
    var (red, green, blue, alpha) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
    guard probe.tintColor.getRed(&red, green: &green, blue: &blue, alpha: &alpha) else {
      return rgba
    }
    let byte = { (part: CGFloat) in UInt32((min(max(part, 0), 1) * 255).rounded()) }
    return byte(red) << 24 | byte(green) << 16 | byte(blue) << 8 | byte(alpha)
  }
  typealias Ink = WritableKeyPath<ExactScenePaint, UInt32>
  let pairs: [(Ink, Ink)] = [
    (\.background_light, \.background_dark), (\.top_light, \.top_dark),
    (\.right_light, \.right_dark), (\.bottom_light, \.bottom_dark), (\.left_light, \.left_dark),
  ]
  for (bit, (light, dark)) in pairs.enumerated() where mask & (1 << bit) != 0 {
    paint[keyPath: light] = dimmedTint(paint[keyPath: light])
    paint[keyPath: dark] = dimmedTint(paint[keyPath: dark])
  }
}
