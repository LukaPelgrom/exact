import ExactAppModules
import ExactInAppBrowser
import ExactModules
import Foundation

@MainActor
private func exercise(_ host: ExactSDKHost, _ presenter: ExactPresenter?) async throws {
  let context = ExactModuleContext()
  let reader = ExactInAppBrowserProvider().init(context: context)
  defer {
    reader.destroy()
    host.close()
    context.close()
  }
  let invalid = [
    "file:///private", "javascript:alert(1)", "https://", "ftp://example.org",
    "https://example.org:99999", "http://:80/", "http://@",
  ]
  let urls =
    invalid + [
      "HTTP://example.org/", "https://example.org/", "https://example.org/article",
      "https://example.org/again",
    ]
  for (index, url) in urls.enumerated() {
    let id = UInt64(index + 1)
    let call = CallContext(
      sessionId: 1, generation: 1, owner: 1, requestId: id,
      origin: .userGesture, userActivation: true, foreground: true)
    host.begin(call, resolve: { _ in presenter }, live: { true })
    host.bind(context, call, grants: [])
    defer { host.retire(id) }
    let task = Task {
      let data = try await ExactInAppBrowserInvoke(
        reader, "openBrowser", call,
        JSONEncoder().encode(["url": url]))
      return try JSONDecoder().decode(BrowserResult.self, from: data)
    }
    if index < invalid.count {
      do {
        _ = try await task.value
        throw URLError(.unsupportedURL)
      } catch ModuleCallError.invalidArgument(field: "url", detail: _) {}
      continue
    }
    #if os(macOS)
      // A valid link reaches the presentation gate. A windowless test must never open a browser.
      do {
        _ = try await task.value
        throw URLError(.unknown)
      } catch ModuleCallError.declaredRefusal {}
    #else
      guard let owner = presenter else { throw URLError(.unknown) }
      let deadline = ContinuousClock.now + .seconds(10)
      let cancelEarly = index == urls.count - 2
      while owner.presentedViewController?.isBeingPresented != cancelEarly && .now < deadline {
        try await Task.sleep(for: .milliseconds(50))
      }
      guard let sheet = owner.presentedViewController as? SFSafariViewController,
        sheet.isBeingPresented == cancelEarly, cancelEarly || sheet.viewIfLoaded?.window != nil
      else { throw URLError(.cannotLoadFromNetwork) }
      if index < urls.count - 2 {
        if index == invalid.count {
          sheet.delegate?.safariViewControllerDidFinish?(sheet)
        } else if let presentation = sheet.presentationController {
          presentation.delegate?.presentationControllerDidDismiss?(presentation)
        }
        guard try await task.value.dismissed else { throw URLError(.unknown) }
        sheet.dismiss(animated: false)
      } else {
        host.retire(id)
        do {
          _ = try await task.value
          throw URLError(.unknown)
        } catch ModuleCallError.cancelled {}
      }
      while owner.presentedViewController != nil && .now < deadline {
        try await Task.sleep(for: .milliseconds(50))
      }
      guard owner.presentedViewController == nil else { throw URLError(.cannotCloseFile) }
    #endif
  }
}

#if os(macOS)
  @main struct Reader {
    static func main() async throws {
      try await exercise(ExactSDKHost(), nil)
      let url = URL(string: "https://example.org/article")!
      let handoff = try BrowserResult(opening: url) { $0 == url }
      guard !handoff.dismissed else { throw URLError(.unknown) }
      do {
        _ = try BrowserResult(opening: url) { _ in false }
        throw URLError(.unknown)
      } catch URLError.cannotOpenFile {}
    }
  }
#else
  import SafariServices
  import UIKit

  @main final class Reader: UIResponder, UIApplicationDelegate {
    func application(
      _ application: UIApplication, configurationForConnecting session: UISceneSession,
      options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
      let config = UISceneConfiguration(name: nil, sessionRole: session.role)
      config.delegateClass = Scene.self
      return config
    }
  }

  final class Scene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    var started = false

    func sceneDidBecomeActive(_ scene: UIScene) {
      guard !started, let scene = scene as? UIWindowScene else { return }
      started = true
      let owner = UIViewController()
      window = UIWindow(windowScene: scene)
      window?.rootViewController = owner
      window?.makeKeyAndVisible()
      Task {
        var result = "passed"
        do { try await exercise(ExactSDKHost(anchor: owner.view), owner) } catch {
          result = String(describing: error)
        }
        let path = URL.documentsDirectory.appendingPathComponent("reader.json")
        try JSONEncoder().encode(["result": result]).write(to: path, options: .atomic)
      }
    }
  }
#endif
