struct ExactSceneVideoMedia { let flags, fit: UInt32, volume, rate, position: Float }
enum SceneTable: UInt32 { case videomedia }

/// A scene with one video, whose source the probe installs itself.
struct Snapshot {
  let raw: UnsafeRawPointer? = nil
  let media: ExactSceneVideoMedia
  func row(_ id: UInt32, _ table: SceneTable) -> ExactSceneVideoMedia? { media }
  func name(_ id: UInt32) -> String { "" }
}

func exact_snapshot_side_text(
  _ raw: UnsafeRawPointer?, _ table: UInt32, _ node: UInt64, _ count: UnsafeMutablePointer<Int>
) -> UnsafePointer<UInt8>? { nil }
func stringBytes(_ read: (UnsafeMutablePointer<Int>) -> UnsafePointer<UInt8>?) -> String { "" }

@MainActor final class SessionView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
}

/// Hold seek completions while the player still reports its old time.
private final class DelayedPlayer: AVQueuePlayer {
  var completions: [@Sendable (Bool) -> Void] = []
  var rewound = false

  override func seek(
    to time: CMTime, toleranceBefore: CMTime, toleranceAfter: CMTime,
    completionHandler: @escaping @Sendable (Bool) -> Void
  ) {
    completions.append(completionHandler)
  }

  override func seek(to time: CMTime) {
    rewound = time == .zero
  }
}

