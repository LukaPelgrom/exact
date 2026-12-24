import UIKit

@MainActor private let pendingShare = NSObject()

@MainActor private var shareKey: UnsafeRawPointer {
  UnsafeRawPointer(Unmanaged.passUnretained(pendingShare).toOpaque())
}

extension ScreenController {
  @objc fileprivate func shareSceneActivated(_ note: Notification) {
    NotificationCenter.default.removeObserver(self, name: note.name, object: note.object)
    receiveSharedText(self, foreground: true)
  }
}

extension SessionView {
  fileprivate var canReceiveShare: Bool {
    guard session != nil else { return false }
    guard let failure else { return true }
    // Retry a failed share without dismissing a diagnostic from an unrelated operation.
    return objc_getAssociatedObject(failure, shareKey) != nil
  }
}

@MainActor @discardableResult
func receiveSharedText(_ screen: ScreenController, foreground: Bool) -> Task<Void, Never>? {
  // Only an early foreground entry needs a marker on the controller until its first layout.
  guard foreground || objc_getAssociatedObject(screen, shareKey) != nil else { return nil }
  guard let view = screen.soleSession else {
    objc_setAssociatedObject(screen, shareKey, true, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return nil
  }
  objc_setAssociatedObject(screen, shareKey, nil, .OBJC_ASSOCIATION_ASSIGN)
  guard view.canReceiveShare, let scene = view.window?.windowScene else { return nil }
  // UIKit can still report the background state during sceneWillEnterForeground.
  if scene.activationState == .background {
    let center = NotificationCenter.default
    center.removeObserver(screen, name: UIScene.didActivateNotification, object: scene)
    center.addObserver(
      screen, selector: #selector(ScreenController.shareSceneActivated(_:)),
      name: UIScene.didActivateNotification, object: scene)
    return nil
  }
  return Task.detached { [weak view] in
    do {
      try await ShareInbox.shared(shareGroup).deliver { text in
        guard
          let value = text.addingPercentEncoding(
            withAllowedCharacters: CharacterSet(
              charactersIn:
                "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~"))
        else { return false }
        return await MainActor.run { [weak view] in
          guard let view, view.canReceiveShare,
            let scene = view.window?.windowScene, scene.activationState != .background
          else { return false }
          view.open(sharePrefix + value)
          guard let failure = view.failure else { return true }
          objc_setAssociatedObject(failure, shareKey, true, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
          return false
        }
      }
    } catch {
      NSLog("Cannot deliver shared text. Check the App Group and reopen the app.")
    }
  }
}
