import AVFoundation
import ExactModules
import os

// Only iOS can construct a deactivation context. The adapter in this probe
// casts to the double below. The session, notification names and sources
// come from AVFoundation.
enum AVAudioSession {
  typealias System = AVFoundation.AVAudioSession
  static func sharedInstance() -> System { .sharedInstance() }
  typealias InterruptionType = System.InterruptionType
  static let interruptionNotification = System.interruptionNotification

  @available(iOS 27, *)
  static var didBecomeInactiveNotification: Notification.Name {
    System.didBecomeInactiveNotification
  }
  @available(iOS 27, *)
  static var deactivationContextKey: String { System.deactivationContextKey }
  @available(iOS 27, *)
  struct DeactivationContext {
    let source: System.DeactivationSource
  }
}

private final class Activation: ExactMediaAudioSessionActivation {
  let released = DispatchSemaphore(value: 0)

  func activate() throws {}
  func deactivate() { released.signal() }
}

private func signaled(_ event: DispatchSemaphore) async -> Bool {
  await withCheckedContinuation { reply in
    DispatchQueue.global().async {
      reply.resume(returning: event.wait(timeout: .now() + 3) == .success)
    }
  }
}

@main
struct Probe {
  static func main() async throws {
    let checks = Checks()
    try await exercise(checks)
    checks.finish()
  }

  static func exercise(_ checks: Checks) async throws {
    let audio = Activation()
    let sessions = ExactMediaAudioSessions(activation: audio)
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let session = ExactMediaSession(audioSessions: sessions, tempDirectory: root)
    let input = OSAllocatedUnfairLock<AVAudioRecorder?>(uncheckedState: nil)
    let center = NotificationCenter.default
    let token = center.addObserver(forName: .init("VoiceInputWritten"), object: nil, queue: nil) {
      event in
      let recorder = event.object as? AVAudioRecorder
      input.withLockUnchecked { $0 = recorder }
    }
    defer { center.removeObserver(token) }

    func start() async throws -> AVAudioRecorder {
      try await session.startAudioRecording(context: context(), args: .init())
      return input.withLockUnchecked { $0! }
    }
    func stop() async throws -> RecordingOutput {
      try await session.stopAudioRecording(context: context(), args: .init())
    }
    let first = try await start()
    checks.that(first.limit == 600 && sessions.holderCount == 1, "missing recorder limit or hold")
    first.stop()
    first.delegate?.audioRecorderDidFinishRecording?(first, successfully: true)
    checks.that(
      await signaled(audio.released) && sessions.holderCount == 0,
      "a finished recording held audio until Stop")
    do {
      _ = try await start()
      checks.that(false, "a new recording replaced an uncollected take")
    } catch ModuleCallError.custom(code: "AlreadyRecording", message: _) {}
    let clip = try await stop()
    checks.that(clip.durationMs == 1000, "duration differs from one second of samples")
    let bytes = try await session.readFile(clip.path!)
    let expected = try Data(contentsOf: first.url)
    checks.that(!bytes.isEmpty && bytes == expected, "the capped take was lost")
    let track = try AVAudioFile(forReading: first.url)
    let samples = AVAudioPCMBuffer(pcmFormat: track.processingFormat, frameCapacity: 48_000)!
    try track.read(into: samples)
    let channel = UnsafeBufferPointer(
      start: samples.floatChannelData![0], count: Int(samples.frameLength))
    checks.that(
      channel.count == 48_000 && channel.contains { abs($0) > 0.1 },
      "the capped take did not decode to one second of audible samples")
    do {
      _ = try await stop()
      checks.that(false, "Stop returned the capped take twice")
    } catch ModuleCallError.custom(code: "NotRecording", message: _) {}

    // Stop detaches the old take before closing its recorder. Start another
    // during that interval and join Stop before checking the remaining hold.
    let old = try await start()
    let closing = DispatchSemaphore(value: 0)
    let resume = DispatchSemaphore(value: 0)
    old.beforeStop = {
      closing.signal()
      precondition(resume.wait(timeout: .now() + 15) == .success, "Start blocked behind Stop")
    }
    let pending = Task { try await session.stopAudioRecording(context: context(), args: .init()) }
    checks.that(await signaled(closing), "Stop did not reach the recorder")
    let second = try await start()
    resume.signal()
    _ = try await pending.value
    checks.that(sessions.holderCount == 1, "a late close released another take")

    func postInterruption(began: Bool) {
      let system = AVAudioSession.sharedInstance()
      if #available(iOS 27, *) {
        let cause = AVAudioSession.DeactivationContext(source: began ? .system : .app)
        center.post(
          name: AVAudioSession.didBecomeInactiveNotification, object: system,
          userInfo: [AVAudioSession.deactivationContextKey: cause])
      } else {
        let type: AVAudioSession.InterruptionType = began ? .began : .ended
        center.post(
          name: AVAudioSession.interruptionNotification, object: system,
          userInfo: [AVAudioSessionInterruptionTypeKey: type.rawValue])
      }
    }
    postInterruption(began: true)
    checks.that(
      await signaled(audio.released) && sessions.holderCount == 0,
      "an interruption left the microphone held")
    let partial = try await stop()
    checks.that(
      partial.durationMs == 1000 && partial.path != clip.path && second.delegate == nil,
      "an interruption lost the partial take")

    let failed = try await start()
    // The first terminal event wins. An ignored notification must leave
    // the encoder free to report failure, even if close runs later.
    postInterruption(began: false)
    failed.delegate?.audioRecorderEncodeErrorDidOccur?(failed, error: nil)
    checks.that(await signaled(audio.released), "an encoder failure left the microphone held")
    do {
      _ = try await stop()
      checks.that(false, "a failed encoder returned a clip")
    } catch ModuleCallError.custom(code: "RecordingFailed", message: _) {}
    let reread = try await session.readFile(clip.path!)
    checks.that(
      reread == expected && !FileManager.default.fileExists(atPath: failed.url.path),
      "an encoder failure damaged an earlier take or kept a failed file")

    // An interruption can arrive before the first frame.
    let empty = try await start()
    empty.stop()
    _ = try AVAudioFile(forWriting: empty.url, settings: ExactMediaSession.recorderSettings())
    if #available(iOS 27, *) {
      center.post(
        name: AVAudioSession.didBecomeInactiveNotification, object: AVAudioSession.sharedInstance())
    } else {
      postInterruption(began: true)
    }
    checks.that(
      await signaled(audio.released) && sessions.holderCount == 0,
      "an interruption without a context left the microphone held")
    do {
      _ = try await stop()
      checks.that(false, "Stop published an empty recording")
    } catch ModuleCallError.declaredRefusal {
      checks.that(
        !FileManager.default.fileExists(atPath: empty.url.path), "Stop kept an empty recording")
    }

    let last = try await start()
    last.stop()
    last.delegate?.audioRecorderDidFinishRecording?(last, successfully: true)
    await session.destroy(sessionId: 1)
    let remaining = try FileManager.default.contentsOfDirectory(atPath: root.path)
    checks.that(
      remaining.isEmpty && sessions.holderCount == 0, "destroy kept a file or an audio hold")
  }
}
