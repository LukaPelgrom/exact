import UIKit

#if SNAP
  private final class NarrowRail: SnapScroll {
    var coasting = false
    override var isDecelerating: Bool { coasting }
  }
#endif

final class ReferenceSnap: NSObject, UIScrollViewDelegate {
  var mode = 0
  func scrollViewWillEndDragging(
    _ scrollView: UIScrollView, withVelocity velocity: CGPoint,
    targetContentOffset: UnsafeMutablePointer<CGPoint>
  ) {
    if mode == 2 { return }
    let projected = targetContentOffset.pointee.x
    // With padding the viewing interval is 12...297. The second
    // card starts at 194 after its margin, the third at 600.
    let candidates: [CGFloat] =
      mode == 0
      ? [0, min(300, max(200, projected)), 600]
      : [0, min(303, max(182, projected)), min(600, max(588, projected))]
    var nearest = candidates[0]
    for p in candidates.dropFirst() {
      if abs(p - projected) < abs(nearest - projected)
        || (abs(p - projected) == abs(nearest - projected) && p < nearest)
      {
        nearest = p
      }
    }
    if mode == 0 || abs(nearest - projected) <= 95 {
      targetContentOffset.pointee.x = nearest
    }
  }
}
final class AppearanceChecks {
  weak var host: SessionView?
  var stage = 0, comparisons = 0, failures: [String] = [], ticks = 0
  var paintRevision: UInt64?, lightBorders: [String: [Int]] = [:], paintTicks = 0
  private weak var mountedGradient: CAGradientLayer?
  private weak var firstTile: UIView?
  private weak var materialInset: CALayer?
  let reference = UIScrollView(frame: CGRect(x: 0, y: 0, width: 300, height: 100)),
    snap = ReferenceSnap()
  init(_ host: SessionView) {
    self.host = host
    reference.contentSize = CGSize(width: 900, height: 100)
    reference.delegate = snap
    #if DEVELOPMENT
      if host.seeded("delays-paint-frame") || host.seeded("withholds-paint-frame") {
        host.layer.isHidden = true
      }
    #endif
    DispatchQueue.main.async { self.next() }
  }
  func check(_ test: Bool, _ name: String) {
    comparisons += 1
    if !test { failures.append("stage \(stage) \(name)") }
  }
  func view(_ label: String) -> UIView? {
    host?.views.values.first(where: { $0.accessibilityLabel == label && !($0 is UILabel) })
  }
  func button(_ label: String) -> UIControl? {
    host?.views.values.compactMap { $0 as? UIControl }.first(where: {
      $0.accessibilityLabel == label
    })
  }
  func hit(_ button: UIControl) -> Bool {
    guard let window = host?.window else { return false }
    let r = button.convert(button.bounds, to: window)
    let result = window.hitTest(CGPoint(x: r.midX, y: r.midY), with: nil)
    return result === button || result?.isDescendant(of: button) == true
  }
  func colour(_ c: UIColor?, _ traits: UITraitCollection) -> [CGFloat]? {
    guard let c = c?.resolvedColor(with: traits) else { return nil }
    var r: CGFloat = 0
    var g: CGFloat = 0
    var b: CGFloat = 0
    var a: CGFloat = 0
    guard c.getRed(&r, green: &g, blue: &b, alpha: &a) else { return nil }
    return [r, g, b, a]
  }
  private var observation: NSKeyValueObservation?
  private func readSelection(_ host: SessionView) {
    let readers = host.views.values.compactMap { $0 as? UITextView }
    let token = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
    let words = "word verylongunbrokentoken"
    let mixed = "😀Wide and thin iiiWWW"
    let labels = [words, "https://example.org/very/long/path", token, words, mixed]
    check(readers.compactMap(\.text).sorted() == labels.sorted(), "changed selectable text")
    var samples: [String] = []
    var wordBreaks: [Int]?
    for reader in readers {
      guard let manager = reader.textLayoutManager, let delegate = manager.delegate else {
        check(false, "missing measured breaks")
        continue
      }
      if reader.text == words {
        let breaks = (0..<reader.textStorage.length).filter { offset in
          let location = manager.location(manager.documentRange.location, offsetBy: offset)!
          return delegate.textLayoutManager?(
            manager, shouldBreakLineBefore: location, hyphenating: false) == true
        }
        samples.append("word breaks \(breaks)")
        check(breaks.first == 5, "first break at \(breaks)")
        if let wordBreaks { check(wordBreaks == breaks, "whitespace shifted later breaks") }
        wordBreaks = breaks
      }
      if reader.text == mixed {
        let font = reader.textStorage.attribute(.font, at: 2, effectiveRange: nil) as? UIFont
        samples.append("Latin font \(font?.fontName ?? "")")
        check(
          font?.fontDescriptor.symbolicTraits.contains(.traitMonoSpace) == true,
          "lost monospace after emoji")
      }
      if reader.text == token {
        let board = UIPasteboard.general
        let before = board.changeCount
        reader.selectedRange = NSRange(location: 0, length: reader.textStorage.length)
        reader.copy(nil)
        check(board.changeCount != before && board.string == token, "Copy changed the token")
        reader.selectedRange = NSRange()
      }
      reader.layoutIfNeeded()
      let size = reader.sizeThatFits(
        CGSize(width: reader.bounds.width, height: .greatestFiniteMagnitude))
      let end = reader.endOfDocument
      guard let start = reader.position(from: end, offset: -1),
        let last = reader.textRange(from: start, to: end)
      else {
        check(false, "missing final character")
        continue
      }
      let rect = reader.firstRect(for: last)
      samples.append("\(reader.text!) \(reader.bounds) \(size) \(rect)")
      check(abs(size.height - reader.bounds.height) < 1, "rendered line count differs from layout")
      check(
        !rect.isEmpty && rect.maxY <= reader.bounds.height + 1
          && rect.maxX <= reader.bounds.width + 1, "clipped final glyph")
    }
    guard let advance = button("Advance"),
      let strip = host.views.values.compactMap({ $0 as? UIScrollView }).first(where: {
        $0.contentSize.width >= 600
      })
    else {
      check(false, "date strip missing")
      finish()
      return
    }
    check(strip.contentOffset.x == 0, "initial date")
    var offsets: [CGFloat] = []
    observation = strip.observe(\.contentOffset, options: [.new]) { [weak self] scroll, _ in
      guard let self else { return }
      let x = scroll.contentOffset.x
      offsets.append(x)
      if x == 300 {
        self.observation = nil
        let short = readers.first { $0.text == "Short" }
        let wide = readers.first { $0.text == mixed }
        self.check(
          short != nil && short?.textLayoutManager?.delegate == nil, "old breaks on replacement")
        self.check(
          wide?.bounds.width == 310 && wide?.textLayoutManager?.delegate == nil,
          "old breaks after widening")
        let moved = offsets.contains { $0 > 0 && $0 < 300 }
        self.check(moved != UIAccessibility.isReduceMotionEnabled, "date strip motion")
        self.writePaint([
          "refusal": self.host?.failure?.text ?? "", "failures": self.failures, "samples": samples,
          "offsets": offsets, "reduced": UIAccessibility.isReduceMotionEnabled,
        ])
      }
    }
    advance.sendActions(for: .touchUpInside)
  }

