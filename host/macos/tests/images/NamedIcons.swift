extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing window") }
    defer { window.orderOut(nil) }
    func view<T: NSView>(_ name: String, _ type: T.Type) -> T {
      guard let id = host.testIds.first(where: { $0.value == name })?.key,
        let view = host.views[id] as? T
      else { fatalError("missing \(name)") }
      return view
    }
    // Compare the frame, its hole, the dot and the empty margin of shape.svg. It fills the dot twice.
    func check(_ name: String, _ image: NSImage?, _ size: CGSize?, tint: NSColor? = nil) {
      guard let image else { fatalError("\(name) has no image") }
      let (w, h) = (120, 80)
      let context = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
      image.draw(in: NSRect(x: 0, y: 0, width: w, height: h))
      NSGraphicsContext.current = nil
      let bytes = context.data!.assumingMemoryBound(to: UInt8.self)
      func pixel(_ x: CGFloat, _ y: CGFloat) -> [UInt8] {
        let at = (Int((y + 1) * 10) * w + Int((x + 2) * 10)) * 4
        return (0..<4).map { bytes[at + $0] }
      }
      let color = (tint ?? .black).usingColorSpace(.sRGB)!
      let alpha = color.alphaComponent * 255
      let filled = [pixel(0.5, 3), pixel(6, 3), pixel(8.5, 1)]
      let empty = [pixel(3, 3), pixel(-1, 3), pixel(8.5, 5)]
      guard filled.allSatisfy({ abs(CGFloat($0[3]) - alpha) < 2 }), empty.allSatisfy({ $0[3] == 0 })
      else {
        fatalError("\(name) drew \(filled) and left \(empty)")
      }
      if let size, abs(image.size.width - size.width) + abs(image.size.height - size.height) > 0.1 {
        fatalError("\(name) is \(image.size), expected \(size)")
      }
      if tint != nil {
        let want = [color.redComponent, color.greenComponent, color.blueComponent].map {
          Int($0 * alpha)
        }
        guard zip(filled[0], want).allSatisfy({ abs(Int($0) - $1) < 3 }) else {
          fatalError("\(name) is \(filled[0]), expected \(want)")
        }
      }
    }
    func bitmap(_ name: String) -> NSImage? {
      view(name, SceneImageView.self).currentImage.map { NSImage(cgImage: $0, size: .zero) }
    }
    func symbol(_ name: String) -> NSImage? {
      view(name, SceneControlView.self).subviews.lazy.compactMap { $0 as? MacButtonFace }.first?
        .cell.image
    }
    let deadline = Date().addingTimeInterval(3)
    while view("natural", NSView.self).frame.width != 30 || window.toolbar == nil,
      Date() < deadline
    {
      RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
    }
    window.layoutIfNeeded()
    let natural = view("natural", NSView.self).frame.size
    guard natural.width == 30, abs(natural.height - 20) < 0.1 else {
      fatalError("the icon measured \(natural)")
    }
    check("natural", bitmap("natural"), nil)
    check("red", bitmap("red"), nil, tint: NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
    check("layers", bitmap("layers"), nil, tint: NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
    check("native", symbol("native"), CGSize(width: 18, height: 12))
    check(
      "blue", symbol("blue"), CGSize(width: 18, height: 12),
      tint: NSColor(srgbRed: 0, green: 0, blue: 1, alpha: 1))
    check(
      "veil", symbol("veil"), CGSize(width: 18, height: 12),
      tint: NSColor(srgbRed: 0, green: 0, blue: 1, alpha: 128 / 255))
    let items = window.toolbar?.items ?? []
    guard let action = items.first(where: { $0.label == "Bar" }) else {
      fatalError("the toolbar has \(items.map { "\($0.itemIdentifier.rawValue) \($0.label)" })")
    }
    check("toolbar", action.image, CGSize(width: 17, height: 17 / 1.5))
    let status = (host.menuHostStorage as? MacMenuHost)?.statusStorage as? MacStatusItems
    check("status", status?.items.values.first?.button?.image, CGSize(width: 18, height: 12))
    let templates = [
      symbol("native"), action.image,
      status?.items.values.first?.button?.image,
    ]
    guard templates.allSatisfy({ $0?.isTemplate == true }), symbol("blue")?.isTemplate == false
    else { fatalError("an icon without a colour must follow its control") }
  }
}
