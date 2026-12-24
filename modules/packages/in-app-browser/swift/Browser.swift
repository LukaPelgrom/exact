import ExactAppModules
import ExactModules
import Foundation

#if os(macOS)
  import AppKit

  extension BrowserResult {
    public init(opening url: URL, with open: (URL) -> Bool) throws {
      guard open(url) else { throw URLError(.cannotOpenFile) }
      self.init(dismissed: false)
    }
  }
#else
  import SafariServices

  @MainActor
  private final class Dismissal: NSObject, @MainActor SFSafariViewControllerDelegate,
    UIAdaptivePresentationControllerDelegate
  {
    let finish: () -> Void
    init(_ finish: @escaping () -> Void) { self.finish = finish }

    func safariViewControllerDidFinish(_ controller: SFSafariViewController) { finish() }
    func presentationControllerDidDismiss(_ controller: UIPresentationController) { finish() }
  }
#endif

final class ExactInAppBrowserModule: ExactModule {
  func openBrowser(context call: CallContext, args: ExactInAppBrowser_OpenBrowserArgs) async throws
    -> BrowserResult
  {
    guard args.url.utf8.count <= 4096, !args.url.contains("\\"),
      args.url.rangeOfCharacter(from: .whitespacesAndNewlines.union(.controlCharacters)) == nil,
      let url = URL(string: args.url), let scheme = url.scheme?.lowercased(),
      scheme == "http" || scheme == "https", url.host?.isEmpty == false,
      (url.port ?? 0) <= 65535
    else {
      throw ModuleCallError.invalidArgument(
        field: "url", detail: "Use an absolute HTTP or HTTPS URL of at most 4096 UTF-8 bytes.")
    }
    return try await context.present(call) { presenter, reply in
      #if os(macOS)
        reply.send(try BrowserResult(opening: url, with: NSWorkspace.shared.open))
        return {}
      #else
        let sheet = SFSafariViewController(url: url)
        let dismissal = Dismissal { reply.send(BrowserResult(dismissed: true)) }
        sheet.delegate = dismissal
        sheet.presentationController?.delegate = dismissal
        presenter.present(sheet, animated: true)
        guard sheet.presentingViewController != nil else {
          throw ModuleCallError.busy(resource: "presentation")
        }
        // Both delegates are weak. The presentation lease retains them until retirement.
        return { [weak sheet, dismissal] in
          withExtendedLifetime(dismissal) { sheet?.dismiss(animated: false) }
        }
      #endif
    }
  }
}
