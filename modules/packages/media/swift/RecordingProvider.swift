@_spi(Recorder) import ExactAppModules
import ExactModules

@_spi(Recorder) extension ExactMediaSession: ExactTemporaryFiles {}

final class ExactMediaModule: ExactModule {
  private let session = ExactMediaSession()
  private var sessionId: UInt64?
  private var starting: Task<Void, Error>?

  func startAudioRecording(
    context call: CallContext, args: ExactMedia_StartAudioRecordingArgs
  ) async throws {
    guard starting == nil else { throw ModuleCallError.busy(resource: "microphone") }
    sessionId = call.sessionId
    let start = Task { [context, session] in
      guard try await context.request(.microphone, for: call) else {
        throw ModuleCallError.grantDenied(capability: "media.microphone")
      }
      try context.register(session, for: call)
      try await session.startAudioRecording(context: call, args: args)
    }
    starting = start
    defer { starting = nil }
    try await withTaskCancellationHandler {
      try await start.value
    } onCancel: {
      start.cancel()
    }
  }

  func stopAudioRecording(
    context call: CallContext, args: ExactMedia_StopAudioRecordingArgs
  ) async throws -> RecordingOutput {
    starting?.cancel()
    return try await session.stopAudioRecording(context: call, args: args)
  }

  override func destroy() {
    starting?.cancel()
    if let sessionId {
      Task { [session] in await session.destroy(sessionId: sessionId) }
    }
  }
}
