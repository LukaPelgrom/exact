import AVFoundation

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker else {
      fatalError("missing window or wrong list owner")
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func clip(_ index: Int) -> SceneVideoView? {
      find("clip-\(index)").flatMap { host.views[$0] as? SceneVideoView }
    }
    func layer(_ view: SceneVideoView) -> AVPlayerLayer? {
      view.layer?.sublayers?.compactMap { $0 as? AVPlayerLayer }.first
    }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while true {
        window.layoutIfNeeded()
        if ready() { return }
        if Date() > deadline {
          fatalError("waiting for \(label), \(host.testIds.values.sorted())")
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
      }
    }
    func press(_ name: String) {
      guard let id = find(name), host.performAccessiblePress(id) else {
        fatalError("press \(name) refused")
      }
    }
    func checkEdges(_ index: Int, playing: Bool = false) {
      var wrong = [String]()
      for name in ["clip", "star", "message"] {
        guard let id = find("\(name)-\(index)"), let view = host.views[id], let layer = view.layer
        else {
          fatalError("missing \(name) at \(index)")
        }
        view.displayIfNeeded()
        let w = Int(view.bounds.width * 2)
        let h = Int(view.bounds.height * 2)
        let ctx = CGContext(
          data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
          space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.translateBy(x: 0, y: CGFloat(h))
        ctx.scaleBy(x: 2, y: -2)
        layer.render(in: ctx)
        let pixels = ctx.data!.assumingMemoryBound(to: UInt8.self)
        func mark(_ x: Int, _ y: Int) -> UInt32? {
          let i = (y * w + x) * 4
          guard pixels[i + 2] == 0, pixels[i + 3] == 255 else { return nil }
          if pixels[i] == 255 && pixels[i + 1] == 0 { return 0xff00_00ff }
          if pixels[i] == 0 && pixels[i + 1] == 255 { return 0x00ff_00ff }
          return nil
        }
        let expected: UInt32? = index == 0 ? (playing ? 0x00ff_00ff : 0xff00_00ff) : nil
        if mark(4, h - 1) != expected || mark(w - 5, h - 2) != expected || mark(4, h - 3) != nil
          || mark(4, 0) != nil || mark(0, h / 2) != nil || mark(w - 1, h / 2) != nil
        {
          wrong.append(name)
        }
      }
      guard wrong.isEmpty else { fatalError("wrong bottom borders on row \(index) for \(wrong)") }
    }
    func check(_ index: Int) -> (SceneVideoView, AVPlayer) {
      until("clip \(index)") { clip(index) != nil }
      guard let view = clip(index), let surface = layer(view), let player = surface.player,
        surface.videoGravity == .resizeAspectFill, player.isMuted, player.rate == 0,
        view.accessibilityLabel() == "Clip \(index)",
        view.accessibilityIdentifier() == "clip-\(index)"
      else { fatalError("missing player or stale clip \(index)") }
      until("ready \(index)") { player.currentItem?.status == .readyToPlay }
      prepareMacVideoSnapshot(view)
      guard let poster = view.layer?.sublayers?.first, let still = poster.contents,
        CFGetTypeID(still as CFTypeRef) == CGImage.typeID
      else {
        fatalError("clip \(index) did not decode")
      }
      for (layer, gravity) in [(poster, "contentsGravity"), (surface, "videoGravity")] {
        for key in ["position", "bounds", gravity] {
          precondition(layer.actions?[key] is NSNull && layer.action(forKey: key) == nil, key)
        }
      }
      checkEdges(index)
      return (view, player)
    }
    let (first, original) = check(0)
    let rows = find("rows")!
    press("toggle")
    until("play") { original.rate > 0 }
    checkEdges(0, playing: true)
    press("toggle")
    until("pause") { original.rate == 0 }
    checkEdges(0)
    guard layer(first)?.player === original else { fatalError("pause rebuilt the player") }
    press("toggle")
    until("resume") { original.rate > 0 }
    guard scriptAppScroll(host, rows, 2400), scriptAppScrollSettle(host, rows) else {
      fatalError("scroll refused")
    }
    let (second, next) = check(30)
    guard find("clip-0") == nil, original.currentItem == nil, original.rate == 0, next !== original
    else { fatalError("departing row kept its player") }
    press("mount")
    until("list removed") { find("rows") == nil }
    guard next.currentItem == nil, layer(second)?.player == nil else {
      fatalError("removed list kept its player")
    }
    press("mount")
    until("remounted clip") { clip(0) != nil || clip(30) != nil }
    let (last, closing) = check(clip(0) == nil ? 30 : 0)
    host.teardownForTermination()
    guard closing.currentItem == nil, layer(last)?.player == nil else {
      fatalError("retired session kept its player")
    }
    print("Checked list video, decoding, play, pause, scrolling, removal and shutdown")
  }
}