extension SceneVideoView {
  private func waitFor(_ message: String, _ ready: () -> Bool) {
    let deadline = Date(timeIntervalSinceNow: 10)
    while !ready() {
      guard Date() < deadline else { fatalError(message) }
      // AVFoundation can update layer readiness without waking the main loop.
      CATransaction.flush()
      RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02))
    }
  }

  private func drain() {
    var drained = false
    DispatchQueue.main.async { drained = true }
    waitFor("main queue did not drain") { drained }
  }

  private func checkStopped() {
    drain()
    precondition(
      foregroundObserver == nil && currentItemObserver == nil && presentationSizeObserver == nil
        && statusObserver == nil, "outgoing video still observes changes")
  }

  fileprivate func checkRepeatedSeek(_ url: URL) {
    let item = AVPlayerItem(url: url)
    let queue = DelayedPlayer(items: [item])
    player = queue
    defer { resetRecycledVideo() }
    waitFor("missing clip for repeated seek") { item.status == .readyToPlay }
    item.seek(
      to: item.duration, toleranceBefore: .zero, toleranceAfter: .zero, completionHandler: nil)
    waitFor("no seek to the end") { isAtEnd() }
    func show(_ flags: UInt32, _ position: Float) {
      configure(source: "", flags: flags | 4, fit: 0, label: "", position: position)
    }
    show(1, 2)
    show(1, -1)
    show(1, 2)
    precondition(queue.completions.count == 2)
    queue.completions[0](false)
    drain()
    show(0, 2)
    precondition(!queue.rewound, "Play lost the second seek to the same time")
    queue.completions[1](true)
    drain()
    precondition(resumeAt == nil, "the completed seek still holds the playhead")
  }

  fileprivate func checkLoopSeek(_ url: URL) {
    let next = AVPlayerItem(url: url)
    let queue = DelayedPlayer(items: [AVPlayerItem(url: url), next])
    player = queue
    defer { resetRecycledVideo() }
    waitFor("missing first loop item") { queue.currentItem?.status == .readyToPlay }
    configure(source: "", flags: 1 | 2 | 4, fit: 0, label: "", position: 7.998)
    precondition(queue.completions.count == 1)
    // Deliver the item change before the seek completion from the previous pass.
    queue.advanceToNextItem()
    waitFor("missing next loop item") { queue.currentItem === next && next.status == .readyToPlay }
    observeItem(next)
    precondition(queue.completions.count == 1, "the next loop repeated the previous seek")
    precondition(resumeAt == nil, "a change to loop would restore the previous pass")
    queue.completions[0](true)
    drain()
  }

  fileprivate func checkPlayback(_ url: URL) {
    installPlayer(url, seekTo: nil)
    guard let player else { fatalError("missing player") }
    waitFor("the clip did not load") { player.currentItem?.status == .readyToPlay }
    let session = SessionView()
    session.views[1] = self
    func author(_ flags: UInt32, _ volume: Float, _ rate: Float, _ position: Float) {
      session.snapshot = Snapshot(
        media: ExactSceneVideoMedia(
          flags: flags, fit: 0, volume: volume, rate: rate, position: position))
      session.syncVideoFace(1)
    }
    author(0, 0, 1, -1)
    precondition(
      player.rate == 1 && !player.isMuted && player.volume == 0 && !audioSessionActivated,
      "silent playback activated the audio session")
    author(0, 0.2, 1, -1)
    precondition(audioSessionActivated, "raising the volume did not activate the audio session")
    author(1 | 4, 0.2, 1, -1)
    author(1 | 4, 0.5, 2, 4)
    precondition(player.volume == 0.5 && player.rate == 0, "a new speed started a paused video")
    waitFor("a paused video did not seek") { abs(player.currentTime().seconds - 4) < 0.05 }
    author(4, 0.5, 2, 4)
    precondition(player.rate == 2, "the video did not start at its speed")
    author(4, 0.5, 0.5, 1)
    precondition(player.rate == 0.5, "the speed did not change during playback")
    waitFor("a playing video did not seek") { player.currentTime().seconds < 3 }
    waitFor("the video did not play on") { player.currentTime().seconds > 1.3 }
    // One update changes only the volume, and the next one drops `currentTime`.
    for position: Float in [1, -1] {
      author(4, 0.2, 0.5, position)
      let later = Date(timeIntervalSinceNow: 0.2)
      waitFor("the main loop did not run") { Date() > later }
      precondition(player.currentTime().seconds > 1.3, "an unchanged time moved the playhead")
    }
    // The clip has 8 seconds. Play starts at a frame just before the end. The app can clear the
    // time before it starts playback or in the same update.
    for cleared: UInt32 in [1, 0] {
      author(1 | 4, 1, 1, 7.96)
      waitFor("no seek to the last frame") { abs(player.currentTime().seconds - 7.96) < 0.01 }
      author(cleared | 4, 1, 1, -1)
      author(4, 1, 1, -1)
      waitFor("the video did not end") {
        precondition(player.currentTime().seconds > 7, "Play went back to the start")
        return player.rate == 0
      }
    }
    author(4, 1, 1, 2)
    waitFor("an ended video did not seek") { abs(player.currentTime().seconds - 2) < 0.01 }
    NotificationCenter.default.post(
      name: UIApplication.willEnterForegroundNotification, object: nil)
    precondition(player.rate == 0, "the foreground started a video that had ended")
    // The system transport starts it, and the next update hides the controls.
    player.play()
    author(4, 0.5, 1, 2)
    player.pause()
    NotificationCenter.default.post(
      name: UIApplication.willEnterForegroundNotification, object: nil)
    precondition(player.rate == 1, "the foreground forgot a Play from the controls")
    author(1 | 4, 1, 1, 2)
    author(4, 1, 1, 2)
    precondition(player.rate == 1, "the next Play did not start")
    // The system pauses a video in the background, here just before its end. It has not finished.
    player.pause()
    player.seek(
      to: CMTime(seconds: 7.96, preferredTimescale: 600), toleranceBefore: .zero,
      toleranceAfter: .zero)
    waitFor("no time near the end") { abs(player.currentTime().seconds - 7.96) < 0.01 }
    author(4, 1, 1, 3)
    NotificationCenter.default.post(
      name: UIApplication.willEnterForegroundNotification, object: nil)
    precondition(player.rate == 1, "the foreground did not resume playback")
    author(4, 1, 1, 7.9)
    waitFor("the video did not end again") { player.rate == 0 }
    // From the end, the app goes back a little. The system transport plays to the end again
    // before the next update.
    author(1 | 4, 1, 1, 8)
    waitFor("no seek to the end before the controls") { isAtEnd() && resumeAt == nil }
    author(1 | 4, 1, 1, 7.9)
    waitFor("the video did not go back a little") { !isAtEnd() && resumeAt == nil }
    player.play()
    waitFor("the video did not end once more") { player.rate == 0 }
    author(4, 1, 1, 7.9)
    waitFor("Play did not start over after the controls") { player.currentTime().seconds < 1 }
    author(4, 1, 1, 7.8)
    waitFor("the video did not end for the last time") { player.rate == 0 }
    author(1 | 4, 1, 1, -1)
    author(4, 1, 1, -1)
    waitFor("Play did not start a finished video over") { player.currentTime().seconds < 1 }
    resetRecycledVideo()
    // The looper adds its first item after `configure` returns.
    for next: UInt32 in [2, 0] {
      for loop in [2, next] {
        configure(
          source: url.lastPathComponent, flags: 1 | 4 | 16 | loop, fit: 0, label: "", volume: 0.2,
          rate: 2, position: 4)
      }
      precondition(
        self.player?.volume == 0.2 && self.player?.defaultRate == 2, "a new player has old levels")
      waitFor("a looping video lost its first position") {
        self.player?.currentTime().seconds ?? 0 > 3.9
      }
      resetRecycledVideo()
    }
    // `loop` changes before the player arrives at a new time.
    func show(_ loop: UInt32, _ position: Float) {
      configure(
        source: url.lastPathComponent, flags: 1 | 4 | 16 | loop, fit: 0, label: "",
        position: position)
    }
    show(0, 4)
    waitFor("the clip did not load again") { self.player?.currentItem?.status == .readyToPlay }
    show(0, 6)
    show(2, 6)
    waitFor("a change to loop lost the seek before it") {
      self.player?.currentTime().seconds ?? 0 > 5.9
    }
    resetRecycledVideo()
  }

  fileprivate func checkRetirement(_ url: URL) -> AVQueuePlayer {
    installPlayer(url, seekTo: nil)
    precondition(player?.currentItem != nil && currentItemObserver != nil)
    stop(keepingDisplay: true)
    checkStopped()
    stop()
    precondition(player == nil && playerLayer.player == nil, "ordinary removal kept the player")

    isLooping = true
    isPaused = false
    isMuted = false
    installPlayer(url, seekTo: nil)
    guard let queue = player else { fatalError("missing player") }
    waitFor("the loop did not start") {
      queue.currentItem?.status == .readyToPlay && queue.rate > 0 && playerLayer.isReadyForDisplay
    }
    precondition(
      foregroundObserver != nil && presentationSizeObserver != nil && statusObserver != nil)
    let item = queue.currentItem
    stop(keepingDisplay: true)
    NotificationCenter.default.post(
      name: UIApplication.willEnterForegroundNotification, object: nil)
    checkStopped()
    precondition(queue.rate == 0 && !isAudiblyPlaying, "outgoing video resumed")
    precondition(
      playerLayer.player === queue && queue.currentItem === item && looper != nil
        && playerLayer.isReadyForDisplay, "dismissal lost the displayed frame")

    resetRecycledVideo()
    precondition(
      playerLayer.player == nil && queue.currentItem == nil && looper == nil,
      "recycling retained the previous video")

    installPlayer(url, seekTo: nil)
    stop(keepingDisplay: true)
    guard let player, player.currentItem != nil else { fatalError("missing outgoing item") }
    return player
  }

  /// A video the app keeps plays from its folders, and its name cannot leave them.
  fileprivate func checkKeptFile(_ clip: URL) {
    let folder = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("tmp")
    try! FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let kept = folder.appendingPathComponent("\(UUID().uuidString).mp4")
    defer { try? FileManager.default.removeItem(at: kept) }
    try! FileManager.default.copyItem(at: clip, to: kept)
    configure(source: "app:/tmp/\(kept.lastPathComponent)", flags: 6, fit: 0, label: "")
    guard let queue = player else { fatalError("no player for saved video") }
    waitFor("saved video did not play") {
      queue.currentItem?.status == .readyToPlay && queue.rate > 0 && playerLayer.isReadyForDisplay
    }
    // The empty source leaves the view as the next check expects it.
    for name in [
      "app:/tmp/\(UUID().uuidString).mp4", "app:/tmp/../tmp/\(kept.lastPathComponent)",
      "app:/tmp/", "",
    ] {
      configure(source: name, flags: 5, fit: 0, label: "")
      precondition(player == nil, "\(name) opened a file")
    }
  }
}

@main
struct VideoRetirement {
  @MainActor static func main() throws {
    // The assets of this program are beside it.
    let assets = Bundle.main.bundleURL.appendingPathComponent("assets")
    try FileManager.default.createDirectory(at: assets, withIntermediateDirectories: true)
    let clip = assets.appendingPathComponent("clip.mp4")
    try Data(CLIP_BYTES).write(to: clip)
    weak var retired: SceneVideoView?
    let queue = autoreleasepool {
      let view = SceneVideoView(frame: CGRect(x: 0, y: 0, width: 64, height: 48))
      // AVPlayerLayer needs a display target before it can present a frame.
      let window = UIWindow(frame: view.bounds)
      let root = UIViewController()
      window.rootViewController = root
      root.view.addSubview(view)
      window.isHidden = false
      defer {
        view.removeFromSuperview()
        window.isHidden = true
      }
      view.checkKeptFile(clip)
      retired = view
      view.checkRepeatedSeek(clip)
      view.checkLoopSeek(clip)
      view.checkPlayback(clip)
      return view.checkRetirement(clip)
    }
    precondition(retired == nil && queue.currentItem == nil, "dismissal did not release the video")
    print("video retirement passed")
  }
}
