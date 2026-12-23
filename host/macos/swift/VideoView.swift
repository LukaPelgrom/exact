import AVFoundation
import AppKit
import Foundation
import QuartzCore

/// Native macOS `<video>` player view (`LLP 1042`, `LLP 1252` Slice 3, `P9` opt-in, `P12` session-owned).
/// Hosts an `AVPlayerLayer` sublayer preserving `object-fit` `fill`, `contain`, `cover`, `none`,
/// and `scale-down`, and loading bundled `.mp4`/`.m4v` from `Contents/Resources/`.
/// A plan that can show `controls` links AVKit's inline transport through `Links.swift`.
final class SceneVideoView: NSView, MacBorderSurface {
  var edgeLayers: MacBorderLayers?
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  let playerLayer = AVPlayerLayer()
  private let snapshotStillLayer = CALayer()
  private(set) var player: AVQueuePlayer?
  /// AVKit's player view while the video shows native controls.
  var controls: NSView?
  var disabled = false
  var pointerNone = false
  private var looper: AVPlayerLooper?
  private var currentItemObserver: NSKeyValueObservation?
  private var sizeObserver: NSKeyValueObservation?
  /// The playhead to give the next current item after a change to `loop` or `src`.
  private var resumeAt: CMTime?
  private(set) var source = ""
  private struct Playback {
    var flags: UInt32 = 0b101  // paused, muted
    var fit: UInt32 = 0
    var volume: Float = 1
    var rate: Float = 1
    /// The second in `currentTime`, or -1 without one.
    var position: Float = -1
    var showsControls: Bool { flags & (1 << 5) != 0 }
    var paused: Bool { flags & 1 != 0 }
    var looping: Bool { flags & (1 << 1) != 0 }
    var muted: Bool { flags & (1 << 2) != 0 }
    var bundled: Bool { flags & (1 << 4) != 0 }
  }
  private var playback = Playback()
  private var resolvedAssetURL: URL?
  private var boxPaint: ExactScenePaint?
  private var boxDark: Bool?
  private var lastLabel: String?
  var axHidden: Bool = false

