import Foundation
import WebKit

/// A passive document never waits for the app to decide whether it can leave.
@MainActor final class ReaderLinkGate: ExactWebViewNavigationGate {
  var report: ((UInt64, String) -> Bool)?
  private(set) var waiting: [String] = []
  private(set) var retry: Task<Void, Never>?
  private var sent: UInt64 = 0

  override func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction
  ) async -> WKNavigationActionPolicy {
    await decision(
      action.request.url, action.navigationType, fromMain: action.sourceFrame.isMainFrame,
      toMain: action.targetFrame?.isMainFrame, current: webView.url)
  }

  func decision(
    _ url: URL?, _ type: WKNavigationType, fromMain: Bool, toMain: Bool?, current: URL?
  ) async -> WKNavigationActionPolicy {
    guard let url, !detached else { return .cancel }
    guard type == .linkActivated else {
      return await super.decision(url, type, mainFrame: toMain == true)
    }
    if fromMain, toMain == true, current?.absoluteString == "about:blank",
      let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https",
      let host = url.host, !host.isEmpty, waiting.count < 64
    {
      enqueue(url.absoluteString)
    }
    return .cancel
  }

  override func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    detach()
  }

  override func detach() {
    super.detach()
    retry?.cancel()
    retry = nil
    waiting.removeAll()
    report = nil
  }

  // Retry a full worker queue in order. A replacement has its own gate.
  private func enqueue(_ destination: String) {
    guard let report else { return }
    waiting.append(destination)
    guard waiting.count == 1 else { return }
    retry = Task { @MainActor [weak self] in
      while let self, let next = self.waiting.first {
        let accepted = report(self.sent + 1, next)
        // Applying the action can replace this document synchronously.
        guard !self.detached else { return }
        if accepted {
          self.sent += 1
          self.waiting.removeFirst()
        } else {
          do { try await Task.sleep(nanoseconds: 1_000_000) } catch { return }
        }
      }
      self?.retry = nil
    }
  }
}
