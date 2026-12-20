import AppKit
import Foundation
import QuartzCore

/// Native macOS `CAMetalLayer` host view for embedded `exact-game` 3D/2D worlds (`apps/plant-life`,
/// `LLP 1187.000`, `LLP 1252` Slice 3). Owns zero global state (`P12`), runs simulation and Metal
/// rendering on the Rust world frame thread via `exact_world_*`, routes mouse/keyboard/gamepad input,
/// and coalesces HUD JSON records back to `SessionView`.
private final class MacWorldWake {
  let source: DispatchSourceUserDataAdd
  init(_ view: MacWorldView) {
    let s = DispatchSource.makeUserDataAddSource(queue: .main)
    s.setEventHandler { [weak view] in
      MainActor.assumeIsolated { view?.drainOutputs() }
    }
    s.resume()
    self.source = s
  }
  deinit { source.cancel() }
}

@MainActor
final class MacWorldView: NSView, WorldGamepadHost {
  var surfaceName = ""
  var onRecord: ((String) -> Void)?
  var onRefusal: ((String) -> Void)?
  private(set) var failure: String?
  private(set) var handle: OpaquePointer?
  private let audio = WorldAudioController()
  private var gamepads = WorldGamepadMount()
  private var lifecycleObservers: [NSObjectProtocol] = []
  private var workspaceObservers: [NSObjectProtocol] = []
  private var suspended = false, visible = false, terminalFailureReported = false
  private var snapshotStillLayer: CALayer?
  private var lastRefusal: String?
  private var recordBuffer: [UInt8] = [], refusalBuffer: [UInt8] = []
  private var lastDrawableSize: CGSize = .zero
  private var lastScale: CGFloat = 0
  private static let srgbSpace = CGColorSpace(name: CGColorSpace.sRGB)!

  var frameCount: UInt64 {
    guard let handle else { return 0 }
    return exact_world_frame_count(handle)
  }

  /// Current completed snapshot generation (`0` until frame 1 completes in dev snapshot mode).
  func snapshotGeneration() -> UInt64 {
    guard let handle else { return 0 }
    var (w, h, gen): (UInt32, UInt32, UInt64) = (0, 0, 0)
    _ = readMacWorldSnapshot(handle, &w, &h, &gen, nil, 0)
    return gen
  }