  private static let noActions: [String: any CAAction] = Dictionary(
    uniqueKeysWithValues: [
      "position", "bounds", "frame", "contents", "contentsGravity", "videoGravity",
    ].map { ($0, NSNull()) })

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    wantsLayer = true
    layer?.masksToBounds = true
    setAccessibilityRole(.group)
    snapshotStillLayer.contentsGravity = .resizeAspect
    snapshotStillLayer.actions = Self.noActions
    playerLayer.videoGravity = .resizeAspect
    playerLayer.frame = bounds
    playerLayer.actions = Self.noActions
    layer?.addSublayer(snapshotStillLayer)
    layer?.addSublayer(playerLayer)
  }

  required init?(coder: NSCoder) { preconditionFailure("create SceneVideoView programmatically") }

  // AppKit releases the transport's view with this one.
  deinit { releasePlayer() }

  override var isFlipped: Bool { true }
  // The picture passes clicks through. AVKit's transport takes its own.
  override func hitTest(_ point: NSPoint) -> NSView? {
    disabled || pointerNone ? nil : controls?.hitTest(convert(point, from: superview))
  }

  func resetForRecycle(newId: UInt32) {
    nodeId = newId
    incarnation &+= 1
    stopPlayback()
    source = ""
    resolvedAssetURL = nil
    boxPaint = nil
    boxDark = nil
    lastLabel = nil
    applyBoxChrome()
    playback = Playback()
    axHidden = false
    setAccessibilityLabel(nil)
    setAccessibilityIdentifier("")
    appearance = nil
  }

  func stopPlayback() {
    releasePlayer()
    placePicture()
  }

  private func releasePlayer() {
    currentItemObserver?.invalidate()
    currentItemObserver = nil
    sizeObserver?.invalidate()
    sizeObserver = nil
    looper?.disableLooping()
    looper = nil
    player?.pause()
    player?.removeAllItems()
    playerLayer.player = nil
    player = nil
    resumeAt = nil
    snapshotStillLayer.contents = nil
  }

  func configure(
    source: String, flags: UInt32, fit: UInt32, label: String, paint: ExactScenePaint? = nil,
    volume: Float = 1, rate: Float = 1, position: Float = -1
  ) {
    let paintChanged = !macPaintMatches(boxPaint, paint)
    boxPaint = paint
    if paintChanged || boxDark != macViewIsDark(self) { applyBoxChrome() }
    if lastLabel != label {
      lastLabel = label
      setAccessibilityLabel(label.isEmpty ? nil : label)
    }
    let previous = playback
    playback = Playback(flags: flags, fit: fit, volume: volume, rate: rate, position: position)
    let layoutChanged = previous.fit != fit || previous.showsControls != playback.showsControls
    if self.source != source || previous.bundled != playback.bundled {
      self.source = source
      rebuildPlayer()
      return
    }
    if previous.looping != playback.looping { requeue() }
    if layoutChanged { updateVideoLayout() }
    // The transport owns play state and volume between authored changes.
    guard let player else { return }
    if previous.muted != playback.muted { player.isMuted = playback.muted }
    if previous.volume != volume { player.volume = volume }
    if previous.rate != rate {
      player.defaultRate = rate
      if player.rate != 0 { player.rate = rate }
    }
    if previous.position != position { seek(player) }
    if previous.paused != playback.paused {
      playback.paused ? player.pause() : player.play()
    }
  }

  private func applyBoxChrome() {
    guard let layer else { return }
    let dark = macViewIsDark(self)
    boxDark = dark
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    applySurfacePaint(boxPaint, dark: dark, clampRadius: true)
    if !layer.masksToBounds { layer.masksToBounds = true }
  }

  /// Populate `snapshotStillLayer` synchronously with the current (or first) decoded video frame
  /// before `NSView.cacheDisplay` runs, since macOS `AVPlayerLayer` IOSurface frames are not
  /// captured by software `cacheDisplay` (`Wave 5c V1`).
  func prepareForSnapshot() {
    applyBoxChrome()
    guard let url = resolvedAssetURL, url.isFileURL else {
      snapshotStillLayer.contents = nil
      return
    }
    let asset = AVURLAsset(url: url)
    let gen = AVAssetImageGenerator(asset: asset)
    gen.appliesPreferredTrackTransform = true
    gen.requestedTimeToleranceBefore = .zero
    gen.requestedTimeToleranceAfter = CMTime(seconds: 0.25, preferredTimescale: 600)
    let at = player?.currentTime() ?? .zero
    let targetTime = at.isValid && at.isNumeric && at.seconds > 0 ? at : .zero
    if let cg = try? gen.copyCGImage(at: targetTime, actualTime: nil) {
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      snapshotStillLayer.contents = cg
      updateVideoLayout()
      CATransaction.commit()
    }
  }

  private func resolveURL() -> URL? {
    guard !source.isEmpty else { return nil }
    if !playback.bundled {
      if source.hasPrefix("app:/") {
        let mac = (Bundle.main.bundleIdentifier ?? "", NSTemporaryDirectory())
        return ExactAppFiles(home: NSHomeDirectory(), mac: mac).url(source)
      }
      guard let url = URL(string: source), let scheme = url.scheme?.lowercased(),
        scheme == "https" || scheme == "http", url.host?.isEmpty == false
      else { return nil }
      return url
    }
    var rel = source.trimmingCharacters(in: .whitespacesAndNewlines)
    while rel.hasPrefix("./") { rel.removeFirst(2) }
    while rel.hasPrefix("/") { rel.removeFirst() }
    let lower = rel.lowercased()
    guard lower.hasSuffix(".mp4") || lower.hasSuffix(".m4v") else { return nil }
    guard let resources = Bundle.main.resourceURL else { return nil }
    return ExactAppFiles.bundledMedia(rel, in: resources)
  }

  private func observeItem(_ item: AVPlayerItem?) {
    sizeObserver?.invalidate()
    sizeObserver = nil
    guard let item else { return }
    if let resumeAt {
      self.resumeAt = nil
      item.seek(to: resumeAt, toleranceBefore: .zero, toleranceAfter: .zero, completionHandler: nil)
    }
    sizeObserver = item.observe(\.presentationSize, options: [.initial, .new]) { [weak self] _, _ in
      DispatchQueue.main.async { self?.updateVideoLayout() }
    }
  }

  private func rebuildPlayer() {
    stopPlayback()
    resolvedAssetURL = resolveURL()
    guard let url = resolvedAssetURL else { return }
    let queuePlayer = AVQueuePlayer()
    queuePlayer.isMuted = playback.muted
    queuePlayer.volume = playback.volume
    queuePlayer.defaultRate = playback.rate
    fillQueue(queuePlayer, url)
    seek(queuePlayer)
    player = queuePlayer
    currentItemObserver = queuePlayer.observe(\.currentItem, options: [.initial, .new]) {
      [weak self] qPlayer, _ in
      DispatchQueue.main.async {
        guard let self, self.player === qPlayer else { return }
        self.observeItem(qPlayer.currentItem)
      }
    }
    updateVideoLayout()
    if !playback.paused { queuePlayer.play() }
  }

  /// Seek to the authored `currentTime`, now or when a looper delivers its item.
  private func seek(_ player: AVQueuePlayer) {
    guard playback.position >= 0 else { return }
    let time = CMTime(seconds: Double(playback.position), preferredTimescale: 600)
    if resumeAt != nil || player.currentItem == nil {
      resumeAt = time
    } else {
      player.seek(to: time, toleranceBefore: .zero, toleranceAfter: .zero)
    }
  }

  private func fillQueue(_ queuePlayer: AVQueuePlayer, _ url: URL) {
    // Keep a finished item so that the transport can replay it.
    queuePlayer.actionAtItemEnd = playback.looping ? .advance : .pause
    let item = AVPlayerItem(url: url)
    if playback.looping {
      looper = AVPlayerLooper(player: queuePlayer, templateItem: item)
    } else {
      queuePlayer.insert(item, after: nil)
    }
  }

  /// Change looping under the live player, which keeps its rate, mute and volume. A looper
  /// fills the queue later, so the item that becomes current takes the playhead. A change
  /// that arrives before that item keeps the playhead already held for it.
  private func requeue() {
    guard let player, let url = resolvedAssetURL else { return }
    let time = player.currentTime()
    if resumeAt == nil, time.isNumeric { resumeAt = time }
    looper?.disableLooping()
    looper = nil
    player.removeAllItems()
    fillQueue(player, url)
  }

  override func layout() {
    super.layout()
    if boxPaint != nil { applyBoxChrome() }
    updateVideoLayout()
  }

  private func updateVideoLayout() {
    let natural = player?.currentItem?.presentationSize ?? .zero
    let hasIntrinsic =
      natural.width > 0 && natural.height > 0 && natural.width.isFinite && natural.height.isFinite
    // none centers the natural picture and clips it to bounds. scale-down centers it if it fits.
    let fits = natural.width <= bounds.width && natural.height <= bounds.height
    let unscaled = playback.fit == 4 || (playback.fit == 5 && hasIntrinsic && fits)
    let size = unscaled && hasIntrinsic ? natural : bounds.size
    let frame = CGRect(
      x: bounds.midX - size.width / 2, y: bounds.midY - size.height / 2,
      width: size.width, height: size.height)
    if playerLayer.frame != frame { playerLayer.frame = frame }
    if snapshotStillLayer.frame != bounds { snapshotStillLayer.frame = bounds }
    let (gravity, stillGravity): (AVLayerVideoGravity, CALayerContentsGravity) =
      switch playback.fit {
      case 1: (.resize, .resize)
      case 3: (.resizeAspectFill, .resizeAspectFill)
      default: (.resizeAspect, unscaled ? .center : .resizeAspect)
      }
    if playerLayer.videoGravity != gravity { playerLayer.videoGravity = gravity }
    if snapshotStillLayer.contentsGravity != stillGravity {
      snapshotStillLayer.contentsGravity = stillGravity
    }
    placePicture()
  }

  /// Give the picture to AVKit's view while it shows controls and take it back afterwards.
  private func placePicture() {
    presentMacVideoControls(self, playback.showsControls)
    guard controls == nil, let layer else {
      // AVKit's view lies below this layer's sublayers, where a still would cover it.
      snapshotStillLayer.contents = nil
      return
    }
    if playerLayer.superlayer !== layer {
      layer.insertSublayer(playerLayer, above: snapshotStillLayer)
    }
    if playerLayer.player !== player { playerLayer.player = player }
  }

  override func accessibilityChildren() -> [Any]? {
    axHidden || disabled ? [] : super.accessibilityChildren()
  }

  override func isAccessibilityEnabled() -> Bool { !disabled }

  override func isAccessibilityElement() -> Bool {
    !axHidden && !(accessibilityLabel() ?? "").isEmpty
  }
}
