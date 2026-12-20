import UIKit

extension SessionView {
  func checkGradient(_ s: Snapshot, _ check: (Bool, String) -> Void) {
    final class Parent: UIView {
      var changes = 0
      override func traitCollectionDidChange(_ previous: UITraitCollection?) {
        super.traitCollectionDidChange(previous)
        changes += 1
      }
    }
    let id: UInt32 = 89
    let initial = CGRect(x: 12, y: 8, width: 64, height: 80)
    let box = SceneBox(frame: .zero)
    let stale = fault == "stale-gradient"
    s.add(id, parent: -1, kind: .box, flags: 0, frame: stale ? box.frame : initial)
    views[id] = box
    let parent = Parent(frame: initial)
    let wrapper = UIView(frame: parent.bounds)
    addSubview(parent)
    parent.addSubview(wrapper)
    wrapper.addSubview(box)
    defer {
      views.removeValue(forKey: id)
      parent.removeFromSuperview()
    }
    var row = ExactSceneLinearGradient()
    row.node = id
    row.start_x = 0.5
    row.end_x = 0.5
    row.start_y = 1
    row.light.count = 3
    row.light.stops.0 = ExactSceneGradientStop(at: 0, rgba: 204)
    row.light.stops.1 = ExactSceneGradientStop(at: 0.5, rgba: 0)
    row.light.stops.2 = ExactSceneGradientStop(at: 1, rgba: 0)
    row.dark = row.light
    row.dark.stops.0.rgba = 0x1819_1bff
    s.gradient = row
    parent.overrideUserInterfaceStyle = .light
    style(id)
    guard let gradient = box.layer.sublayers?.first as? CAGradientLayer else {
      check(false, "missing gradient layer")
      return
    }
    box.frame = initial
    check(
      gradient.frame == box.bounds && gradient.startPoint.y == 1 && gradient.endPoint.y == 0,
      "the gradient reversed or missed the box")
    check(gradient.locations == [0, 0.5, 1], "the transparent half lost its stop")
    let colors = gradient.colors as? [CGColor]
    check(
      abs((colors?.first?.alpha ?? 0) - 0.8) < 0.01 && colors?.last?.alpha == 0,
      "the alpha ramp changed")
    parent.overrideUserInterfaceStyle = .dark
    if #available(iOS 17, *) {
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
    }
    check(box.traitCollection.userInterfaceStyle == .dark, "the box did not inherit dark mode")
    let dark = CGColor(srgbRed: 24.0 / 255, green: 25.0 / 255, blue: 27.0 / 255, alpha: 1)
    check((gradient.colors as? [CGColor])?.first == dark, "the gradient missed the dark sRGB stop")
    let wider = CGRect(x: 14, y: 11, width: 120, height: 88)
    s.add(id, parent: -1, kind: .box, flags: 0, frame: wider)
    style(id)
    box.frame = wider
    check(
      box.layer.sublayers?.count == 1 && gradient.frame == box.bounds,
      "resize replaced the gradient or left it behind")
    check(
      (gradient.colors as? [CGColor])?.first?.alpha == 1,
      "the gradient ignored the local appearance")
    parent.overrideUserInterfaceStyle = .light
    refreshGradient(box as UIView)
    check((gradient.colors as? [CGColor]) == colors, "refresh missed a pending ancestor appearance")
    if #available(iOS 17, *) {
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
      let container = UIViewController()
      let controller = UIViewController()
      parent.addSubview(container.view)
      container.addChild(controller)
      container.view.addSubview(controller.view)
      controller.didMove(toParent: container)
      controller.view.addSubview(box)
      controller.overrideUserInterfaceStyle = .light
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
      check(
        box.traitCollection.userInterfaceStyle == .light
          && (gradient.colors as? [CGColor]) == colors,
        "the controller did not start in light mode")
      container.setOverrideTraitCollection(
        UITraitCollection(userInterfaceStyle: .dark), forChild: controller)
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
      check(
        box.traitCollection.userInterfaceStyle == .dark
          && (gradient.colors as? [CGColor])?.first == dark,
        "the gradient missed a container's child override")
      style(id)
      check(
        (gradient.colors as? [CGColor])?.first == dark,
        "restyling lost the container's child override")
      controller.traitOverrides.userInterfaceStyle = .light
      refreshGradient(box as UIView)
      check((gradient.colors as? [CGColor]) == colors, "the container overrode a controller trait")
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
      check(
        box.traitCollection.userInterfaceStyle == .light
          && (gradient.colors as? [CGColor]) == colors,
        "the controller trait disagreed with UIKit")
      container.setOverrideTraitCollection(nil, forChild: controller)
      controller.traitOverrides.userInterfaceStyle = .dark
      refreshGradient(box as UIView)
      check(
        (gradient.colors as? [CGColor])?.first == dark, "refresh missed a controller trait override"
      )
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
      style(id)
      check(
        box.traitCollection.userInterfaceStyle == .dark
          && (gradient.colors as? [CGColor])?.first == dark,
        "the gradient disagreed with the controller's delivered appearance")
      container.view.removeFromSuperview()
    }
    parent.addSubview(box)
    if #available(iOS 17, *) { parent.updateTraitsIfNeeded() }
    parent.overrideUserInterfaceStyle = .dark
    let changes = parent.changes
    style(id)
    check(
      (gradient.colors as? [CGColor])?.first == dark, "style missed a pending parent appearance")
    refreshGradient(box as UIView)
    check(parent.changes == changes, "styling or mounting forced a trait change")
    if #available(iOS 17, *) {
      let wrapper = UIView()
      parent.addSubview(wrapper)
      wrapper.addSubview(box)
      for view in [wrapper, box] {
        view.traitOverrides.userInterfaceStyle = .unspecified
        parent.updateTraitsIfNeeded()
        box.updateTraitsIfNeeded()
        check(
          box.traitCollection.userInterfaceStyle == .unspecified
            && (gradient.colors as? [CGColor]) == colors,
          "an explicit unspecified appearance inherited dark")
        style(id)
        check(
          (gradient.colors as? [CGColor]) == colors,
          "restyling lost an explicit unspecified appearance")
        view.traitOverrides.remove(UITraitUserInterfaceStyle.self)
        parent.updateTraitsIfNeeded()
        box.updateTraitsIfNeeded()
        check(
          box.traitCollection.userInterfaceStyle == .dark
            && (gradient.colors as? [CGColor])?.first == dark,
          "removing an override did not restore dark")
      }
      let inheritedDark = traitCollection.userInterfaceStyle == .dark
      parent.overrideUserInterfaceStyle = inheritedDark ? .light : .dark
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
      parent.overrideUserInterfaceStyle = .unspecified
      refreshGradient(box as UIView)
      check(
        ((gradient.colors as? [CGColor])?.first == dark) == inheritedDark,
        "a cleared scope left its old gradient")
      parent.overrideUserInterfaceStyle = inheritedDark ? .light : .dark
      parent.updateTraitsIfNeeded()
      box.updateTraitsIfNeeded()
      addSubview(box)
      refreshGradient(box as UIView)
      check(
        ((gradient.colors as? [CGColor])?.first == dark) == inheritedDark,
        "a moved gradient kept the old scope")
      parent.overrideUserInterfaceStyle = .dark
      parent.addSubview(box)
    }
    box.overrideUserInterfaceStyle = .light
    refreshGradient(box as UIView)
    check((gradient.colors as? [CGColor]) == colors, "the parent overrode a local appearance")
    row.start_x = 0
    row.start_y = 0.5
    row.end_x = 1
    row.end_y = 0.5
    row.light.stops.0.rgba = 0xff00_00ff
    row.light.stops.1.at = 0.25
    s.gradient = row
    style(id)
    check(
      box.layer.sublayers?.first === gradient && gradient.startPoint == CGPoint(x: 0, y: 0.5)
        && gradient.endPoint == CGPoint(x: 1, y: 0.5), "the replacement lost its layer or direction"
    )
    let red = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
    check(
      gradient.locations == [0, 0.25, 1] && (gradient.colors as? [CGColor])?.first == red,
      "the replacement reused stops from the same appearance")
    s.gradient = nil
    style(id)
    check(gradient.superlayer == nil, "none retained the gradient")
  }
}