  /// Installs a temporary BGRA8 `CALayer` snapshot over the `CAMetalLayer` so AppKit
  /// `cacheDisplay` captures live Metal pixels without Screen Recording permission (`LLP 1258.000` D3).
  func installSnapshotStillLayer() -> Bool {
    removeSnapshotStillLayer()
    guard let handle, let metalLayer else { return false }
    var (w, h, gen): (UInt32, UInt32, UInt64) = (0, 0, 0)
    _ = readMacWorldSnapshot(handle, &w, &h, &gen, nil, 0)
    guard gen > 0, w > 0, h > 0 else { return false }
    let byteCount = Int(w) * Int(h) * 4
    var pixels = Data(count: byteCount)
    let copied = pixels.withUnsafeMutableBytes { raw in
      readMacWorldSnapshot(
        handle, &w, &h, &gen, raw.bindMemory(to: UInt8.self).baseAddress, byteCount)
    }
    guard copied == byteCount else { return false }
    let info = CGBitmapInfo(
      rawValue: CGBitmapInfo.byteOrder32Little.rawValue
        | CGImageAlphaInfo.premultipliedFirst.rawValue)
    guard
      let provider = CGDataProvider(data: pixels as CFData),
      let image = CGImage(
        width: Int(w), height: Int(h), bitsPerComponent: 8, bitsPerPixel: 32,
        bytesPerRow: Int(w) * 4, space: Self.srgbSpace, bitmapInfo: info, provider: provider,
        decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    else { return false }
    let still = CALayer()
    still.frame = metalLayer.bounds
    still.contentsScale = metalLayer.contentsScale
    still.contents = image
    metalLayer.addSublayer(still)
    snapshotStillLayer = still
    return true
  }

  func removeSnapshotStillLayer() {
    snapshotStillLayer?.removeFromSuperlayer()
    snapshotStillLayer = nil
  }

  override init(frame: NSRect) {
    super.init(frame: frame)
    // Rely on `makeBackingLayer()` returning `CAMetalLayer()` without double-assigning `layer`.
    wantsLayer = true
  }

  required init?(coder: NSCoder) { preconditionFailure("create MacWorldView programmatically") }

  func closeHandle() {
    removeSnapshotStillLayer()
    removeLifecycleObservers()
    (gamepads, recordBuffer, refusalBuffer) = (WorldGamepadMount(), [], [])
    audio.stopSync()
    if let h = handle {
      handle = nil
      exact_world_close(h)
    }
  }

  deinit {
    for tok in lifecycleObservers { NotificationCenter.default.removeObserver(tok) }
    for tok in workspaceObservers { NSWorkspace.shared.notificationCenter.removeObserver(tok) }
    audio.stopSync()
    if let h = handle { exact_world_close(h) }
  }

  override var isFlipped: Bool { true }
  override var acceptsFirstResponder: Bool { true }
  override func makeBackingLayer() -> CALayer { CAMetalLayer() }
  private var metalLayer: CAMetalLayer? { layer as? CAMetalLayer }

  private static let wantsSnapshotCapture =
    ProcessInfo.processInfo.arguments.contains("--exact-snapshot-png")
  private static let isOffscreenBackgroundProbe =
    wantsSnapshotCapture && ProcessInfo.processInfo.arguments.contains("--exact-background")

  private func drawablePixels(_ scale: CGFloat) -> (UInt32, UInt32) {
    (
      max(UInt32((bounds.width * scale).rounded()), 1),
      max(UInt32((bounds.height * scale).rounded()), 1)
    )
  }

  private func computedVisible(for window: NSWindow?) -> Bool {
    guard let window else { return false }
    return Self.isOffscreenBackgroundProbe || window.occlusionState.contains(.visible)
  }

  func mountIfNeeded() {
    guard !surfaceName.isEmpty, handle == nil, failure == nil,
      bounds.width > 1, bounds.height > 1, let metalLayer = self.metalLayer
    else { return }
    let scale = max(window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0, 1.0)
    let (wPx, hPx) = drawablePixels(scale)
    metalLayer.contentsScale = scale
    metalLayer.drawableSize = CGSize(width: CGFloat(wPx), height: CGFloat(hPx))
    lastDrawableSize = bounds.size
    lastScale = scale

    let wakePtr = Unmanaged.passRetained(MacWorldWake(self)).toOpaque()
    let wakeCtx = UInt(bitPattern: wakePtr)
    let layerPtr = Unmanaged.passUnretained(metalLayer).toOpaque()
    let bundleId = (Bundle.main.bundleIdentifier ?? "exact.world").map {
      $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "." || $0 == "-" || $0 == "_") ? $0 : "_"
    }
    var saveDirPath =
      (try? FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true))
      .map {
        let dir = $0.appendingPathComponent("exact-worlds", isDirectory: true)
          .appendingPathComponent(String(bundleId), isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.path
      } ?? ""
    var nameCopy = surfaceName
    let mounted = nameCopy.withUTF8 { name in
      saveDirPath.withUTF8 { dir in
        exact_world_mount(
          name.baseAddress, name.count, dir.isEmpty ? nil : dir.baseAddress, dir.count,
          layerPtr, wPx, hPx, Float(scale), wakeCtx,
          {
            if let p = UnsafeMutableRawPointer(bitPattern: $0) {
              Unmanaged<MacWorldWake>.fromOpaque(p).takeUnretainedValue().source.add(data: 1)
            }
          },
          {
            if let p = UnsafeMutableRawPointer(bitPattern: $0) {
              Unmanaged<MacWorldWake>.fromOpaque(p).release()
            }
          })
      }
    }
    guard let mounted else {
      // Release retained wake object if mount returned null before taking ownership.
      Unmanaged<MacWorldWake>.fromOpaque(wakePtr).release()
      let msg = "exact_world_mount returned null for surface \(surfaceName)"
      failure = msg
      if !terminalFailureReported {
        terminalFailureReported = true
        onRefusal?(msg)
      }
      return
    }
    handle = mounted
    if Self.wantsSnapshotCapture {
      enableMacWorldSnapshot(mounted, offscreenProbe: Self.isOffscreenBackgroundProbe)
    }
    if let window {
      visible = computedVisible(for: window)
      exact_world_set_visible(mounted, visible)
      _ = exact_world_set_focus(mounted, window.isKeyWindow)
      if suspended { exact_world_set_suspended(mounted, true) }
    }
    drainOutputs()
  }

  func sendCommand(_ command: String) {
    guard let handle else { return }
    var text = command
    text.withUTF8 {
      _ = exact_world_post_message(handle, $0.baseAddress, $0.count)
    }
  }

  private func syncDrawableSize() {
    guard let handle, let metalLayer, bounds.width > 1, bounds.height > 1 else { return }
    let scale = max(window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0, 1.0)
    guard bounds.size != lastDrawableSize || scale != lastScale else { return }
    lastDrawableSize = bounds.size
    lastScale = scale
    let (wPx, hPx) = drawablePixels(scale)
    metalLayer.contentsScale = scale
    metalLayer.drawableSize = CGSize(width: CGFloat(wPx), height: CGFloat(hPx))
    exact_world_resize(handle, wPx, hPx, Float(scale))
  }

