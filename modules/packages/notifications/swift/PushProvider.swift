import ExactAppModules
import ExactModules
import UIKit
import UserNotifications

@MainActor
private final class Registration: NSObject {
  private var pending: CheckedContinuation<PushSubscription, Error>?
  private var timeout: Task<Void, Never>?
  private var cancelled = false

  func begin() async throws -> PushSubscription {
    let granted = try await UNUserNotificationCenter.current().requestAuthorization(options: [
      .alert, .sound, .badge,
    ])
    try Task.checkCancellation()
    guard !cancelled else { throw CancellationError() }
    guard granted else { throw ModuleCallError.grantDenied(capability: "notifications.push") }
    return try await withCheckedThrowingContinuation { continuation in
      pending = continuation
      NotificationCenter.default.addObserver(
        self, selector: #selector(answer(_:)), name: .init("ExactPushRegistration"),
        object: UIApplication.shared)
      timeout = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(30)) } catch { return }
        self?.finish(.failure(URLError(.timedOut)))
      }
      UIApplication.shared.registerForRemoteNotifications()
    }
  }

  @objc private func answer(_ event: Notification) {
    if let token = event.userInfo?["token"] as? Data, !token.isEmpty {
      let hex = token.map { String(format: "%02x", $0) }.joined()
      finish(
        .success(
          PushSubscription(token: hex, apnsEnvironment: event.userInfo?["environment"] as? String)))
    } else {
      finish(.failure(event.userInfo?["error"] as? Error ?? URLError(.badServerResponse)))
    }
  }

  func cancel() {
    cancelled = true
    finish(.failure(CancellationError()))
  }

  private func finish(_ result: Result<PushSubscription, Error>) {
    NotificationCenter.default.removeObserver(self)
    timeout?.cancel()
    timeout = nil
    pending?.resume(with: result)
    pending = nil
  }
}

extension ExactNotificationsModule {
  func subscribePush(
    context call: CallContext, args: ExactNotifications_SubscribePushArgs
  ) async throws -> PushSubscription {
    guard cancelPush == nil else { throw ModuleCallError.busy(resource: "push-registration") }
    let registration = Registration()
    cancelPush = { registration.cancel() }
    defer { cancelPush = nil }
    return try await withTaskCancellationHandler {
      try await registration.begin()
    } onCancel: {
      Task { @MainActor in registration.cancel() }
    }
  }

  func unsubscribePush(
    context call: CallContext, args: ExactNotifications_UnsubscribePushArgs
  ) async throws {
    cancelPush?()
    UIApplication.shared.unregisterForRemoteNotifications()
  }
}
