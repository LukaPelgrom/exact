import AppKit

struct WindowSample: Equatable {
  var content, screen: SIMD4<Float>?
  var frames: Frames?
  var pageZoom = 1.0
  var scheme = SchemeReading()

  struct Frames: Equatable {
    let session, content, display: CGRect
    let safe: SIMD4<Float>
    var left = CGRect.zero
    var right = CGRect.zero
  }

  func edges(_ value: SIMD4<Float>?) -> ExactSafeAreaInsets {
    let v = value ?? .zero
    return ExactSafeAreaInsets(top: v.x, right: v.y, bottom: v.z, left: v.w)
  }

  func rect(_ r: CGRect) -> ExactWindowRect {
    ExactWindowRect(
      x: Float(r.minX), y: Float(r.minY), width: Float(r.width), height: Float(r.height))
  }

  @MainActor func report(
    _ session: UnsafeMutableRawPointer, _ width: Float, _ height: Float, _ font: Float,
    _ insets: ExactSafeAreaInsets
  ) -> Int32 {
    guard let frames else { return send(session, width, height, font, insets, nil) }
    var sample = ExactWindowFrames(
      session: rect(frames.session), content: rect(frames.content),
      display: rect(frames.display), content_safe: edges(frames.safe), page_zoom: pageZoom,
      auxiliary: (rect(frames.left), rect(frames.right)), reads_auxiliary: readsAuxiliary)
    return send(session, width, height, font, insets, &sample)
  }
}

@MainActor
final class WindowSource: NSObject {
  var scheme = SchemeObservation()
  private weak var window: NSWindow?
  private weak var view: NSView?
  private var observation: NSKeyValueObservation?

  @objc private func changed(_ notification: Notification) {
    view?.needsLayout = true
  }

  private func observe(_ host: NSView) {
    view = host
    window = host.window
    observation = nil
    let center = NotificationCenter.default
    center.removeObserver(self)
    guard let window else { return }
    if readsWindowContent {
      observation = window.observe(\.contentLayoutRect) { [weak host] _, _ in
        host?.needsLayout = true
      }
    }
    func listen(_ name: Notification.Name, on object: NSWindow?) {
      center.addObserver(self, selector: #selector(changed), name: name, object: object)
    }
    if readsNativeChain { listen(NSWindow.didMoveNotification, on: window) }
    if readsScreen {
      listen(NSWindow.didChangeScreenNotification, on: window)
      listen(NSApplication.didChangeScreenParametersNotification, on: nil)
    }
  }

  // Converting zoomed bounds back to points can turn a zero edge positive.
  func frame(_ view: NSView) -> CGRect {
    view.superview?.convert(view.frame, to: nil) ?? view.convert(view.bounds, to: nil)
  }

  func topDown(_ rect: CGRect, in window: NSWindow) -> CGRect {
    CGRect(
      x: rect.minX, y: window.frame.height - rect.maxY, width: rect.width,
      height: rect.height)
  }

  func sample(
    _ host: NSView, safe hostSafe: NSEdgeInsets, _ pageZoom: MacPageZoom = MacPageZoom()
  ) -> WindowSample {
    if window !== host.window { observe(host) }
    var result = WindowSample(scheme: scheme.reading)
    guard let window else { return result }
    // A hierarchy report carries raw edges and the scale for layout together.
    let zoom = readsNativeChain ? MacPageZoom() : pageZoom
    let display = readsScreen ? window.screen : nil
    if readsWindowContent, let content = window.contentView {
      let root = frame(content)
      let rect = window.contentLayoutRect
      let safe = zoom.insets(
        NSEdgeInsets(
          top: max(0, root.maxY - rect.maxY), left: max(0, rect.minX - root.minX),
          bottom: max(0, rect.minY - root.minY), right: max(0, root.maxX - rect.maxX)))
      result.content = SIMD4(
        Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left))
      if readsNativeChain {
        let edges =
          content === host ? hostSafe : (macSessionInsets(content) ?? content.safeAreaInsets)
        let bounds = topDown(root, in: window)
        result.pageZoom = pageZoom.factor
        let session = content === host ? bounds : topDown(frame(host), in: window)
        var frames = WindowSample.Frames(
          session: session,
          content: bounds,
          display: display.map { topDown(window.convertFromScreen($0.frame), in: window) }
            ?? .zero,
          safe: SIMD4(Float(edges.top), Float(edges.right), Float(edges.bottom), Float(edges.left)))
        if readsAuxiliary, let display {
          func local(_ area: CGRect?) -> CGRect {
            guard let area else { return .zero }
            return topDown(window.convertFromScreen(area), in: window)
              .offsetBy(dx: -session.minX, dy: -session.minY)
          }
          frames.left = local(display.auxiliaryTopLeftArea)
          frames.right = local(display.auxiliaryTopRightArea)
        }
        result.frames = frames
      }
    }
    if let display {
      let safe = zoom.insets(display.safeAreaInsets)
      result.screen = SIMD4(
        Float(safe.top), Float(safe.right), Float(safe.bottom), Float(safe.left))
    }
    return result
  }
}