  override func viewDidHide() {
    super.viewDidHide()
    syncGamepads()
  }
  override func viewDidUnhide() {
    super.viewDidUnhide()
    syncGamepads()
  }

  private func syncGamepads() {
    let running = visible && !suspended
    gamepads.input?.setActive(
      running && window?.isKeyWindow == true && !isHiddenOrHasHiddenAncestor, running: running)
  }

  private func syncWorldActivity() {
    syncGamepads()
    audio.setActive(window != nil && !suspended && visible)
  }

  private func setSuspended(_ next: Bool) {
    guard suspended != next else { return }
    suspended = next
    if let handle { exact_world_set_suspended(handle, next) }
    syncWorldActivity()
  }

  private func setVisible(_ next: Bool) {
    guard visible != next else { return }
    visible = next
    if let handle { exact_world_set_visible(handle, next) }
    syncWorldActivity()
  }

  /// Non-polling recovery wake after display sleep or screen change (`LLP 1258.000` D1).
  private func wakeAfterDisplayChange() {
    guard let window, let handle else { return }
    visible = computedVisible(for: window)
    exact_world_set_visible(handle, visible)
    syncWorldActivity()
    if visible, bounds.width > 1, bounds.height > 1 {
      let scale = max(window.backingScaleFactor, 1.0)
      let (wPx, hPx) = drawablePixels(scale)
      exact_world_resize(handle, wPx, hPx, Float(scale))
    }
  }

  private func removeLifecycleObservers() {
    for tok in lifecycleObservers { NotificationCenter.default.removeObserver(tok) }
    lifecycleObservers.removeAll(keepingCapacity: true)
    for tok in workspaceObservers { NSWorkspace.shared.notificationCenter.removeObserver(tok) }
    workspaceObservers.removeAll(keepingCapacity: true)
  }

