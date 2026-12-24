import Foundation
import WebKit

@main
struct ReaderPolicy {
  @MainActor static func main() async {
    precondition(
      ExactWebViewReader.decode("data:text/html,First%20%2B%20second") == "First + second")
    precondition(ExactWebViewReader.decode("data:text/html;base64,SGk=") == "Hi")
    for bad in [
      "https://example.invalid", "file:///tmp/body.html", "data:text/html,%ff",
      "data:text/html;base64,%%", "data:text/plain,Hi", "data:text/html;charset=utf-16,Hi",
    ] {
      precondition(ExactWebViewReader.decode(bad) == nil)
    }
    let blank = URL(string: "about:blank")!
    let external = URL(string: "https://example.invalid")!
    let gate = ExactWebViewNavigationGate(localPolicy: { true }, height: { _ in })
    let network = await gate.decision(external, .other, mainFrame: true)
    let link = await gate.decision(blank, .linkActivated, mainFrame: true)
    let nested = await gate.decision(blank, .other, mainFrame: false)
    precondition(network == .cancel && link == .cancel && nested == .cancel)
    let once = await gate.decision(blank, .other, mainFrame: true)
    let twice = await gate.decision(blank, .other, mainFrame: true)
    precondition(once == .allow && twice == .cancel)
    let stale = ExactWebViewNavigationGate(localPolicy: { false }, height: { _ in })
    let denied = await stale.decision(blank, .other, mainFrame: true)
    precondition(denied == .cancel)
    final class Holder { weak var value: ExactWebViewNavigationGate? }
    let holder = Holder()
    let detached = ExactWebViewNavigationGate(
      localPolicy: {
        holder.value?.detach()
        return true
      }, height: { _ in })
    holder.value = detached
    let late = await detached.decision(blank, .other, mainFrame: true)
    precondition(late == .cancel)
    let missing = await detached.decision(blank, .other, mainFrame: true)
    precondition(missing == .cancel)
    await readerLinks()
  }

  @MainActor static func readerLinks() async {
    let gate = ReaderLinkGate(localPolicy: { true }, height: { _ in })
    let link = "https://example.invalid/"
    func check(
      _ href: String, _ type: WKNavigationType = .linkActivated,
      fromMain: Bool = true, toMain: Bool? = true, current: String = "about:blank"
    ) async {
      let policy = await gate.decision(
        URL(string: href), type, fromMain: fromMain, toMain: toMain, current: URL(string: current))
      precondition(policy == .cancel)
    }
    var busy = true
    var attempts = 0
    var delivered: [String] = []
    gate.report = { id, href in
      attempts += 1
      precondition(id == UInt64(delivered.count + 1))
      guard !busy && attempts > 1 else { return false }
      delivered.append(href)
      return true
    }
    for href in [
      "file:///tmp/body", "mailto:example", "data:,hello", "ftp://example.invalid/",
      "http:/missing",
    ] {
      await check(href)
    }
    await check(link, .formSubmitted)
    await check(link, .other)
    await check(link, toMain: nil)
    await check(link, fromMain: false)
    await check(link, toMain: false)
    await check(link, current: link)
    precondition(gate.waiting.isEmpty && attempts == 0)
    let links = ["http://example.invalid/"] + (1..<64).map { link + String($0) }
    for href in links { await check(href) }
    await check(link + "overflow")
    precondition(gate.waiting == links)
    busy = false
    await gate.retry?.value
    precondition(delivered == links && gate.retry == nil)
    busy = true
    await check(link)
    let pending = gate.retry
    precondition(gate.waiting == [link])
    let web = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    gate.webViewWebContentProcessDidTerminate(web)
    precondition(pending?.isCancelled == true && gate.waiting.isEmpty && gate.detached)
    await pending?.value
  }
}
