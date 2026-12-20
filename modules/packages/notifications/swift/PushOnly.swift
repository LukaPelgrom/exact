import ExactAppModules

final class ExactNotificationsModule: ExactModule {
  var cancelPush: (() -> Void)?

  override func destroy() {
    cancelPush?()
  }
}