  private func installLifecycleObservers(for window: NSWindow) {
    removeLifecycleObservers()
    let center = NotificationCenter.default
    // Desktop macOS lifecycle (`LLP 1258.000` D1): suspend strictly on hide/miniaturize, drive
    // rendering visibility from `didChangeOcclusionStateNotification`, and release held keys via
    // `exact_world_set_focus` on resign/become-key without halting visible unfocused windows.
    func on(
      _ c: NotificationCenter, _ n: Notification.Name, _ o: Any?,
      _ f: @escaping @MainActor (MacWorldView) -> Void
    ) -> NSObjectProtocol {
      c.addObserver(forName: n, object: o, queue: .main) { [weak self] _ in
        MainActor.assumeIsolated { if let self { f(self) } }
      }
    }
    let entries: [(Notification.Name, Any?, @MainActor (MacWorldView) -> Void)] = [
      (NSApplication.didHideNotification, nil, { $0.setSuspended(true) }),
      (NSWindow.didMiniaturizeNotification, window, { $0.setSuspended(true) }),
      (NSApplication.didUnhideNotification, nil, { $0.setSuspended(false) }),
      (NSWindow.didDeminiaturizeNotification, window, { $0.setSuspended(false) }),
      (
        NSWindow.didChangeOcclusionStateNotification, window,
        { $0.setVisible($0.computedVisible(for: $0.window)) }
      ),
      (
        NSWindow.didResignKeyNotification, window,
        {
          if let h = $0.handle { _ = exact_world_set_focus(h, false) }
          $0.gamepads.input?.setActive(false, running: $0.visible && !$0.suspended)
        }
      ),
      (
        NSWindow.didBecomeKeyNotification, window,
        {
          if $0.gamepads.input == nil, let h = $0.handle { _ = exact_world_set_focus(h, true) }
          $0.syncGamepads()
        }
      ),
      (NSWindow.didChangeScreenNotification, window, { $0.wakeAfterDisplayChange() }),
    ]
    lifecycleObservers = entries.map { on(center, $0.0, $0.1, $0.2) }
    workspaceObservers.append(
      on(NSWorkspace.shared.notificationCenter, NSWorkspace.screensDidWakeNotification, nil) {
        $0.wakeAfterDisplayChange()
      })
  }

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if let window {
      setSuspended(NSApp.isHidden || window.isMiniaturized)
      mountIfNeeded()
      visible = computedVisible(for: window)
      if let handle {
        exact_world_set_visible(handle, visible)
        _ = exact_world_set_focus(handle, window.isKeyWindow)
        if suspended { exact_world_set_suspended(handle, true) }
      }
      installLifecycleObservers(for: window)
      syncWorldActivity()
      syncDrawableSize()
    } else {
      removeLifecycleObservers()
      visible = false
      gamepads.input?.setActive(false, running: false)
      audio.setActive(false)
      if let handle {
        exact_world_set_visible(handle, false)
        _ = exact_world_set_focus(handle, false)
      }
    }
  }

  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    syncDrawableSize()
  }
  override func layout() {
    super.layout()
    if handle == nil {
      mountIfNeeded()
      return
    }
    syncDrawableSize()
  }
  override func mouseDown(with event: NSEvent) {
    window?.makeFirstResponder(self)
    postPointer(phase: 0, event: event)
  }
  override func mouseDragged(with event: NSEvent) { postPointer(phase: 1, event: event) }
  override func mouseUp(with event: NSEvent) { postPointer(phase: 2, event: event) }
  override func keyDown(with event: NSEvent) {
    if !sendKeyEvent(event, down: true) { super.keyDown(with: event) }
  }
  override func keyUp(with event: NSEvent) {
    if !sendKeyEvent(event, down: false) { super.keyUp(with: event) }
  }

  private func postPointer(phase: UInt8, event: NSEvent) {
    guard let handle else { return }
    let pt = convert(event.locationInWindow, from: nil)
    exact_world_pointer(handle, phase, Double(pt.x), Double(pt.y), event.timestamp)
  }

  func sendKeyEvent(_ event: NSEvent, down: Bool) -> Bool {
    guard let handle else { return false }
    var w3cCode = Self.w3cCodeForKeyEvent(event)
    guard !w3cCode.isEmpty else { return false }
    w3cCode.withUTF8 {
      exact_world_key(handle, $0.baseAddress, $0.count, down, event.timestamp)
    }
    return true
  }

  private static let specialW3CCodes: [String: String] = [
    " ": "Space", "\r": "Enter", "\n": "Enter", "\t": "Tab", "\u{1B}": "Escape",
    "\u{7F}": "Backspace", "\u{F700}": "ArrowUp", "\u{F701}": "ArrowDown", "\u{F702}": "ArrowLeft",
    "\u{F703}": "ArrowRight",
  ]

  private static func w3cCodeForKeyEvent(_ event: NSEvent) -> String {
    let (_, mapped) = macKeyCodeToW3C(event.keyCode)
    if !mapped.isEmpty { return mapped }
    guard let chars = event.charactersIgnoringModifiers, !chars.isEmpty else { return "" }
    if let special = specialW3CCodes[chars] { return special }
    if chars.count == 1, let ch = chars.first, ch.isASCII {
      if ch.isLetter { return "Key\(ch.uppercased())" }
      if ch.isNumber { return "Digit\(ch)" }
    }
    return chars
  }

  func drainOutputs() {
    guard let handle else { return }
    if gamepads.attachIfReady(self) {
      // The first focus notification may have preceded input readiness.
      if window?.isKeyWindow != true { _ = exact_world_set_focus(handle, false) }
      syncGamepads()
    }
    audio.attachIfReady(worldHandle: handle, active: window != nil && !suspended && visible)
    if recordBuffer.isEmpty { recordBuffer = [UInt8](repeating: 0, count: 65_536) }
    if refusalBuffer.isEmpty { refusalBuffer = [UInt8](repeating: 0, count: 4_096) }
    let n = recordBuffer.withUnsafeMutableBufferPointer {
      exact_world_take_record(handle, $0.baseAddress, $0.count)
    }
    if n > 0 { onRecord?(String(decoding: recordBuffer[..<n], as: UTF8.self)) }
    var reasons: [String] = []
    func collectRefusals() {
      while true {
        let r = refusalBuffer.withUnsafeMutableBufferPointer {
          exact_world_take_refusal(handle, $0.baseAddress, $0.count)
        }
        guard r > 0 else { break }
        let msg = String(decoding: refusalBuffer[..<r], as: UTF8.self)
        reasons.append(msg)
        lastRefusal = msg
      }
    }
    let endedBefore = exact_world_ended(handle)
    collectRefusals()
    if endedBefore || exact_world_ended(handle) {
      collectRefusals()
      (gamepads, self.handle, recordBuffer, refusalBuffer) = (WorldGamepadMount(), nil, [], [])
      audio.stop()
      removeLifecycleObservers()
      exact_world_close(handle)
      let terminalReason = lastRefusal ?? "the world ended"
      failure = terminalReason
      if !terminalFailureReported {
        terminalFailureReported = true
        for reason in reasons.isEmpty ? [terminalReason] : reasons { onRefusal?(reason) }
      }
      return
    }
    for reason in reasons { onRefusal?(reason) }
  }
}
