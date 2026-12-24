import UIKit

// Read through the platform's accessibility enumeration, beside actual decoded pixels.
final class MixedChecks {
  weak var host: SessionView?
  var step = 0, attempts = 0
  var revision: UInt64 = 0
  var records: [[String: Any]] = [], failures: [String] = []
  init(_ host: SessionView) {
    self.host = host
    #if REPORTS && !RESIDENT
      if CommandLine.arguments.contains("--image-report-identity") {
        if host.identity == 1 {
          Task { @MainActor in await ImageReportIdentity.run(in: host) }
        }
        return
      }
    #endif
    sourceClear()
    poll()
  }
  // A cleared source reports absence once; the seed that keeps it silent is refused.
  func sourceClear() {
    func accepted(_ seed: String) -> Bool {
      let view = SceneImageView(frame: .zero)
      let loader = ImageLoader()
      var sizes: [CGSize?] = []
      view.configure(
        source: "star.fill", kind: 2, fit: 0, tint: nil, label: "Star", loader: loader, seed: seed,
        onNatural: { sizes.append($0) })
      view.configure(
        source: "", kind: 0, fit: 0, tint: nil, label: "", loader: loader, seed: seed,
        onNatural: { sizes.append($0) })
      return sizes.count == 2 && (sizes[0]?.width ?? 0) > 0 && sizes[1] == nil && view.image == nil
    }
    if !accepted("") { failures.append("source-clear-observation") }
    #if DEVELOPMENT
      if accepted("image-clear-unreported") { failures.append("source-clear-seed") }
    #endif
  }
  func poll() {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.tick() }
  }
  func tick() {
    guard let host = host else { return }
    attempts += 1
    if attempts > 400 {
      failures.append("mixed timeout: \(host.failure?.text ?? "")")
      return finish()
    }
    guard let snapshot = host.snapshot, snapshot.header.revision > revision,
      host.acknowledgement == nil,
      let image = host.views.values.compactMap({ $0 as? SceneImageView }).first,
      image.image != nil
    else { return poll() }
    func walk(_ objects: [Any]) -> [NSObject] {
      objects.compactMap { $0 as? NSObject }.flatMap { o in
        if o.isAccessibilityElement { return [o] }
        let children =
          (o as? UIView)?.accessibilityElements ?? (o as? UIAccessibilityElement)?
          .accessibilityElements ?? []
        return walk(children)
      }
    }
    let elements = walk(host.accessibleContent(nil))
    let tab = elements.first { $0.accessibilityLabel == "Photo" }
    let photo = elements.first { $0.accessibilityLabel == "Favourite" }
    let selected = tab?.accessibilityTraits.contains(.selected) ?? false
    if tab == nil || selected != (step == 0) { failures.append("tab selected at step \(step)") }
    if (tab as? UIButton)?.isSelected != (step == 0) {
      failures.append("tab button selection at step \(step)")
    }
    if photo?.accessibilityTraits.contains(.image) != true {
      failures.append("image accessibility at step \(step)")
    }
    if photo?.accessibilityHint != (step == 0 ? "Starred photo" : nil) {
      failures.append("image hint at step \(step)")
    }
    records.append([
      "selected": selected, "pixels": image.image != nil, "elements": elements.count,
      "hint": photo?.accessibilityHint ?? "",
    ])
    guard step == 0 else { return finish() }
    guard
      let control = host.views.values.compactMap({ $0 as? UIControl }).first(where: {
        $0.accessibilityLabel == "Photo"
      })
    else {
      failures.append("tab control missing")
      return finish()
    }
    revision = snapshot.header.revision
    step += 1
    control.sendActions(for: .touchUpInside)
    poll()
  }
  func finish() {
    let report: [String: Any] = ["failures": failures, "steps": records]
    let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("image-accessibility.json")
    do { try JSONSerialization.data(withJSONObject: report).write(to: url, options: .atomic) } catch
    { fatalError("write mixed acceptance: \(error)") }
  }
}

