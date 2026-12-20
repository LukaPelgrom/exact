@preconcurrency import AVFoundation
import ExactAppModules
import ExactModules
import Foundation
@preconcurrency import Speech

final class SpeechModule: ExactModule {
  private let engine = AVAudioEngine()
  private var recognition: SFSpeechRecognitionTask?
  private var starting = false
  private var transcript = ""
  private var failed = false
  private var generation = 0
  #if os(iOS)
    private var restoreAudio: (() -> Void)?
  #endif

  func startListening(
    context call: CallContext, args: LocalSpeech_StartListeningArgs
  ) async throws -> Bool {
    guard !starting, recognition == nil else { throw ModuleCallError.busy(resource: "microphone") }
    guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: args.locale)),
      recognizer.isAvailable, recognizer.supportsOnDeviceRecognition
    else {
      throw ModuleCallError.declaredRefusal(
        reason: "On-device speech is unavailable for this locale.")
    }
    starting = true
    defer { starting = false }
    let current = generation
    guard try await self.context.request(.microphone, for: call) else { return false }
    try Task.checkCancellation()
    guard generation == current else { throw CancellationError() }
    let permission = await withCheckedContinuation { reply in
      SFSpeechRecognizer.requestAuthorization { reply.resume(returning: $0) }
    }
    guard permission == .authorized else { return false }
    try Task.checkCancellation()
    guard generation == current else { throw CancellationError() }
    #if os(iOS)
      let audio = AVAudioSession.sharedInstance()
      let category = audio.category
      let mode = audio.mode
      let options = audio.categoryOptions
      try audio.setCategory(.record, mode: .measurement)
      restoreAudio = {
        guard audio.category == .record, audio.mode == .measurement else { return }
        try? audio.setActive(false, options: .notifyOthersOnDeactivation)
        try? audio.setCategory(category, mode: mode, options: options)
      }
      do {
        try audio.setActive(true)
      } catch {
        finish()
        throw error
      }
    #endif
    let input = engine.inputNode
    let format = input.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0 else {
      finish()
      throw ModuleCallError.declaredRefusal(reason: "Microphone unavailable.")
    }
    let request = AudioInput()
    request.audio.requiresOnDeviceRecognition = true
    request.audio.shouldReportPartialResults = true
    transcript = ""
    failed = false
    recognition = recognizer.recognitionTask(with: request.audio) { [weak self] result, error in
      let text = result?.bestTranscription.formattedString
      let final = result?.isFinal == true
      let failure = error != nil
      Task { @MainActor [weak self] in
        guard let self, self.generation == current else { return }
        if let text { self.transcript = text }
        if final || failure {
          self.failed = failure
          self.finish()
        }
      }
    }
    input.installTap(onBus: 0, bufferSize: 1024, format: format) { @Sendable buffer, _ in
      request.audio.append(buffer)
    }
    do {
      try engine.start()
      return true
    } catch {
      finish()
      throw error
    }
  }

  func stopListening(
    context call: CallContext, args: LocalSpeech_StopListeningArgs
  ) async throws -> String {
    finish()
    if failed { throw ModuleCallError.declaredRefusal(reason: "Recognition stopped unexpectedly.") }
    return transcript
  }

  private func finish() {
    generation += 1
    #if os(iOS)
      defer {
        restoreAudio?()
        restoreAudio = nil
      }
    #endif
    guard let task = recognition else { return }
    engine.stop()
    engine.inputNode.removeTap(onBus: 0)
    task.cancel()
    recognition = nil
  }

  override func destroy() {
    finish()
    transcript = ""
  }
}

// The audio callback sends buffers directly to the recognition request.
private final class AudioInput: @unchecked Sendable {
  let audio = SFSpeechAudioBufferRecognitionRequest()
}
