import ExactAppModules
import ExactModules

final class ExactNotificationsModule: ExactModule {
  var cancelPush: (() -> Void)?
  private var session: ExactNotificationsSession?

  func scheduleLocal(
    context call: CallContext, args: ExactNotifications_ScheduleLocalArgs
  ) async throws {
    let current =
      session
      ?? ExactNotificationsSession(
        sessionId: call.sessionId, generation: call.generation, allowedSchemes: [], allowedHosts: []
      )
    session = current
    try await current.scheduleLocal(context: call, args: args)
  }

  override func destroy() {
    cancelPush?()
    session?.destroy()
    session = nil
  }
}