#if REPORTS && !RESIDENT
  @MainActor private enum ImageReportIdentity {
    static func run(in host: SessionView) async {
      let report: [String: Any]
      do {
        report = try await replace(in: host)
      } catch {
        report = ["error": error.localizedDescription]
      }
      let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("image-report-identity.json")
      do {
        try JSONSerialization.data(withJSONObject: report).write(to: url, options: .atomic)
      } catch { fatalError("write image report identity: \(error)") }
    }

    private static func replace(in host: SessionView) async throws -> [String: Any] {
      let slot = UIView(frame: host.bounds)
      host.addSubview(slot)
      defer { slot.removeFromSuperview() }
      let first = mount(in: slot)
      guard let oldImage = first.views.values.compactMap({ $0 as? SceneImageView }).first,
        let oldList = first.views.values.compactMap({ $0 as? UIScrollView }).first,
        let (oldSize, oldSource) = first.pendingImageSizes[UInt32(oldImage.tag)],
        oldSize.width > 0, oldSize.height > 0, first.imageSizePosted,
        mainAxis(oldList).maximum > 0, first.reports.posted == 0
      else { throw failure("first view did not queue a natural size and mount a scrollable list") }
      let coldGeometry = oldImage.bounds.size
      oldList.setContentOffset(CGPoint(x: 0, y: mainAxis(oldList).maximum), animated: false)
      guard let oldScroll = first.reports.pending[UInt32(oldList.tag)], oldScroll.view === oldList,
        oldScroll.session == oldSize.session, oldScroll.offset > 0,
        let oldObserver = first.reports.observer
      else { throw failure("UIKit did not capture the first scroll before disposal") }

      first.dispose()
      first.removeFromSuperview()
      let retiredSizes = first.pendingImageSizes.count
      let retiredScrolls = first.reports.pending.count
      let retiredObserver = CFRunLoopObserverIsValid(oldObserver)
      var replacement: SessionView!
      var ownSize: ExactSceneNaturalImageSize?
      let beforeOwnReport: [String: Any] = await withCheckedContinuation { continuation in
        // Read after the old size block and before the replacement's own block on the main queue.
        DispatchQueue.main.async {
          let image = replacement.views[oldSize.node]
          continuation.resume(returning: [
            "sizeStillCold": image?.bounds.size == coldGeometry,
            "ownSizeStillPending": replacement.pendingImageSizes.count == 1
              && replacement.imageSizePosted,
            "oldSessionDisposed": first.session == nil,
            "oldScrollsSent": first.reports.posted,
            "replacementScrollsSent": replacement.reports.posted,
            "replacementEdge": edge(in: replacement),
          ])
        }
        let next = mount(in: slot)
        replacement = next
        let captured = next.pendingImageSizes[oldSize.node]
        if next.snapshot?.header.session == oldSize.session,
          let (size, source) = captured, source == oldSource,
          size.session == oldSize.session, size.revision == oldSize.revision,
          size.node == oldSize.node, size.generation == oldSize.generation
        {
          ownSize = size
        }
      }
      guard let ownSize, let image = replacement.views[ownSize.node] as? SceneImageView,
        image !== oldImage,
        let list = replacement.views[oldScroll.target.node] as? UIScrollView, list !== oldList
      else { throw failure("replacement did not capture its own size in the reused slot") }
      let naturalHeight = image.bounds.width * CGFloat(ownSize.height / ownSize.width)
      guard abs(coldGeometry.height - naturalHeight) > 1 else {
        throw failure("fixture cannot distinguish cold geometry from natural size")
      }
      try await until("replacement did not publish its first natural size") {
        !replacement.imageSizePosted && replacement.acknowledgement == nil
          && abs(image.bounds.height - naturalHeight) <= 1
      }
      let beforeScroll = replacement.reports.posted
      let offset = mainAxis(list).maximum
      list.setContentOffset(CGPoint(x: 0, y: offset), animated: false)
      guard offset > 0, replacement.reports.pending[oldScroll.target.node]?.view === list else {
        throw failure("UIKit did not capture the replacement's first scroll")
      }
      try await until("replacement did not publish its first scroll edge") {
        edge(in: replacement) == "Edges: 1" && replacement.acknowledgement == nil
      }
      return [
        "session": ownSize.session,
        "oldSizesAfterDispose": retiredSizes,
        "oldScrollsAfterDispose": retiredScrolls,
        "oldObserverAfterDispose": retiredObserver,
        "beforeOwnReport": beforeOwnReport,
        "replacementHeight": image.bounds.height,
        "naturalHeight": naturalHeight,
        "scrollsBeforeOwnScroll": beforeScroll,
        "ownScrollsSent": replacement.reports.posted - beforeScroll,
        "edge": edge(in: replacement),
        "offset": mainAxis(list).offset,
        "expectedOffset": offset,
        "refusal": replacement.failure?.text ?? "",
      ]
    }

    private static func mount(in slot: UIView) -> SessionView {
      let view = SessionView(frame: slot.bounds, identity: 2)
      slot.addSubview(view)
      view.layoutIfNeeded()
      return view
    }

    private static func edge(in host: SessionView) -> String {
      host.views.values.compactMap { ($0 as? UILabel)?.text }
        .first(where: { $0.hasPrefix("Edges: ") }) ?? ""
    }

    private static func until(_ message: String, _ ready: () -> Bool) async throws {
      let deadline = CACurrentMediaTime() + 3
      while !ready() {
        guard CACurrentMediaTime() < deadline else { throw failure(message) }
        try await Task.sleep(nanoseconds: 5_000_000)
      }
    }

    private static func failure(_ message: String) -> NSError {
      NSError(
        domain: "ImageReportIdentity", code: 1, userInfo: [NSLocalizedDescriptionKey: message])
    }
  }
#endif