  func next() {
    guard let host = host else { return }
    if host.snapshot == nil || host.acknowledgement != nil {
      ticks += 1
      if ticks > 100 {
        check(false, "did not settle")
        finish()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    ticks = 0
    if CommandLine.arguments.contains("--reader") {
      readSelection(host)
      return
    }
    if CommandLine.arguments.contains("--paint-shadow-owners")
      || CommandLine.arguments.contains("--paint-shadow-route")
    {
      readShadowOwners(host)
      return
    }
    if CommandLine.arguments.contains("--paint-runs")
      || CommandLine.arguments.contains("--paint-glyphs")
    {
      readParagraph(host)
      return
    }
    if CommandLine.arguments.contains("--paint-window") {
      readWindowPaint(host)
      return
    }
    if CommandLine.arguments.contains("--paint-dark")
      || CommandLine.arguments.contains("--paint-viewport")
    {
      readPaintColours(host)
      return
    }
    if CommandLine.arguments.contains("--paint-census") {
      readPaint(host)
      return
    }
    #if HOVER
      if CommandLine.arguments.contains("--hover-button") {
        guard
          let (id, label) = host.views.first(where: {
            type(of: $0.value) == host.tier2TextViewType($0.key)
          }),
          let button = label.superview as? UIControl, let window = host.window
        else {
          check(false, "missing Tier-2 button label")
          finish()
          return
        }
        let effect: ExactSceneEffect? = host.snapshot?.row(id, .effect)
        check(button.alpha == 0.5, "button opacity")
        check(effect == nil, "label has an effect")
        let rect = label.convert(label.bounds, to: window)
        check(
          window.hitTest(CGPoint(x: rect.midX, y: rect.midY), with: nil) === button, "button hit")
        finish()
        return
      }
      if CommandLine.arguments.contains("--appearance-hover") {
        for (name, expected) in [
          ("Enabled hover", true), ("Blocked hover", false),
          ("Disabled hover", false), ("Plain label", false),
        ] {
          let label = host.views.values.compactMap { $0 as? UILabel }.first { $0.text == name }
          check(label?.isUserInteractionEnabled == expected, name)
        }
        finish()
        return
      }
    #endif
    let expectedAlpha: CGFloat = [0, 0.5, 1][stage]
    let fade = UIView()
    fade.alpha = expectedAlpha
    check(view("Fade")?.alpha == fade.alpha, "alpha")
    if let transparent = button("Transparent hit") {
      check(hit(transparent), "opacity changes hit testing")
    } else {
      check(false, "transparent control missing")
    }
    check(view("Blocked")?.isUserInteractionEnabled == false, "parent pointer gate")
    if let blocked = button("Inherited none") {
      check(!blocked.isUserInteractionEnabled, "inherited pointer gate")
      check(!hit(blocked), "inherited pointer hit")
    } else {
      check(false, "blocked control missing")
    }
    if let restored = button("Restored auto") {
      check(restored.isUserInteractionEnabled, "auto restores interaction")
      check(hit(restored), "auto restores hit")
    } else {
      check(false, "restored control missing")
    }
    let disabledTitle = "Authored disabled"
    if let actual = button(disabledTitle),
      !host.seeded("css-disabled-requires-button") || actual is UIButton
    {
      let expected = UIButton(type: .custom)
      let disabled = stage != 1
      expected.isEnabled = !disabled
      expected.alpha = disabled ? 0.4 : 1
      expected.setTitleColor(disabled ? .red : .blue, for: .normal)
      expected.setTitleColor(disabled ? .red : .blue, for: .disabled)
      let native = actual as? UIButton
      let label = actual.subviews.compactMap { $0 as? UILabel }.first { $0.text == disabledTitle }
      if native == nil && disabled && host.seeded("css-disabled-dims") { actual.alpha *= 0.5 }
      check(actual.isEnabled == expected.isEnabled, "disabled state")
      check(abs(actual.alpha - expected.alpha) < 0.000001, "disabled alpha")
      let a = colour(
        native?.titleLabel?.textColor ?? native?.currentTitleColor ?? label?.textColor,
        host.traitCollection)
      let b = colour(expected.currentTitleColor, host.traitCollection)
      check(
        a != nil && b != nil && zip(a!, b!).allSatisfy { abs($0 - $1) < 0.000001 },
        "authored disabled ink")
      if let native {
        check(
          native.configuration != nil || !native.adjustsImageWhenDisabled, "automatic image dimming"
        )
      } else {
        check(
          actual.accessibilityTraits.contains(.notEnabled) == !expected.isEnabled,
          "disabled accessibility")
      }
    } else {
      check(false, "disabled control missing")
    }
    #if SNAP
      if let pages = host.views.values.compactMap({ $0 as? SceneScroll }).first(where: {
        $0.bounds.width == 100 && $0.bounds.height == 40
      }) {
        // The first drag interrupts a previous page. The next stages keep only
        // the two interior barriers and then let a flick pass every page.
        for reverse in [false, true] {
          func x(_ value: CGFloat) -> CGFloat { reverse ? 400 - value : value }
          pages.contentOffset.x = x(stage == 0 ? 60 : 0)
          host.scrollViewWillBeginDragging(pages)
          check(pages.isPagingEnabled == (stage == 0), "native paging selection")
          var page = CGPoint(x: x(stage == 0 ? 200 : 400), y: 0)
          host.scrollViewWillEndDragging(
            pages, withVelocity: CGPoint(x: reverse ? -1 : 1, y: 0), targetContentOffset: &page)
          let expected = x([200, 100, 400][stage])
          check(
            page.x == expected && pages.snapDragOrigin == nil,
            "page at \(page.x) expected \(expected)")
          if stage == 0 {
            checkNarrowRail(host, pages, reverse: reverse)
          }
        }
      } else {
        check(false, "pager missing")
      }
      checkHeaders(host)
      if let scroll = host.views.values.compactMap({ $0 as? UIScrollView }).first(where: {
        $0.bounds.height == 100
      }) {
        check(scroll.delegate === host, "snap delegate attached")
        check(!scroll.isPagingEnabled, "variable positions use the delegate")
        check(abs(scroll.contentSize.width - 900) < 0.5, "scroll extent")
        let dismissal: [UIScrollView.KeyboardDismissMode] = [
          .onDrag, .interactiveWithAccessory, .none,
        ]
        check(scroll.keyboardDismissMode == dismissal[stage], "scroll keyboard dismissal")
        check(
          scroll.contentSize.height <= scroll.bounds.height
            && scroll.alwaysBounceVertical == (dismissal[stage] != .none),
          "vertical drag for keyboard dismissal on fitting content")
        snap.mode = stage
        for x: CGFloat in [0, 90, 150, 240, 280, 350, 450, 550, 600] {
          var actual = CGPoint(x: x, y: 0)
          var expected = actual
          host.scrollViewWillEndDragging(scroll, withVelocity: .zero, targetContentOffset: &actual)
          reference.delegate?.scrollViewWillEndDragging?(
            reference, withVelocity: .zero, targetContentOffset: &expected)
          check(
            abs(actual.x - expected.x) < 0.000001 && actual.y == expected.y,
            "snap at \(x): \(actual.x) expected \(expected.x)")
        }
        let original = scroll.contentInset
        scroll.contentInset = UIEdgeInsets(top: 0, left: 12, bottom: 0, right: 28)
        scroll.layoutIfNeeded()
        // The middle card covers 188...328 without authored spacing.
        // In stage 1 it covers 170...331 with a proximity limit of 245 / 3.
        let probes: [(CGFloat, CGFloat)] =
          stage == 0
          ? [(320, 320), (360, 328), (650, 628)]
          : stage == 1 ? [(88, 88), (89, 170)] : [(360, 360)]
        for (x, expected) in probes {
          var actual = CGPoint(x: x, y: 9)
          host.scrollViewWillEndDragging(scroll, withVelocity: .zero, targetContentOffset: &actual)
          check(
            actual == CGPoint(x: expected, y: 9),
            "inset snap at \(x): \(actual), expected \(expected)")
        }
        scroll.contentInset = original
      } else {
        check(false, "scroll missing")
      }
    #endif
    if stage < 2 {
      button("Toggle disabled")?.sendActions(for: .touchUpInside)
      button("Advance")?.sendActions(for: .touchUpInside)
      stage += 1
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { self.next() }
    } else {
      finish()
    }
  }
  #if SNAP
    private func checkNarrowRail(_ host: SessionView, _ pages: UIScrollView, reverse: Bool) {
      // Use the same five 100-point cards in a port wide enough to disable native paging.
      let rail = NarrowRail(frame: CGRect(x: 0, y: 0, width: 200, height: 40))
      rail.tag = pages.tag
      rail.contentSize = pages.contentSize
      func x(_ offset: CGFloat) -> CGFloat { reverse ? 300 - offset : offset }
      func flick(_ start: CGFloat, interrupting: Bool = false) -> CGFloat {
        rail.contentOffset.x = x(start)
        rail.coasting = interrupting
        MainActor.assumeIsolated { beginSnapDrag(host, rail) }
        rail.contentOffset.x = x(start + 20)
        var target = CGPoint(x: x(300), y: 0)
        host.scrollViewWillEndDragging(
          rail, withVelocity: CGPoint(x: reverse ? -1 : 1, y: 0), targetContentOffset: &target)
        return target.x
      }
      check(flick(0) == x(100), "first narrow stop")
      check(flick(60) == x(100), "a fresh drag starts at the current offset")
      check(flick(90, interrupting: true) == x(200), "interrupted flick advances past \(x(100))")
      check(flick(200) == x(300), "a drag at the stop advances once")
    }
  #endif

  func checkGroupedLines(_ host: SessionView, _ snapshot: Snapshot) {
    let labels = host.views.values.compactMap { $0 as? UILabel }
    guard let label = labels.first(where: { $0.text == "Atlas" }),
      let card = UInt32(exactly: snapshot.parent(snapshot.parent(label.tag))),
      let layer = host.layers[card] ?? host.views[card]?.layer,
      let shape = layer.sublayers?.compactMap({ $0 as? CAShapeLayer }).first,
      let path = shape.path
    else {
      check(false, "missing grouped row separators")
      return
    }
    let table = UITableView(frame: .zero, style: .insetGrouped)
    let inset = max(table.separatorInset.left, table.separatorInset.right)
    func line(_ title: String, _ x: CGFloat?) -> Bool {
      guard let label = labels.first(where: { $0.text == title }),
        let text = snapshot.node(label.tag), let row = snapshot.node(snapshot.parent(label.tag))
      else { return false }
      let y = row.frame.maxY
      func inside(_ x: CGFloat, _ dy: CGFloat = -0.5) -> Bool {
        path.contains(CGPoint(x: x, y: y + dy))
      }
      guard let x else { return !inside(100) }
      let end = row.frame.maxX - inset
      return abs(text.frame.minX - x) < 0.5 && inside(x + 0.5) && !inside(x - 0.5)
        && inside(end - 0.5) && !inside(end + 0.5) && !inside(100, -1.5) && !inside(100, 0.5)
    }
    check(line("Atlas", inset), "plain row separator")
    check(line("Starred", inset + 40), "symbol row separator")
    check(line("Offset", stage == 1 ? 31 : 24), "separator follows title")
    check(line("Custom", nil) && line("Last", nil), "author and end edges")
  }
  func checkHeaders(_ host: SessionView) {
    guard let snapshot = host.snapshot,
      let label = host.views.values.compactMap({ $0 as? UILabel }).first(where: {
        $0.text == "Peaks"
      }),
      let scroll = sequence(first: label as UIView, next: { $0.superview })
        .first(where: { $0 is UIScrollView }) as? UIScrollView
    else {
      check(false, "section missing")
      return
    }
    let headerID = snapshot.parent(label.tag)
    let sectionID = snapshot.parent(headerID)
    guard let header = snapshot.node(headerID), let section = snapshot.node(sectionID),
      let text = snapshot.node(label.tag)
    else {
      check(false, "header geometry missing")
      return
    }
    checkGroupedLines(host, snapshot)
    let natural = section.frame.minY + header.frame.minY
    let bottom = section.frame.maxY - header.frame.height
    let content = scroll.contentSize
    func sample(_ edge: CGFloat, _ expected: CGFloat, _ message: String) {
      scroll.contentOffset.y = edge - scroll.adjustedContentInset.top
      let y = label.convert(label.bounds, to: scroll).minY - text.frame.minY
      check(abs(y - expected) < 0.5, "\(message) at \(y), expected \(expected)")
      scroll.layoutIfNeeded()
    }
    let pins = stage != 1
    sample(0, natural, "natural header")
    sample(60, pins ? 60 : natural, "scrolled header")
    let offset = scroll.contentOffset
    scroll.contentInset.top += 13
    scroll.layoutIfNeeded()
    let edge = scroll.bounds.minY + scroll.adjustedContentInset.top
    let y = label.convert(label.bounds, to: scroll).minY - text.frame.minY
    check(abs(y - (pins ? edge : natural)) < 0.5, "adjusted edge")
    scroll.contentInset.top -= 13
    scroll.contentOffset = offset
    host.refreshAppearance()
    let container = host.views[UInt32(headerID)]
    check(!pins || container?.layer.backgroundColor != nil, "header ground after refresh")
    if let view = container {
      let hit = scroll.hitTest(CGPoint(x: scroll.bounds.midX, y: 75), with: nil)
      check(
        !pins || hit === view || hit?.isDescendant(of: view) == true, "row under header took hit")
    } else {
      check(!pins, "missing header container")
    }
    sample(bottom + 15, pins ? bottom : natural, "end of section")
    check(scroll.contentSize == content, "pinning changed content size")
    sample(60, pins ? 60 : natural, "return to section")
    guard
      let middle = host.views.values.compactMap({ $0 as? UILabel }).first(where: {
        $0.text == "Valleys"
      }),
      let box = middle.superview, let parent = box.superview,
      let middleSlot = snapshot.node(box.tag)?.frame,
      let middleSection = snapshot.node(parent.tag)?.frame
    else {
      check(false, "missing middle section")
      return
    }
    let start = middleSection.minY + middleSlot.minY
    if pins {
      let inset = scroll.contentInset
      scroll.contentInset.top += start - bottom + 8
      for from in [bottom + 5, middleSection.maxY + 90] {
        scroll.contentOffset.y = from - scroll.adjustedContentInset.top
        sample(start + 1, bottom, "outgoing header under the bar")
        check(scroll.bounds.minY < bottom, "outgoing header outside the clip")
        let pinned = box.convert(box.bounds, to: scroll).minY
        check(abs(pinned - start - 1) < 0.5, "incoming header missed the edge")
        host.refreshAppearance()
        sample(start + 1, bottom, "outgoing header after refresh")
      }
      scroll.contentInset = inset
    }
    let hover = box.gestureRecognizers?.contains { $0 is UIHoverGestureRecognizer && $0.isEnabled }
    check(hover == true, "native header hover")
    scroll.contentOffset.y = start + 60 - scroll.adjustedContentInset.top
    let contact = scroll.hitTest(CGPoint(x: scroll.bounds.midX, y: start + 65), with: nil)
    check(contact === box || contact?.isDescendant(of: box) == true, "touch through hover header")
    for refresh in [false, true] {
      scroll.contentOffset.y = middleSection.maxY + 90 - scroll.adjustedContentInset.top
      if refresh { host.refreshAppearance() }
      scroll.contentOffset.y = start - 32 - scroll.adjustedContentInset.top
      let restored = box.convert(box.bounds, to: scroll).minY
      check(abs(restored - start) < 0.5, "middle slot after reverse jump refresh=\(refresh)")
    }
  }
  func readParagraph(_ host: SessionView) {
    func report() {
      writePaint([
        "refusal": host.failure?.text ?? "", "comparisons": comparisons, "failures": failures,
      ])
    }
    guard let snapshot = host.snapshot,
      let pair = host.views.first(where: { $0.value.accessibilityIdentifier == "runs" })
    else {
      check(false, "missing paragraph")
      report()
      return
    }
    if paintRevision == snapshot.header.revision {
      paintTicks += 1
      if paintTicks >= 100 {
        check(false, "paragraph update did not settle")
        report()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    if CommandLine.arguments.contains("--paint-glyphs") {
      let view = pair.value
      check(type(of: view) == host.tier2TextViewType(pair.key), "expected a shaped paragraph")
      let width = Int(view.bounds.width)
      let height = Int(view.bounds.height)
      guard
        let ctx = CGContext(
          data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
        let bytes = ctx.data?.assumingMemoryBound(to: UInt8.self)
      else {
        check(false, "empty paragraph")
        report()
        return
      }
      view.layer.render(in: ctx)
      let yellow = stride(from: 0, to: width * height * 4, by: 4).contains { i in
        bytes[i] > 240 && bytes[i + 1] > 200 && bytes[i + 2] < 20
      }
      check(yellow == (stage == 0), "unexpected highlight")
      if stage == 0 {
        paintRevision = snapshot.header.revision
        stage += 1
        button("Advance")?.sendActions(for: .touchUpInside)
        DispatchQueue.main.async { self.next() }
      } else {
        report()
      }
      return
    }
    guard let label = pair.value as? UILabel else {
      check(false, "expected a label")
      report()
      return
    }
    // Updating the rest of the scene can remount the whole stack, hiding incremental order bugs.
    if paintRevision == nil {
      checkShadowStack(host, added: false)
      paintRevision = snapshot.header.revision
      button("Add inset")?.sendActions(for: .touchUpInside)
      DispatchQueue.main.async { self.next() }
      return
    }
    checkMountedPaint(host)
    let reply = host.views.values.first { $0.accessibilityIdentifier == "reply" } as? UILabel
    if stage < 2 {
      let expected = "bold and code\n\n• item one\n• item two"
      check(reply?.text == expected, "Markdown list \(reply?.text ?? "")")
      if let runs = reply?.attributedText, runs.string == expected {
        let bold = runs.attribute(.font, at: stage == 0 ? 0 : 9, effectiveRange: nil) as? UIFont
        let code = runs.attribute(.font, at: stage == 0 ? 9 : 0, effectiveRange: nil) as? UIFont
        check(bold?.fontDescriptor.symbolicTraits.contains(.traitBold) == true, "missing bold")
        check(code?.fontDescriptor.symbolicTraits.contains(.traitMonoSpace) == true, "missing code")
      } else {
        check(false, "missing Markdown attributes")
      }
    } else {
      check(reply?.text == "`bold` and **code** - item one - item two", "markup stayed enabled")
    }
    let nested = host.views.values.first { $0.accessibilityIdentifier == "nestedReply" } as? UILabel
    let nestedRuns = nested?.attributedText
    let tree =
      nestedRuns?.string == "Read 🌲 tree"
      ? nestedRuns?.attribute(.font, at: 8, effectiveRange: nil) as? UIFont : nil
    check(tree?.fontDescriptor.symbolicTraits.contains(.traitBold) == true, "nested Markdown font")
    let text = stage == 2 ? "Known peak" : "Known tree 🌲"
    check(label.text == text, "paragraph text \(label.text ?? "")")
    check(label.bounds.height > 0, "paragraph has no height")
    let exposed = host.accessibleContent(pair.key).compactMap { $0 as? UILabel }
    check(exposed.count == 1 && exposed.first === label, "exposed \(exposed.count) labels")
    let links = host.accessibleContent(nil).compactMap { $0 as? UIControl }.filter {
      $0.accessibilityIdentifier == "park"
    }
    check(links.count == 1 && links.first?.isAccessibilityElement == true, "missing nested link")
    #if HREFS
      let reference = host.views.first { $0.value.accessibilityIdentifier == "reference" }
      let order = host.accessibleContent(reference?.key).map {
        ($0 as? UIView)?.accessibilityIdentifier ?? "-"
      }
      check(order == ["reference", "park", "map"], "reference order \(order)")
      let ref = (reference?.value as? UILabel)?.attributedText
      // Contract gives nested links the LinkText role, which uses the host tint on iOS.
      let expected: [(Int, UIColor)] = [
        (0, .label), (6, host.tintColor), (11, .label), (14, host.tintColor),
        (17, UIColor(red: 170.0 / 255, green: 51.0 / 255, blue: 34.0 / 255, alpha: 1)),
      ]
      for (offset, referenceInk) in expected {
        let ink =
          ref?.string == "Visit Park or Maps"
          ? ref?.attribute(.foregroundColor, at: offset, effectiveRange: nil) as? UIColor : nil
        check(
          colour(ink, host.traitCollection) == colour(referenceInk, host.traitCollection),
          "nested link ink at \(offset)")
      }
      let guide = host.views.values.first { $0.accessibilityIdentifier == "guide" }
      let title = (guide as? TextControl)?.label.attributedText
      let base =
        title?.string == "Park guide"
        ? title?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor : nil
      check(
        colour(base, host.traitCollection) == colour(.link, host.traitCollection),
        "missing default link colour")
      let ink =
        title?.string == "Park guide"
        ? title?.attribute(.foregroundColor, at: 5, effectiveRange: nil) as? UIColor : nil
      let rgba = colour(ink, host.traitCollection)?.map { Int(($0 * 255).rounded()) }
      check(
        rgba == (stage == 0 ? [170, 51, 34, 255] : [17, 102, 51, 255]),
        "link title ink \(String(describing: rgba))")
    #endif
    // Reproduce the mounted state just after removal of a span's explicit name.
    if let span = host.views.first(where: { $0.value.accessibilityIdentifier == "span" }) {
      span.value.accessibilityLabel = "Previous name"
      host.accessCustom.insert(span.key)
      host.update(span.key)
      let elements = host.accessibleContent(nil, forAutomation: true)
      check(
        elements.contains { ($0 as? UIView) === span.value }
          && span.value.accessibilityLabel == "Mount",
        "obsolete span name \(span.value.accessibilityLabel ?? "")")
    } else {
      check(false, "missing span")
    }
    for key in ["listOwner", "nestedListOwner"] {
      let list = host.views.first { $0.value.accessibilityIdentifier == key }
      let labels = host.accessibleContent(list?.key).compactMap { $0 as? UILabel }.filter {
        $0 !== list?.value
      }
      check(
        list?.value.isAccessibilityElement == false && labels.count == 2
          && labels.compactMap { $0.text?.trimmingCharacters(in: .whitespaces) } == [
            "Park", "guide",
          ],
        "missing text inside \(key), found \(labels.count) labels")
    }
    let transparent = host.views.first { $0.value.accessibilityIdentifier == "transparent" }
    let items = host.accessibleContent(transparent?.key)
    check(
      items.count == 1 && (items.first as? UIView) === transparent?.value
        && transparent?.value.accessibilityLabel == "Landmark",
      "expected one named paragraph through the presentational span, got \(items.count)")
    let automation = host.accessibleContent(pair.key, forAutomation: true)
    let words = automation.compactMap { $0 as? UILabel }.filter {
      $0.accessibilityIdentifier == "word"
    }
    check(
      words.count == 1 && words.first?.text == (stage == 2 ? "peak" : "tree"),
      "nested word missing from automation")
    check(label.accessibilityLabel == text, "accessible text \(label.accessibilityLabel ?? "")")
    for (key, expected) in [
      ("named", "Mountain"), ("speech", "Park tree"), ("spokenLink", "Park tree"),
      ("guide", "Park guide"),
    ] {
      let view = host.views.values.first { $0.accessibilityIdentifier == key }
      check(view?.accessibilityLabel == expected, "\(key) label \(view?.accessibilityLabel ?? "")")
    }
    if let runs = label.attributedText, runs.string == text {
      let font = runs.attribute(.font, at: 6, effectiveRange: nil) as? UIFont
      let expected = UIFont.systemFont(ofSize: 17, weight: stage == 0 ? .semibold : .regular)
      check(font == expected, "run font \(String(describing: font))")
      for offset in [0, 6] {
        let fill = runs.attribute(.backgroundColor, at: offset, effectiveRange: nil) as? UIColor
        let background = colour(fill, host.traitCollection)?.map { Int(($0 * 255).rounded()) }
        let highlighted = offset == 6 && stage == 0
        check(
          highlighted ? background == [255, 221, 0, 255] : (background?.last ?? 0) == 0,
          "run background at \(offset) in stage \(stage): \(String(describing: background))")
        let ink = runs.attribute(.foregroundColor, at: offset, effectiveRange: nil) as? UIColor
        let rgba = colour(ink, host.traitCollection)?.map { Int(($0 * 255).rounded()) }
        let expected =
          offset == 0
          ? [17, 51, 85, 255]
          : (stage == 0 ? [170, 51, 34, 255] : [17, 102, 51, 255])
        check(rgba == expected, "run ink \(offset) \(String(describing: rgba))")
      }
    } else {
      check(false, "missing attributed paragraph")
    }
    guard stage < 2 else {
      checkInheritedShadows(host, finish: report)
      return
    }
    paintRevision = snapshot.header.revision
    stage += 1
    button("Advance")?.sendActions(for: .touchUpInside)
    DispatchQueue.main.async { self.next() }
  }
  private func visibleInSnapshot(_ child: CALayer, _ parent: CALayer) -> Bool {
    guard
      let ctx = CGContext(
        data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
      let pixel = ctx.data?.assumingMemoryBound(to: UInt8.self)
    else { return false }
    // render(in:) follows array order and omits shadows. Mark the carrier for this sample.
    let background = child.backgroundColor
    defer { child.backgroundColor = background }
    child.backgroundColor = UIColor.green.cgColor
    ctx.translateBy(x: -child.frame.midX, y: -child.frame.midY)
    parent.render(in: ctx)
    return pixel[1] > 240 && pixel[0] < 16 && pixel[2] < 16
  }
  private func checkShadowStack(_ host: SessionView, added: Bool) {
    if let stack = host.views.values.first(where: { $0.accessibilityIdentifier == "shadowStack" }) {
      if let first = stack.subviews.first(where: { $0.accessibilityIdentifier == "rankedFirst" }),
        let last = stack.subviews.first(where: { $0.accessibilityIdentifier == "rankedLast" })
      {
        check(
          first.frame == last.frame && first.layer.zPosition > last.layer.zPosition
            && visibleInSnapshot(first.layer, stack.layer),
          "changing the inset covered a higher-ranked sibling")
      } else {
        check(false, "missing ranked siblings")
      }
      let child = host.layers.values.first { $0.superlayer === stack.layer }
      if !added {
        check(child == nil, "none mounted a shadow")
      } else if let child, let earlier = stack.subviews.first {
        check(
          child.frame == earlier.frame && child.frame.origin == CGPoint(x: 65, y: 13),
          "inset lost its viewless column's offset")
        check(
          child.zPosition == earlier.layer.zPosition && visibleInSnapshot(child, stack.layer),
          "inset behind the earlier sibling")
        let point = CGPoint(x: 5, y: child.bounds.midY)
        check(
          child.sublayers?.first?.shadowPath?.contains(point) == (stage == 2),
          "inset missed its spread change")
      } else {
        check(false, "missing shadow or earlier sibling")
      }
    } else {
      check(false, "missing shadow stack")
    }
  }
  private func checkMountedPaint(_ host: SessionView) {
    func gradient(in view: UIView) -> CAGradientLayer? {
      view.layer.sublayers?.first(where: { $0 is CAGradientLayer }) as? CAGradientLayer
    }
    if let advance = button("Advance"), let owner = advance.superview,
      let gradient = gradient(in: owner)
    {
      if stage == 0 { mountedGradient = gradient }
      check(gradient === mountedGradient, "resize replaced the gradient")
      check(
        gradient.zPosition < advance.layer.zPosition && advance.layer.zPosition < 0,
        "gradient covered a button with negative z-index")
      check(
        gradient.frame == owner.bounds
          && owner.bounds.size == CGSize(width: stage == 1 ? 260 : 220, height: 58),
        "gradient missed mounted bounds")
    } else {
      check(false, "missing gradient behind the button")
    }
    let size = stage == 0 ? CGSize(width: 417, height: 116) : CGSize(width: 220, height: 58)
    if let tile = host.views.values.first(where: { $0.accessibilityIdentifier == "shadowTile" }),
      let fill = gradient(in: tile),
      let child = host.layers.values.first(where: { $0.superlayer === tile.layer })
    {
      if stage == 0 { firstTile = tile }
      if stage == 1 { check(tile === firstTile, "tile was not recycled") }
      check(fill.frame == tile.bounds && tile.bounds.size == size, "gradient kept recycled bounds")
      var dark = host.traitCollection.userInterfaceStyle == .dark
      #if COLOUR_SCOPES
        if let _: ExactSceneColourScope = host.snapshot?.row(UInt32(tile.tag), .colourscope) {
          dark = stage == 2
        }
      #endif
      let stop = (fill.colors as? [CGColor])?.first.map { UIColor(cgColor: $0) }
      let ramp = colour(stop, tile.traitCollection)?.map { Int(($0 * 255).rounded()) }
      check(
        ramp == (dark ? [38, 53, 125, 255] : [45, 144, 130, 255]),
        "gradient missed the recycled scope")
      let ink = child.sublayers?.first?.shadowColor.map { UIColor(cgColor: $0) }
      let rgba = colour(ink, tile.traitCollection)?.map { Int(($0 * 255).rounded()) }
      check(
        rgba == (dark ? [255, 221, 32, 255] : [20, 103, 61, 255]),
        "inset kept the old scheme \(String(describing: rgba))")
      check(
        child.zPosition > fill.zPosition && child.sublayers?.first?.shadowPath != nil,
        "missing inset shadow above the gradient")
      check(visibleInSnapshot(child, tile.layer), "snapshot covered the first child")
    } else {
      check(false, "missing gradient or layer-only child")
    }
    checkShadowStack(host, added: true)
    if let outer = host.views.values.first(where: { $0.accessibilityIdentifier == "rankHost" }),
      let later = host.views.values.first(where: { $0.accessibilityIdentifier == "laterChild" }),
      let owner = later.superview,
      let first = host.layers.values.first(where: { $0.superlayer === owner.layer })
    {
      check((owner === outer) == (stage != 2), "gradient did not change the wrapper tier")
      check(
        first.zPosition == later.layer.zPosition && (first.zPosition == 0) == (stage == 2),
        "inset kept the old wrapper rank")
    } else {
      check(false, "missing shadow or later sibling")
    }
    let stack = host.views.values.first { $0.accessibilityIdentifier == "materialStack" }
    if let stack,
      let earlier = host.views.values.first(where: { $0.accessibilityIdentifier == "opaqueChild" }),
      let raised = host.views.values.first(where: { $0.accessibilityIdentifier == "raisedChild" }),
      let lower = host.views.values.first(where: { $0.accessibilityIdentifier == "lowerChild" }),
      let owner = earlier.superview,
      let inset = host.layers.values.first(where: { $0.superlayer === owner.layer })
    {
      if stage == 0 { materialInset = inset }
      check((owner === stack) == (stage == 1), "material did not switch containers")
      check(inset === materialInset, "material replaced the inset")
      check(stack.layer.sublayers?.first is CAGradientLayer, "gradient covered the material")
      check(
        inset.frame == earlier.frame && visibleInSnapshot(inset, stack.layer),
        "material hid the inset behind its sibling")
      check(
        raised.superview === owner && lower.superview === owner && raised.frame == lower.frame
          && raised.layer.zPosition > lower.layer.zPosition
          && visibleInSnapshot(raised.layer, stack.layer),
        "material hid the higher-ranked child")
    } else {
      check(false, "missing material or inset")
    }
  }
  private func checkInheritedShadows(_ host: SessionView, finish: @escaping () -> Void) {
    func box(_ name: String) -> UIView? {
      host.views.values.first { $0.accessibilityIdentifier == name }
    }
    guard let scope = box("shadowScope"), let direct = box("directShadow"),
      let owner = box("shadowOwner"), let control = box("pressShadow") as? UIControl,
      let carrier = host.layers.values.first(where: { $0.superlayer === owner.layer }),
      let material = box("shadowMaterial"),
      let effect = material.subviews.compactMap({ $0 as? UIVisualEffectView }).first,
      let wrapped = host.layers.values.first(where: { $0.superlayer === effect.contentView.layer })
    else {
      check(false, "missing shadow owners")
      finish()
      return
    }
    func inset(_ layer: CALayer) -> [Int]? {
      let shadow = layer.sublayers?.first(where: { $0.shadowPath != nil })
      let ink = shadow?.shadowColor.map { UIColor(cgColor: $0) }
      return colour(ink, scope.traitCollection)?.map { Int(($0 * 255).rounded()) }
    }
    // A controller can change the inherited scheme without publishing another scene.
    func apply(_ styles: ArraySlice<UIUserInterfaceStyle>) {
      guard let style = styles.first else {
        finish()
        return
      }
      scope.overrideUserInterfaceStyle = style
      if #available(iOS 17, *) { scope.updateTraitsIfNeeded() }
      DispatchQueue.main.async {
        let scheme = style == .unspecified ? host.traitCollection.userInterfaceStyle : style
        let expected = scheme == .dark ? [255, 221, 32, 255] : [20, 103, 61, 255]
        self.check(
          direct.traitCollection.userInterfaceStyle == scheme
            && owner.traitCollection.userInterfaceStyle == scheme
            && control.traitCollection.userInterfaceStyle == scheme
            && effect.contentView.traitCollection.userInterfaceStyle == scheme,
          "inherited scheme did not arrive")
        self.check(inset(direct.layer) == expected, "direct shadow ignored the delivered scheme")
        self.check(inset(carrier) == expected, "layer shadow ignored the delivered scheme")
        self.check(
          inset(control.layer) == expected, "pressable shadow ignored the delivered scheme")
        self.check(inset(wrapped) == expected, "material shadow ignored the delivered scheme")
        apply(styles.dropFirst())
      }
    }
    apply([.light, .dark, .unspecified])
  }
  private func readShadowOwners(_ host: SessionView) {
    let revision = host.snapshot?.header.revision
    func report() {
      writePaint([
        "refusal": host.failure?.text ?? "", "comparisons": comparisons, "failures": failures,
      ])
    }
    typealias Owner = (name: String, view: UIView, layer: CALayer, controller: UIViewController?)
    var owners: [Owner] = []
    if CommandLine.arguments.contains("--paint-shadow-route") {
      #if NAVIGATION
        guard let controller = host.controllers.values.first,
          let content = controller.view as? SceneContent, host.views.isEmpty,
          let layer = host.layers.values.first(where: { $0.superlayer === content.layer })
        else {
          check(false, "expected a route containing only the shadow layer")
          report()
          return
        }
        owners.append(("route", content, layer, controller))
      #else
        check(false, "missing route controller")
      #endif
    } else {
      for name in ["press", "link", "scroll", "button", "text", "image"] {
        guard let (id, view) = host.views.first(where: { $0.value.accessibilityIdentifier == name })
        else {
          check(false, "missing shadow owner " + name)
          continue
        }
        owners.append((name, view, host.layers[id] ?? view.layer, nil))
      }
    }
    // Change one owner at a time. A shared ancestor would let another view's
    // callback repaint this shadow and conceal the missed appearance change.
    let styles: [UIUserInterfaceStyle] = [.light, .dark, .unspecified]
    func apply(_ step: Int) {
      guard step < owners.count * styles.count else {
        report()
        return
      }
      let owner = owners[step / styles.count]
      let style = styles[step % styles.count]
      if let controller = owner.controller {
        controller.overrideUserInterfaceStyle = style
        if #available(iOS 17, *) { controller.updateTraitsIfNeeded() }
      } else {
        owner.view.overrideUserInterfaceStyle = style
      }
      if #available(iOS 17, *) { owner.view.updateTraitsIfNeeded() }
      DispatchQueue.main.async {
        let scheme = style == .unspecified ? host.traitCollection.userInterfaceStyle : style
        let expected = scheme == .dark ? [255, 221, 32, 255] : [20, 103, 61, 255]
        let shadow = owner.layer.sublayers?.first { $0.shadowPath != nil }
        let ink = shadow?.shadowColor.map { UIColor(cgColor: $0) }
        let rgba = self.colour(ink, owner.view.traitCollection)?.map { Int(($0 * 255).rounded()) }
        let name = owner.name + " style " + String(style.rawValue)
        self.check(host.snapshot?.header.revision == revision, name + " published another scene")
        self.check(owner.view.traitCollection.userInterfaceStyle == scheme, name + " missed traits")
        self.check(rgba == expected, name + " shadow " + String(describing: rgba))
        apply(step + 1)
      }
    }
    apply(0)
  }

  func readViewportPaint(_ host: SessionView) {
    guard let window = host.window, let screen = window.rootViewController?.view,
      let revision = host.snapshot?.header.revision, let advance = button("Advance")
    else {
      check(false, "missing viewport or button")
      finish()
      return
    }
    func sample(_ style: UIUserInterfaceStyle, _ grouped: Bool) {
      window.overrideUserInterfaceStyle = style
      if #available(iOS 17, *) { window.updateTraitsIfNeeded() }
      window.layoutIfNeeded()
      let traits = screen.traitCollection
      let actual = colour(screen.backgroundColor, traits)?.map { Int(($0 * 255).rounded()) }
      let system = colour(.systemBackground, traits)?.map { Int(($0 * 255).rounded()) }
      let expected = grouped ? (style == .dark ? [0, 0, 0, 255] : [242, 242, 247, 255]) : system
      check(actual == expected, "window fill \(String(describing: actual))")
      check(host.frame == screen.safeAreaLayoutGuide.layoutFrame, "safe frame")
      check(hit(advance), "button hit")
    }
    if stage == 0 {
      sample(.light, true)
      sample(.dark, true)
    }
    sample(.light, stage == 0 || stage == 4)
    guard stage < 4 else {
      writePaint([
        "refusal": host.failure?.text ?? "", "failures": failures, "comparisons": comparisons,
      ])
      return
    }
    paintRevision = revision
    stage += 1
    advance.sendActions(for: .touchUpInside)
    DispatchQueue.main.async { self.next() }
  }
  func readWindowPaint(_ host: SessionView) {
    guard let snapshot = host.snapshot, let window = host.window else {
      check(false, "window paint did not mount")
      finish()
      return
    }
    let layers = host.layers
    var samples: [String: [String: [Int]]] = [:]
    func sample(_ stage: String) {
      if #available(iOS 17, *) { window.updateTraitsIfNeeded() }
      window.layoutIfNeeded()
      var reads: [String: [Int]] = [:]
      func read(_ key: String, _ ink: CGColor?) {
        guard let ink, let rgba = colour(UIColor(cgColor: ink), host.traitCollection) else {
          return
        }
        reads[key] = rgba.map { Int(($0 * 255).rounded()) }
      }
      for (id, layer) in layers where layer === host.layers[id] && layer.superlayer != nil {
        let name = snapshot.name(id)
        read(name, layer.backgroundColor)
        read(name + "-border", layer.borderColor)
        if name == "first" {
          let shadows = (layer.sublayers ?? []).filter { $0.shadowPath != nil }
          read("first-shadow", shadows.last?.shadowColor)
          read("first-under", shadows.first?.shadowColor)
          reads["inset-opacity"] = shadows.map { Int(($0.shadowOpacity * 255).rounded()) }
          // The first declared inset sits on top. Only its shadow may paint the spread.
          for (index, caster) in shadows.enumerated() {
            let y = caster.bounds.midY
            reads["caster-\(index)"] =
              [2, 6, 40].map { x in
                caster.shadowPath?.contains(CGPoint(x: x, y: y)) == true ? 1 : 0
              } + [caster.backgroundColor == nil && (caster as? CAShapeLayer)?.path == nil ? 1 : 0]
          }
        }
      }
      for id in host.views.keys where host.layers[id] == nil {
        guard let layer = host.directBoxPaint(id), layer.superlayer != nil else { continue }
        read(snapshot.name(id), layer.backgroundColor)
      }
      samples[stage] = reads
    }
    window.overrideUserInterfaceStyle = .light
    sample("initial")
    window.overrideUserInterfaceStyle = .dark
    sample("window dark")
    window.overrideUserInterfaceStyle = .light
    sample("window light")
    // A sheet can finish inheriting its appearance after the host's layout pass.
    // Only the card changes traits. Its controller and scene revision stay put.
    if let card = view("first") {
      for (style, stage) in [
        (UIUserInterfaceStyle.dark, "box dark"), (.unspecified, "box inherited"),
      ] {
        #if DEVELOPMENT
          let before = host.revisionWork["scope-paint"]?.count ?? 0
        #endif
        card.overrideUserInterfaceStyle = style
        sample(stage)
        #if DEVELOPMENT
          let paints = (host.revisionWork["scope-paint"] ?? []).dropFirst(before)
          check(paints.map(Int.init) == [card.tag], "\(stage) repainted \(paints)")
        #endif
      }
    }
    // Let the route inherit the new appearance after the session has laid out.
    if let button = button("Dark"),
      let route = sequence(first: button as UIResponder, next: \.next)
        .first(where: { $0 is UIViewController }) as? UIViewController
    {
      route.overrideUserInterfaceStyle = .light
      window.overrideUserInterfaceStyle = .dark
      sample("route pinned")
      route.overrideUserInterfaceStyle = .unspecified
      sample("route inherited")
    }
    func choose(_ labels: ArraySlice<String>) {
      guard let label = labels.first else {
        writePaint([
          "fills": samples, "refusal": host.failure?.text ?? "", "failures": failures,
          "systemDark": window.windowScene?.traitCollection.userInterfaceStyle == .dark,
          "inherits": window.overrideUserInterfaceStyle == .unspecified,
        ])
        return
      }
      button(label)?.sendActions(for: .touchUpInside)
      DispatchQueue.main.async {
        sample(label)
        choose(labels.dropFirst())
      }
    }
    choose(["Light", "Dark", "System"])
  }
  func readPaintColours(_ host: SessionView) {
    guard let snapshot = host.snapshot else { return }
    let revision = snapshot.header.revision
    if paintRevision == revision {
      paintTicks += 1
      if paintTicks >= 100 {
        check(false, "paint colour revision did not settle")
        finish()
        return
      }
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    if CommandLine.arguments.contains("--paint-viewport") {
      readViewportPaint(host)
      return
    }
    var borders: [String: [Int]] = [:]
    for id in snapshot.all {
      let name = snapshot.name(id)
      guard name == "Uniform border" || name == "Separator",
        let layer = host.layers[id],
        let ink = layer.borderColor ?? layer.sublayers?.first?.backgroundColor,
        let rgba = colour(UIColor(cgColor: ink), host.traitCollection)
      else { continue }
      borders[name] = rgba.map { Int(($0 * 255).rounded()) }
    }
    if paintRevision == nil {
      paintRevision = revision
      lightBorders = borders
      guard let toggle = button("Dark paint") else {
        check(false, "paint scheme button missing")
        finish()
        return
      }
      toggle.sendActions(for: .touchUpInside)
      DispatchQueue.main.async { self.next() }
      return
    }
    writePaint(["light": lightBorders, "dark": borders, "refusal": host.failure?.text ?? ""])
  }
  func readPaint(_ host: SessionView) {
    guard let snapshot = host.snapshot, let window = host.window else {
      check(false, "paint did not mount")
      finish()
      return
    }
    var kinds: [String: Any] = [:]
    #if DEVELOPMENT
      let start = CACurrentMediaTime()
      var repeated: [UInt32] = []
    #endif
    for id in snapshot.all {
      let name = snapshot.name(id)
      let mounted =
        name == "Clipped content"
        ? host.views[id]?.layer : host.layers[id] ?? host.directBoxPaint(id)
      if let layer = mounted,
        !name.isEmpty, layer.superlayer != nil
      {
        // CSS admits a 16-point box for these borders. Exercise a smaller scene box.
        if name == "Overlapping square bands", let paint: ExactScenePaint = snapshot.row(id, .paint)
        {
          CATransaction.begin()
          CATransaction.setDisableActions(true)
          var frame = layer.frame
          frame.size.height = 10
          layer.frame = frame
          host.paint(paint, frame.size, on: layer)
          CATransaction.commit()
        }
        let frame = layer.convert(layer.bounds, to: window.layer)
        let coordinates = [frame.minX, frame.minY, frame.width, frame.height].map(Double.init)
        var reading: [String: Any] = ["frame": coordinates]
        #if DEVELOPMENT
          if host.seeded("adds-plain-paint-sublayer"),
            ["Plain", "Uniform border", "Separator"].contains(name)
          {
            layer.addSublayer(CALayer())
          }
          reading["counts"] = host.paintCensus([layer])
          if name.hasPrefix("Repeated separator ") {
            repeated.append(id)
            continue
          }
        #endif
        kinds[name] = reading
      }
    }
    var report: [String: Any] = [
      "kinds": kinds, "scale": window.screen.scale,
      "refusal": host.failure?.text ?? "",
    ]
    #if DEVELOPMENT
      report["counts"] = host.paintCensus([window.layer])
      report["milliseconds"] = (CACurrentMediaTime() - start) * 1000
      func mountedPaintLayers() -> [[CALayer]] {
        repeated.map { id in
          guard let layer = host.layers[id], layer.superlayer != nil else { return [] }
          return host.paintLayers([layer])
        }
      }
      report["restyles"] = [1, 8].map { count -> [String: Any] in
        let previous = mountedPaintLayers()
        let started = CACurrentMediaTime()
        for id in repeated.prefix(count) {
          // Exercise layer reuse on repaint even when the style inputs are identical.
          if let layer = host.layers[id] {
            host.paintCache.removeValue(forKey: ObjectIdentifier(layer))
          }
          host.style(id)
          if host.seeded("replaces-mounted-paint-root"), let original = host.layers[id],
            let parent = original.superlayer
          {
            let replacement = CALayer()
            replacement.frame = original.frame
            replacement.sublayers = original.sublayers
            parent.replaceSublayer(original, with: replacement)
            host.layers[id] = replacement
          }
        }
        let milliseconds = (CACurrentMediaTime() - started) * 1000
        let next = mountedPaintLayers()
        let allocated = zip(previous, next).map { old, new in
          new.filter { layer in !old.contains(where: { $0 === layer }) }.count
        }
        let preserved = zip(previous, next).map { old, new in
          !old.isEmpty && old.count == new.count && zip(old, new).allSatisfy { $0 === $1 }
        }
        return [
          "changed": min(count, repeated.count), "milliseconds": milliseconds,
          "allocated": allocated, "preserved": preserved,
        ]
      }
    #endif
    #if DEVELOPMENT
      if host.seeded("delays-paint-frame") { releasePaintAfterBlankCapture() }
    #endif
    writePaint(report)
  }
  #if DEVELOPMENT
    private func releasePaintAfterBlankCapture() {
      guard let host else { return }
      let cue = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("release-paint-frame")
      guard FileManager.default.fileExists(atPath: cue.path) else {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
          self?.releasePaintAfterBlankCapture()
        }
        return
      }
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      host.layer.isHidden = false
      CATransaction.commit()
    }
  #endif
  func writePaint(_ report: [String: Any]) {
    let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("appearance.json")
    try! JSONSerialization.data(withJSONObject: report).write(to: url, options: .atomic)
  }
  func finish() {
    let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
      .appendingPathComponent("appearance.json")
    try! JSONSerialization.data(withJSONObject: ["comparisons": comparisons, "failures": failures])
      .write(to: path, options: .atomic)
  }
}

#if APPEARANCE
  extension SessionView {
    func directBoxPaint(_ id: UInt32) -> CALayer? {
      guard let box = views[id] as? SceneBox, box.layer.backgroundColor != nil else { return nil }
      return box.layer
    }

    #if DEVELOPMENT
      func paintLayers(_ roots: [CALayer]) -> [CALayer] {
        var pending = roots
        var result: [CALayer] = []
        var seen = Set<ObjectIdentifier>()
        while let layer = pending.popLast() {
          guard seen.insert(ObjectIdentifier(layer)).inserted else { continue }
          result.append(layer)
          if let mask = layer.mask { pending.append(mask) }
          pending.append(contentsOf: layer.sublayers ?? [])
        }
        return result
      }

      func paintCensus(_ roots: [CALayer]) -> [String: Int] {
        var painted = Set(layers.values.map(ObjectIdentifier.init))
        painted.formUnion(views.keys.compactMap(directBoxPaint).map(ObjectIdentifier.init))
        let clipped = Set(
          views.compactMap { (id, view) -> ObjectIdentifier? in
            let clip: ExactSceneClipRect? = snapshot?.row(id, .cliprect)
            return clip.map { _ in ObjectIdentifier(view.layer) }
          })
        var counts = [
          "painted": 0, "masks": 0, "shapes": 0, "bounds": 0, "clipMasks": 0, "sublayers": 0,
        ]
        for layer in paintLayers(roots) {
          let id = ObjectIdentifier(layer)
          if painted.contains(id) {
            counts["painted", default: 0] += 1
            counts["sublayers", default: 0] += layer.sublayers?.count ?? 0
          }
          if layer is CAShapeLayer { counts["shapes", default: 0] += 1 }
          if layer.masksToBounds { counts["bounds", default: 0] += 1 }
          if layer.mask != nil {
            counts["masks", default: 0] += 1
            if clipped.contains(id) { counts["clipMasks", default: 0] += 1 }
          }
        }
        return counts
      }
    #endif
  }
#endif
