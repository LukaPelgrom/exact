// Native Apple (iOS/macOS) audio-slice session adapter for `@exact/media`
// (LLP 1209.003 D1 row 9, LLP 1172.008 E2/E3/E7/E12, LLP 1172.008.000 §3.5).
// Conforms directly to generated `ExactMediaAudioSlice` with zero camera types linked (P9),
// zero `@MainActor` on `ExecutionAffinity::Pool` methods, `AVAudioSession` holders counted by
// the process's `ExactMediaAudioSessions` and serialized with activation, bounded duration, rollback on
// start failure, and guaranteed audio-session teardown + temp-file unlink in `destroy(sessionId:)` and `deinit`.

import ExactModules
import Foundation
import os

#if canImport(AVFoundation)
  import AVFoundation
#endif

/// Activates and deactivates the platform audio session for `ExactMediaAudioSessions`.
public protocol ExactMediaAudioSessionActivation: Sendable {
  func activate() throws
  func deactivate()
}

/// The platform audio session: `AVAudioSession` on iOS; elsewhere there is none to activate.
public struct ExactMediaSystemAudioSession: ExactMediaAudioSessionActivation {
  public init() {}

  public func activate() throws {
    #if os(iOS) && canImport(AVFoundation)
      let audioSession = AVAudioSession.sharedInstance()
      try audioSession.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker])
      try audioSession.setActive(true)
    #endif
  }

  public func deactivate() {
    #if os(iOS) && canImport(AVFoundation)
      try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
    #endif
  }
}

/// Each recording attempt holds audio independently. Serialize the first activation
/// and last deactivation so a late release cannot silence the next recording.
public final class ExactMediaAudioSessions: Sendable {
  /// The holders of the platform audio session. `AVAudioSession` is one per process, so its
  /// holders are counted once per process: every media session not given another coordinator
  /// shares this one, whichever host made it.
  public static let process = ExactMediaAudioSessions()

  private let activation: any ExactMediaAudioSessionActivation
  private let holders = OSAllocatedUnfairLock<Set<ObjectIdentifier>>(initialState: [])

  public init(activation: any ExactMediaAudioSessionActivation = ExactMediaSystemAudioSession()) {
    self.activation = activation
  }

  /// How many recording attempts hold the audio session.
  public var holderCount: Int { holders.withLock { $0.count } }

  func acquire(holder: ObjectIdentifier) throws {
    try holders.withLock { set in
      guard !set.contains(holder) else { return }
      if set.isEmpty {
        // A failed activation must never deactivate audio the recorder did not acquire.
        try activation.activate()
      }
      set.insert(holder)
    }
  }

  func release(holder: ObjectIdentifier) {
    holders.withLock { set in
      guard set.remove(holder) != nil, set.isEmpty else { return }
      activation.deactivate()
    }
  }
}

/// Session-scoped Apple voice-note audio capture adapter conforming to `ExactMediaAudioSlice`.
public final class ExactMediaSession: ExactMediaAudioSlice, Sendable {
  public let packageId: String = "@exact/media"
  public let sliceName: String = "audio"
  public static let maxRecordingDurationMs: Int64 = 10 * 60 * 1000

  #if canImport(AVFoundation) && !os(tvOS)
    // A recorder may finish after Stop or after another take starts. Give each
    // attempt its own holder so a late release can only retire that attempt.
    private final class Take: NSObject, AVAudioRecorderDelegate {
      let file: URL
      private let sessions: ExactMediaAudioSessions
      private let recorder = OSAllocatedUnfairLock<AVAudioRecorder?>(uncheckedState: nil)
      private let outcome = OSAllocatedUnfairLock<Bool?>(initialState: nil)

      init(_ sessions: ExactMediaAudioSessions, file: URL) {
        self.sessions = sessions
        self.file = file
      }

      func start() throws {
        try recorder.withLockUnchecked { active in
          let input = try AVAudioRecorder(url: file, settings: ExactMediaSession.recorderSettings())
          active = input
          input.delegate = self
          #if os(iOS)
            let notification: Notification.Name
            if #available(iOS 27, *) {
              notification = AVAudioSession.didBecomeInactiveNotification
            } else {
              notification = AVAudioSession.interruptionNotification
            }
            NotificationCenter.default.addObserver(
              self, selector: #selector(interrupted), name: notification,
              object: AVAudioSession.sharedInstance())
          #endif
          let seconds = Double(ExactMediaSession.maxRecordingDurationMs) / 1000
          guard input.record(forDuration: seconds) else {
            throw ModuleCallError.custom(
              code: "RecordStartFailed",
              message: "AVAudioRecorder failed to start"
            )
          }
        }
      }

