import ExactAppModules
import ExactModules
import Foundation

// Hold the start reply until Stop has retired the meter, while the recorder
// is still available to a late callback.
class ExactMediaModule: ExactModule {
  let session = ExactMediaSession()
  let started = AsyncStream<Void>.makeStream()
  var start: Task<Void, Error>?
  private var reply: CheckedContinuation<Void, Never>?

  func startAudioRecording(
    context call: CallContext, args: ExactMedia_StartAudioRecordingArgs
  ) async throws {
    try await session.startAudioRecording(context: call, args: args)
    await withCheckedContinuation {
      reply = $0
      started.continuation.yield()
    }
  }

  func stopAudioRecording(
    context call: CallContext, args: ExactMedia_StopAudioRecordingArgs
  ) async throws -> RecordingOutput {
    reply!.resume()
    try await start!.value
    precondition(
      session.withRecorder { $0.isMeteringEnabled } == false, "Late start rearmed the meter")
    return try await session.stopAudioRecording(context: call, args: args)
  }
}

@main struct RecordingTest {
  @MainActor static func main() async throws {
    DispatchQueue.main.asyncAfter(deadline: .now() + 20) { fatalError("No recorder reply") }
    let context = ExactModuleContext()
    let module = ExactMediaProvider().init(context: context) as! MeteredExactMediaModule
    let call = CallContext(
      sessionId: 1, generation: 1, owner: 1, requestId: 1,
      origin: .userGesture, userActivation: true, foreground: true)
    var levels = module.audioLevel(context: call).makeAsyncIterator()
    let idle = await levels.next()
    precondition(idle == 0)
    module.start = Task {
      defer { module.started.continuation.finish() }
      try await module.startAudioRecording(context: call, args: .init())
    }
    var pending = module.started.stream.makeAsyncIterator()
    guard await pending.next() != nil else { fatalError("Recorder did not start") }
    _ = try await module.stopAudioRecording(context: call, args: .init())
    let stopped = await levels.next()
    precondition(stopped == 0)
    module.destroy()
    await module.session.destroy(sessionId: 1)
    context.close()
  }
}
