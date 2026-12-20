import UIKit

extension AppDelegate {
  func application(
    _ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data
  ) {
    NotificationCenter.default.post(
      name: .init("ExactPushRegistration"), object: application,
      userInfo: ["token": token, "environment": exactPushEnvironment])
  }

  func application(
    _ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error
  ) {
    NotificationCenter.default.post(
      name: .init("ExactPushRegistration"), object: application, userInfo: ["error": error])
  }
}