      #if os(iOS)
        // An interruption does not deliver audioRecorderDidFinishRecording.
        @objc private func interrupted(_ note: Notification) {
          if #available(iOS 27, *) {
            let context =
              note.userInfo?[AVAudioSession.deactivationContextKey]
              as? AVAudioSession.DeactivationContext
            // A previous take's deactivation can arrive after the next start.
            guard context?.source != .app else { return }
          } else {
            let kind = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
            guard kind == AVAudioSession.InterruptionType.began.rawValue else { return }
          }
          ended(success: true)
        }
      #endif

      func audioRecorderDidFinishRecording(
        _ recorder: AVFoundation.AVAudioRecorder, successfully flag: Bool
      ) {
        ended(success: flag)
      }

      func audioRecorderEncodeErrorDidOccur(
        _ recorder: AVFoundation.AVAudioRecorder, error: Error?
      ) {
        ended(success: false)
      }

      private func ended(success: Bool) {
        let first = outcome.withLock { result in
          guard result == nil else { return false }
          result = success
          return true
        }
        // Closing the file and deactivating AVAudioSession can block.
        if first { DispatchQueue.global().async { self.close() } }
      }

      func close() {
        recorder.withLockUnchecked { active in
          guard let input = active else { return }
          #if os(iOS)
            NotificationCenter.default.removeObserver(self)
          #endif
          input.delegate = nil
          input.stop()
          active = nil
          // Seal a manual stop before a queued delegate callback can change its result.
          outcome.withLock { if $0 == nil { $0 = true } }
          if failed { try? FileManager.default.removeItem(at: file) }
        }
        sessions.release(holder: ObjectIdentifier(self))
      }

      /// Read the recorder until the take closes. Closing can block while it holds the lock,
      /// so a read then finds no recorder instead of waiting.
      func read<T>(_ body: (AVAudioRecorder) -> T) -> T? {
        recorder.withLockIfAvailableUnchecked { $0.map(body) } ?? nil
      }

      var failed: Bool { outcome.withLock { $0 == false } }
    }
  #endif

  private struct State: Sendable {
    var destroyed: Bool = false
    var tempFiles: [String: URL] = [:]
    #if canImport(AVFoundation) && !os(tvOS)
      var starting: Take?
      var recording: Take?
    #endif

    func ensureAlive() throws {
      if destroyed {
        throw ModuleCallError.custom(
          code: "SESSION_DESTROYED",
          message: "@exact/media session is destroyed"
        )
      }
    }
  }

  private let lock: OSAllocatedUnfairLock<State>
  private let tempDirectory: URL
  let audioSessions: ExactMediaAudioSessions

  /// Recordings share the process's audio session unless given an isolated coordinator.
  public init(
    audioSessions: ExactMediaAudioSessions = .process,
    tempDirectory: URL = FileManager.default.temporaryDirectory
  ) {
    self.lock = OSAllocatedUnfairLock(initialState: State())
    self.tempDirectory = tempDirectory
    self.audioSessions = audioSessions
  }

  deinit {
    teardownInternal()
  }

  public func startAudioRecording(
    context _: CallContext,
    args: ExactMedia_StartAudioRecordingArgs
  ) async throws {
    try args.validate()
    #if os(tvOS)
      try lock.withLock { try $0.ensureAlive() }
      throw ModuleCallError.declaredRefusal(
        reason: "No local camera or microphone capture on tvOS."
      )
    #elseif canImport(AVFoundation)
      let fileUrl = tempDirectory.appendingPathComponent("exact-media-\(UUID().uuidString).m4a")
      let take = Take(audioSessions, file: fileUrl)
      try lock.withLock { st in
        try st.ensureAlive()
        try Task.checkCancellation()
        guard st.starting == nil && st.recording == nil else {
          throw ModuleCallError.custom(
            code: "AlreadyRecording",
            message: "Collect the previous recording before starting another"
          )
        }
        st.starting = take
      }

      do {
        try audioSessions.acquire(holder: ObjectIdentifier(take))
        // Stop and teardown can both overtake activation.
        try lock.withLock { st in
          try st.ensureAlive()
          guard st.starting === take else {
            throw ModuleCallError.custom(
              code: "Cancelled",
              message: "audio recording was stopped while activating audio session"
            )
          }
          try Task.checkCancellation()
          try take.start()
          try Task.checkCancellation()
          st.starting = nil
          st.recording = take
        }
      } catch {
        lock.withLock { st in
          if st.starting === take { st.starting = nil }
        }
        take.close()
        try? FileManager.default.removeItem(at: fileUrl)
        throw error
      }
    #else
      try lock.withLock { try $0.ensureAlive() }
      throw ModuleCallError.declaredRefusal(
        reason: "AVFoundation is unavailable on this platform"
      )
    #endif
  }

  public func stopAudioRecording(
    context _: CallContext,
    args: ExactMedia_StopAudioRecordingArgs
  ) async throws -> RecordingOutput {
    try lock.withLock { try $0.ensureAlive() }
    try args.validate()
    #if canImport(AVFoundation) && !os(tvOS)
      let recording = try lock.withLock { st -> Take in
        if st.starting != nil {
          st.starting = nil
          throw CancellationError()
        }
        guard let recording = st.recording else {
          throw ModuleCallError.custom(
            code: "NotRecording",
            message: "no active recording in session"
          )
        }
        st.recording = nil
        return recording
      }
      recording.close()
      let file = recording.file
      guard !recording.failed else {
        throw ModuleCallError.custom(code: "RecordingFailed", message: "Audio encoding failed")
      }
      return try finish(file)
    #else
      throw ModuleCallError.declaredRefusal(
        reason: "AVFoundation is unavailable on this platform"
      )
    #endif
  }

  #if canImport(AVFoundation) && !os(tvOS)
    func withRecorder<T: Sendable>(_ read: @Sendable (AVAudioRecorder) -> T) -> T? {
      lock.withLock { $0.recording }?.read(read)
    }

    /// Publish a file only after the recorder has finalized a readable audio track.
    private func finish(_ file: URL) throws -> RecordingOutput {
      let path = "app:/tmp/\(UUID().uuidString).m4a"
      do {
        // A capped take may sit uncollected long after its last frame.
        let track = try AVAudioFile(forReading: file)
        guard track.length > 0, track.processingFormat.sampleRate > 0 else {
          throw ModuleCallError.declaredRefusal(reason: "The recording has no audio frames")
        }
        let duration = 1000 * Double(track.length) / track.processingFormat.sampleRate
        #if os(iOS)
          let lease: String? = path
        #else
          let lease: String? = nil
        #endif
        let result = Self.recordedOutput(durationMs: duration, file: file, path: lease)
        try lock.withLock { st in
          guard !st.destroyed, !Task.isCancelled else { throw CancellationError() }
          st.tempFiles[path] = file
        }
        return result
      } catch {
        try? FileManager.default.removeItem(at: file)
        throw error
      }
    }

    /// The recorder's settings: AAC in an MPEG-4 audio file.
    static func recorderSettings() -> [String: Any] {
      [
        AVFormatIDKey: Int(kAudioFormatMPEG4AAC),
        AVSampleRateKey: 48_000,
        AVNumberOfChannelsKey: 1,
        AVEncoderAudioQualityKey: AVAudioQuality.high.rawValue,
      ]
    }
  #endif

  /// A stopped recording's output: its length, bounded by `maxRecordingDurationMs`, and
  /// whether the file holds fragmented framing, read from its top-level boxes. A recorder
  /// writes one `moov` box when it stops, so its file is not fragmented.
  static func recordedOutput(durationMs: Double, file: URL?, path: String? = nil)
    -> RecordingOutput
  {
    let fragmented = file.map { topLevelBoxes(of: $0).contains("moof") } ?? false
    return RecordingOutput(
      durationMs: Int64(min(Double(maxRecordingDurationMs), durationMs)),
      fragmentedMp4: fragmented,
      path: path
    )
  }

  /// The four-character types of an ISO base media file's top-level boxes, in order; empty
  /// for a file that cannot be read.
  static func topLevelBoxes(of file: URL) -> [String] {
    guard let data = try? Data(contentsOf: file, options: .mappedIfSafe) else { return [] }
    var types: [String] = []
    var offset = 0
    while offset + 8 <= data.count {
      let word = { (at: Int, count: Int) -> UInt64 in
        data[data.startIndex + at..<data.startIndex + at + count].reduce(0) { $0 << 8 | UInt64($1) }
      }
      var size = word(offset, 4)
      let type = String(
        decoding: data[data.startIndex + offset + 4..<data.startIndex + offset + 8], as: UTF8.self)
      if size == 1, offset + 16 <= data.count {
        size = word(offset + 8, 8)
      } else if size == 0 {
        size = UInt64(data.count - offset)
      }
      guard size >= 8, size <= UInt64(data.count - offset) else { break }
      types.append(type)
      offset += Int(size)
    }
    return types
  }

  private func file(_ path: String) throws -> URL {
    try Task.checkCancellation()
    guard let url = lock.withLock({ $0.tempFiles[path] }) else {
      throw CocoaError(.fileReadNoSuchFile)
    }
    return url
  }

  @_spi(Recorder) public func readFile(_ path: String) async throws -> Data {
    try Data(contentsOf: file(path))
  }

  @_spi(Recorder) public func removeFile(_ path: String) async throws {
    try FileManager.default.removeItem(at: file(path))
    lock.withLock { $0.tempFiles[path] = nil }
  }

  public func destroy(sessionId _: UInt64) async {
    teardownInternal()
  }

  private func teardownInternal() {
    #if canImport(AVFoundation) && !os(tvOS)
      let (recording, files) = lock.withLock { st -> (Take?, [URL]) in
        st.destroyed = true
        st.starting = nil
        let recording = st.recording
        st.recording = nil
        var files = Array(st.tempFiles.values)
        if let recording { files.append(recording.file) }
        st.tempFiles.removeAll()
        return (recording, files)
      }
      recording?.close()
      for url in files {
        try? FileManager.default.removeItem(at: url)
      }
    #else
      lock.withLock { $0.destroyed = true }
    #endif
  }

}
