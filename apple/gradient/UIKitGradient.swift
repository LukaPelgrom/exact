import UIKit

// A mount can precede trait propagation. Forcing an update here reenters the host's style pass.
@MainActor func gradientIsDark(_ view: UIView) -> Bool {
  // Before iOS 17 ordinary view overrides did not cross controller boundaries.
  guard #available(iOS 17, *) else { return view.traitCollection.userInterfaceStyle == .dark }
  let scheme = UITraitUserInterfaceStyle.self
  var root = view
  for ancestor in sequence(first: view, next: \.superview) {
    root = ancestor
    if ancestor.traitOverrides.contains(scheme) {
      return ancestor.traitOverrides.userInterfaceStyle == .dark
    }
    let local = ancestor.overrideUserInterfaceStyle
    if local != .unspecified { return local == .dark }
    guard let controller = ancestor.next as? UIViewController else { continue }
    if controller.traitOverrides.contains(scheme) {
      return controller.traitOverrides.userInterfaceStyle == .dark
    }
    let inherited = controller.parent?.overrideTraitCollection(forChild: controller)
    if let style = inherited?.userInterfaceStyle, style != .unspecified { return style == .dark }
    let style = controller.overrideUserInterfaceStyle
    if style != .unspecified { return style == .dark }
    if controller.presentingViewController != nil && controller.parent == nil {
      // UIKit resolves presentation overrides differently when a sheet has its own window.
      let overridden = controller.presentationController?.traitOverrides.contains(scheme)
      if overridden != true { root = ancestor.window ?? ancestor }
      break
    }
  }
  return root.traitCollection.userInterfaceStyle == .dark
}

@MainActor func syncGradient(_ host: SessionView, _ id: UInt32, _ snapshot: Snapshot) {
  guard let view = host.views[id] else { return }
  NativeGradient.configure(view, snapshot, id)
  guard let gradient = NativeGradient.current(view) else { return }
  let owner = host.layers[id] ?? view.layer
  gradient.paint(
    owner, dark: gradientIsDark(view),
    bounds: owner === view.layer ? host.paintBounds(id, view) : owner.bounds)
}

@MainActor func resetGradient(_ view: UIView) { NativeGradient.clear(view) }

@MainActor func refreshGradient(_ view: UIView) {
  NativeGradient.current(view)?.refresh(dark: gradientIsDark(view))
}

@MainActor func refreshGradientForTraits(_ view: UIView) {
  NativeGradient.current(view)?.refresh(dark: view.traitCollection.userInterfaceStyle == .dark)
}
