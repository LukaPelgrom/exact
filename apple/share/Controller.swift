import UIKit
import UniformTypeIdentifiers

final class Controller: UIViewController {
  private var started = false
  private let spinner = UIActivityIndicatorView(style: .large)

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    guard !started, let context = extensionContext else { return }
    started = true
    spinner.center = CGPoint(x: view.bounds.midX, y: view.bounds.midY)
    spinner.autoresizingMask = [
      .flexibleLeftMargin, .flexibleRightMargin, .flexibleTopMargin, .flexibleBottomMargin,
    ]
    view.addSubview(spinner)
    spinner.startAnimating()
    guard context.inputItems.count == 1, let item = context.inputItems.first as? NSExtensionItem,
      let group = Bundle.main.object(forInfoDictionaryKey: "ExactShareGroup") as? String
    else { return refuse() }
    let type = UTType.plainText.identifier
    let providers = (item.attachments ?? []).filter { $0.hasItemConformingToTypeIdentifier(type) }
    if providers.isEmpty {
      save(item.attributedContentText?.string, group: group)
    } else if providers.count == 1, let provider = providers.first {
      provider.loadItem(forTypeIdentifier: type) { [weak self] value, _ in
        let text = ShareInbox.text(value)
        Task { @MainActor in self?.save(text, group: group) }
      }
    } else {
      refuse()
    }
  }

  private func save(_ text: String?, group: String) {
    guard let text else { return refuse() }
    Task {
      do {
        try await Task.detached { try ShareInbox.shared(group).save(text) }.value
        spinner.stopAnimating()
        extensionContext?.completeRequest(returningItems: nil)
      } catch {
        refuse()
      }
    }
  }

  private func refuse() {
    spinner.stopAnimating()
    let alert = UIAlertController(
      title: "Text wasn't saved",
      message:
        "Share up to 64 KB of text directly instead of a file. If the inbox is full, open the app first.",
      preferredStyle: .alert)
    alert.addAction(
      UIAlertAction(title: "OK", style: .default) { [weak self] _ in
        self?.extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
      })
    present(alert, animated: true)
  }
}
