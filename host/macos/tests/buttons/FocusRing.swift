@MainActor private weak var ringed: NSView?
@MainActor private var ringUpdates = 0

extension NSView {
  @objc fileprivate func countRingUpdate() {
    if self === ringed { ringUpdates += 1 }
    countRingUpdate()
  }
}

// A release build drops the message of a failed precondition.
private func require(_ holds: Bool, _ why: @autoclosure () -> String) {
  if !holds { fatalError(why()) }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    defer { window.orderOut(nil) }
    method_exchangeImplementations(
      class_getInstanceMethod(NSView.self, #selector(NSView.noteFocusRingMaskChanged))!,
      class_getInstanceMethod(NSView.self, #selector(NSView.countRingUpdate))!)
    func control(_ name: String) -> SceneControlView {
      guard let id = host.testIds.first(where: { $0.value == name })?.key,
        let view = host.views[id] as? SceneControlView
      else { fatalError("missing \(name)") }
      return view
    }
    func alpha(_ size: CGSize, _ draw: (CGContext) -> Void) -> [UInt8] {
      let (w, h) = (Int(size.width) * 2, Int(size.height) * 2)
      let context = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      context.translateBy(x: 0, y: CGFloat(h))
      context.scaleBy(x: 2, y: -2)
      draw(context)
      let bytes = context.data!.assumingMemoryBound(to: UInt8.self)
      return (0..<w * h).map { bytes[$0 * 4 + 3] }
    }
    func ring(_ view: SceneControlView) -> [UInt8] {
      alpha(view.bounds.size) { context in
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
        view.drawFocusRingMask()
        NSGraphicsContext.restoreGraphicsState()
      }
    }
    func check(_ name: String, _ expected: [UInt8]) {
      let mask = ring(control(name))
      let wrong = zip(mask, expected).filter { abs(Int($0) - Int($1)) > 2 }.count
      require(
        mask.contains(255) && mask.count == expected.count && wrong == 0,
        "\(name) \(control(name).bounds.size): the ring mask covers \(mask.filter { $0 > 127 }.count) pixels, the button \(expected.filter { $0 > 127 }.count), and \(wrong) differ"
      )
    }
    func checkPainted(_ name: String) {
      let view = control(name)
      view.updateLayer()
      check(name, alpha(view.bounds.size) { view.layer!.render(in: $0) })
    }
    func checkClipped(_ name: String) {
      let view = control(name)
      guard let clip = view.layer?.mask else { fatalError("\(name) has no clip") }
      check(name, alpha(view.bounds.size) { clip.render(in: $0) })
    }
    func checkRadius(_ name: String, _ radius: CGFloat, _ curve: CALayerCornerCurve) {
      let size = control(name).bounds.size
      let shape = CALayer()
      shape.frame = CGRect(origin: .zero, size: size)
      (shape.backgroundColor, shape.cornerRadius, shape.cornerCurve) = (.black, radius, curve)
      check(name, alpha(size) { shape.render(in: $0) })
    }
    func press(_ name: String) {
      let view = control(name)
      let owner = view.window!
      require(owner.makeFirstResponder(view), "\(name) refused focus")
      (ringed, ringUpdates) = (view, 0)
      _ = host.performAccessiblePress(view.nodeId)
      owner.layoutIfNeeded()
      require(owner.firstResponder === view && control(name) === view, "\(name) lost focus")
      require(
        (ringUpdates > 0) == (name != "quiet"),
        "\(name) sent \(ringUpdates) ring updates")
    }
    window.layoutIfNeeded()
    for name in ["pill", "soft", "corners"] { checkPainted(name) }
    require(control("thick").paint?.top == 8, "missing border")
    check("thick", ring(control("corners")))
    checkClipped("panel")
    func checkBackdrop(_ uniform: Bool) {
      let view = control("backdrop")
      let backdrop = view.subviews.first!
      let effect = backdrop.subviews.first!
      require(view.layer?.mask == nil, "the material clipped the button")
      require(effect.layer?.cornerCurve == .continuous, "the blur lost its continuous curve")
      if uniform {
        require(backdrop.layer?.mask == nil && effect.layer?.cornerRadius == 24, "stale mask")
      } else {
        guard let mask = backdrop.layer?.mask else { fatalError("missing backdrop mask") }
        require(effect.layer?.cornerRadius == 0, "the effect clips a square corner")
        check("backdrop", alpha(view.bounds.size) { mask.render(in: $0) })
      }
    }
    checkBackdrop(false)
    checkRadius("clear", 16, .continuous)
    checkRadius("open", 5, .circular)
    checkRadius("capsule", 16, .continuous)
    if let blur = control("capsule").subviews.first?.subviews.first as? NSVisualEffectView {
      require(
        blur.layer?.cornerRadius == 16 && blur.layer?.cornerCurve == .continuous,
        "the blur fallback lost the capsule curve")
    }
    checkRadius("glass", 12, .continuous)
    press("quiet")
    checkRadius("capsule", 4, .continuous)
    checkBackdrop(true)
    checkRadius("pill", 0, .continuous)
    press("quiet")
    checkRadius("capsule", 16, .continuous)
    checkBackdrop(false)
    press("pill")
    checkPainted("pill")
    checkRadius("pill", 0, .continuous)
    checkRadius("glass", 4, .continuous)
    press("glass")
    checkRadius("glass", 12, .continuous)
    checkPainted("pill")

    let dialogs = MacDialogHost(background: false)
    dialogs.host = host
    host.dialogHostStorage = dialogs
    _ = host.performAccessiblePress(control("open").nodeId)
    let deadline = Date().addingTimeInterval(5)
    while control("inner").window?.sheetParent !== window {
      require(Date() < deadline, "the sheet did not open")
      RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
    }
    checkRadius("inner", 16, .continuous)
    press("inner")
    checkRadius("inner", 0, .continuous)
  }
}
