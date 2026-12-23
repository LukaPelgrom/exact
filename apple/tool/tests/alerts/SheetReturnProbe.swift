import UIKit

// The engine check exercises the collection keys. This boundary supplies its
// three answers to the presenter, including a list that needs a viewport report.
final class ListAnswer {
  var other: ListAnswer?
  var target: ExactSceneTarget?
  var top: Double = .nan
}

func exact_clock_shown_list_anchor(
  _ session: UnsafeMutableRawPointer, _ target: inout ExactSceneTarget
)
  -> UnsafeMutableRawPointer?
{
  if target.node == 7,
    let other = Unmanaged<ListAnswer>.fromOpaque(session).takeUnretainedValue().other
  {
    return Unmanaged.passUnretained(other).toOpaque()
  }
  return target.node == 4 && target.generation == 1 ? session : nil
}

func exact_clock_shown_release_anchor(_: UnsafeMutableRawPointer) {}

func exact_clock_shown_resolve_anchor(
  _ session: UnsafeMutableRawPointer, _ anchor: UnsafeMutableRawPointer,
  _ target: inout ExactSceneTarget, _ top: inout Double
) -> Bool {
  let answer = Unmanaged<ListAnswer>.fromOpaque(anchor).takeUnretainedValue()
  let owner = Unmanaged<ListAnswer>.fromOpaque(session).takeUnretainedValue()
  guard answer === owner || answer === owner.other, let mount = answer.target else { return false }
  (target, top) = (mount, answer.top)
  return true
}

@main
final class ProbeDelegate: UIResponder, UIApplicationDelegate {
  func application(
    _ application: UIApplication,
    configurationForConnecting session: UISceneSession, options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let config = UISceneConfiguration(name: "Exact", sessionRole: session.role)
    config.delegateClass = SceneDelegate.self
    return config
  }
}

@MainActor
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  private var started = false

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
  ) {
    let window = UIWindow(windowScene: scene as! UIWindowScene)
    window.rootViewController = UIViewController()
    window.makeKeyAndVisible()
    self.window = window
  }

  func sceneDidBecomeActive(_ scene: UIScene) {
    guard !started else { return }
    started = true
    Task { @MainActor in await run() }
  }

  private func run() async {
    let owner = window!.rootViewController!
    let field = UITextField(frame: CGRect(x: 12, y: 210, width: 240, height: 44))
    field.text = "abcdef"
    owner.view.addSubview(field)
    precondition(field.becomeFirstResponder())
    field.selectedTextRange = field.textRange(
      from: field.position(from: field.beginningOfDocument, offset: 1)!,
      to: field.position(from: field.beginningOfDocument, offset: 4)!)
    field.setMarkedText("bcd", selectedRange: NSRange(location: 0, length: 3))
    func selection(_ range: UITextRange?) -> NSRange? {
      guard field.isFirstResponder, let range else { return nil }
      return NSRange(
        location: field.offset(from: field.beginningOfDocument, to: range.start),
        length: field.offset(from: range.start, to: range.end))
    }
    var failures: [String] = []
    let rows = [
      "unchanged", "new view", "new generation", "new node", "recycled", "deleted",
      "cancelled", "queued", "late", "covered", "session ended", "second panel", "focus moved",
      "refused", "stale", "disposed",
    ]
    let transitions = [
      "cancel reopen", "cancel same reopen", "reopen",
      "focus during dismissal", "focus before fill", "focus inside sheet", "close twice",
      "cancel during dismissal", "other window",
      "overlapping dismissal", "detached child", "plain next", "plain reopen",
    ]
    let args = ProcessInfo.processInfo.arguments
    let cases: [String]
    if args.contains("--rows") {
      cases = rows
    } else if args.contains("--transitions") {
      cases = transitions
    } else {
      cases = rows + transitions
    }
    for scenario in cases {
      func check(_ ok: Bool, _ detail: String) {
        if !ok { failures.append("\(scenario) \(detail)") }
      }
      let host = SessionView(frame: owner.view.bounds)
      owner.view.insertSubview(host, belowSubview: field)
      let answer = ListAnswer()
      host.session?.deallocate()
      host.session = Unmanaged.passUnretained(answer).toOpaque()
      defer {
        host.removeFromSuperview()
        withExtendedLifetime(answer) {}
      }
      let snapshot = host.snapshot!
      let dialogs = host.dialogues
      func node(_ id: UInt32, _ kind: SceneKind, _ generation: UInt32 = 1) {
        snapshot.nodes[id] = ExactSceneNode(
          node: id, generation: generation, kind: kind.rawValue, flags: 0, width: 300, height: 180)
        snapshot.all = snapshot.nodes.keys.sorted()
      }
      for id: UInt32 in [1, 2] {
        node(id, .box)
        snapshot.dialogs[id] = ExactSceneDialog(node: id, kind: 1, commanded: 1, closedby: 1)
        snapshot.names[id] = id == 1 ? "Details" : "Other"
      }
      let list = UIScrollView(frame: CGRect(x: 0, y: 0, width: 300, height: 180))
      list.contentInsetAdjustmentBehavior = .never
      list.contentSize = CGSize(width: 300, height: 2000)
      host.addSubview(list)
      node(3, .box)
      host.views[3] = list
      func mount(_ id: UInt32, _ generation: UInt32, _ label: String, for item: ListAnswer? = nil) {
        let button = UIButton(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
        button.accessibilityLabel = label
        list.addSubview(button)
        host.views[id] = button
        node(id, .button, generation)
        snapshot.invocations[id] = ExactSceneInvocation(target: 1, command: 1)
        let binding = item ?? answer
        binding.target = snapshot.nativeTarget(id)?.target
        binding.top = .nan
      }
      mount(4, 1, "Original")
      dialogs.refresh(replaced: [])
      let blocker = UIViewController()
      if scenario == "queued" {
        owner.present(blocker, animated: false)
        blocker.dismiss(animated: true)
      }
      let reopen = scenario.hasSuffix("reopen")
      let sheet = dialogs.controllers[1]!
      let plain = scenario.hasPrefix("plain")
      if plain {
        mount(5, 1, "Ordinary")
        dialogs.show(1, invoker: reopen ? 5 : nil, animated: false)
      } else if reopen {
        let other = ListAnswer()
        answer.other = other
        mount(7, 1, "Other item", for: other)
        check(dialogs.activate(4) && sheet.isBeingPresented, "initial transition")
        dialogs.close(1)
        check(dialogs.activate(scenario == "cancel same reopen" ? 4 : 7), "queued activation")
        if scenario != "reopen" {
          node(8, .button)
          snapshot.invocations[8] = ExactSceneInvocation(target: 1, command: 2)
          check(dialogs.activate(8), "cancel queued activation")
        }
      } else {
        if scenario == "detached child" {
          dialogs.show(2, animated: false)
          check(await waitUntil { !host.trace.isEmpty && !dialogs.moving }, "parent presentation")
          check(host.trace == [["show", "Other"]], "parent show")
          host.trace.removeAll()
        }
        UIView.performWithoutAnimation { check(dialogs.activate(4), "activation") }
      }
      if scenario == "queued" {
        snapshot.nodes[4] = nil
        check(await waitUntil { owner.presentedViewController !== blocker }, "queued dismissal")
        dialogs.retryPendingShows()
      }
      if !reopen || plain {
        check(await waitUntil { !host.trace.isEmpty && !dialogs.moving }, "presentation")
        check(host.trace == [["show", "Details"]], "show target")
      }
      let before = selection(field.selectedTextRange)
      snapshot.header.revision += 1
      let original = host.views[4]!
      if scenario != "unchanged" {
        original.removeFromSuperview()
        host.views[4] = nil
        snapshot.nodes[4] = nil
        answer.target = nil
      }
      var expected: [[String]] = []
      var late = false
      weak var opener: SheetOpener?
      switch scenario {
      case "plain next", "plain reopen":
        expected = [
          reopen ? ["close", "Ordinary"] : ["close"],
          ["show", reopen ? "Details" : "Other"], ["close"],
        ]
      case "overlapping dismissal", "detached child":
        opener = (sheet as? DialogHost.ContentController)?.opener
        check(opener != nil, "missing keyed opener")
        if scenario == "detached child" { expected = [["close"]] }
      case "unchanged":
        answer.target = snapshot.nativeTarget(4)?.target
        expected = [["close", "Original"]]
      case "new view", "new node", "new generation", "queued":
        mount(scenario == "new node" ? 5 : 4, scenario == "new generation" ? 2 : 1, "Replacement")
        expected = [["close", "Replacement"]]
      case "cancel reopen", "cancel same reopen", "reopen":
        mount(5, 2, "Replacement")
        answer.other?.target = snapshot.nativeTarget(7)?.target
        expected =
          scenario == "reopen"
          ? [["show", "Details"], ["close", "Other item"]] : [["close", "Replacement"]]
      case "focus during dismissal", "focus inside sheet", "close twice", "cancel during dismissal",
        "other window":
        mount(5, 2, "Replacement")
        if scenario != "focus during dismissal" { expected = [["close", "Replacement"]] }
      case "cancelled":
        mount(5, 2, "Replacement")
        check(await cancelSwipe(sheet) {}, "interactive dismissal")
        check(await waitUntil { !dialogs.moving && sheet.transitionCoordinator == nil }, "settled")
        check(sheet.presentingViewController != nil && host.trace.count == 1, "cancelled swipe")
        expected = [["close", "Replacement"]]
      case "recycled":
        original.accessibilityLabel = "Another item"
        list.addSubview(original)
        host.views[4] = original
        node(4, .button, 2)
      case "deleted": break
      default:
        late = true
        answer.target = snapshot.nativeTarget(3)?.target
        answer.top = 900
        host.fill = { [weak host] in host?.acknowledgement = true }
      }
      dialogs.refresh(replaced: scenario == "unchanged" ? [] : [4])
      func moveFocus(_ element: Any) {
        NotificationCenter.default.post(
          name: UIAccessibility.elementFocusedNotification, object: nil,
          userInfo: [UIAccessibility.focusedElementUserInfoKey: element])
      }
      if plain {
        let next: UInt32 = reopen ? 1 : 2
        dialogs.close(1)
        check(sheet.isBeingDismissed, "dismissal transition")
        dialogs.show(next, animated: false)
        check(
          await waitUntil {
            host.trace.last?.first == "show" && host.trace.count > 1 && !dialogs.moving
          }, "next show")
        UIView.performWithoutAnimation { dialogs.close(next) }
      } else if scenario == "reopen" {
        check(await waitUntil { host.trace.count >= 2 && !dialogs.moving }, "reopened")
        UIView.performWithoutAnimation { dialogs.close(1) }
      } else if !reopen {
        switch scenario {
        case "overlapping dismissal":
          sheet.dismiss(animated: true)
          check(sheet.isBeingDismissed, "existing dismissal")
          dialogs.close(1)
        case "detached child":
          dialogs.close(2)
          check(
            await waitUntil { owner.presentedViewController == nil && !dialogs.moving }, "cascade")
          check(opener == nil, "cascade retained the child opener")
          dialogs.close(1)
        case "focus during dismissal", "focus before fill", "focus inside sheet", "close twice",
          "cancel during dismissal", "other window":
          dialogs.close(1)
          check(sheet.isBeingDismissed, "dismissal transition")
          switch scenario {
          case "close twice": dialogs.close(1)
          case "cancel during dismissal":
            dialogs.show(1, invoker: 5)
            dialogs.close(1)
          case "focus inside sheet":
            let button = UIButton()
            sheet.view.addSubview(button)
            moveFocus(button)
            moveFocus(UIAccessibilityElement(accessibilityContainer: button))
          case "other window":
            let other = UIWindow(windowScene: window!.windowScene!)
            defer { other.windowScene = nil }
            moveFocus(other)
          default: moveFocus(field)
          }
        default: UIView.performWithoutAnimation { dialogs.close(1) }
        }
      }
      check(
        await waitUntil { owner.presentedViewController == nil && !dialogs.moving }, "dismissal")
      await drain()
      if scenario == "overlapping dismissal" || scenario == "detached child" {
        check(await waitUntil { !dialogs.isRetiring(sheet) }, "dismissal retry")
        check(opener == nil, "detached sheet retained its focus observer")
      }
      check(host.trace.first == ["show", "Details"], "initial show")
      if scenario == "focus before fill" {
        check(host.acknowledgement == nil && list.contentOffset.y == 0, "unwanted viewport")
        snapshot.header.revision += 1
        mount(5, 2, "Replacement")
        host.acknowledgement = nil
        settleSheetReturn(host, true)
      } else if late {
        check(host.acknowledgement != nil && list.contentOffset.y > 0, "request viewport")
        check(host.trace.count == 1, "premature return")
        switch scenario {
        case "second panel":
          dialogs.show(2, animated: false)
          check(await waitUntil { host.trace.count > 1 && !dialogs.moving }, "second presentation")
          expected = [["show", "Other"]]
        case "focus moved": moveFocus(UIAccessibilityElement(accessibilityContainer: field))
        case "disposed": dialogs.dispose()
        case "covered": snapshot.inertNodes.insert(5)
        case "session ended": snapshot.header.generation += 1
        case "late": expected = [["close", "Replacement"]]
        default: break
        }
        snapshot.header.revision += 1
        mount(5, 2, "Replacement")
        if scenario == "stale" { answer.target?.generation = 1 }
        if scenario != "disposed" { dialogs.refresh(replaced: []) }
        check(host.trace.count == (scenario == "second panel" ? 2 : 1), "before acknowledgement")
        host.acknowledgement = nil
        settleSheetReturn(host, scenario != "refused")
        answer.target?.generation = 2
        settleSheetReturn(host, true)
      }
      print(
        "\(scenario) \(host.trace) editor \(String(describing: selection(field.selectedTextRange)))"
      )
      check(Array(host.trace.dropFirst()) == expected, "received \(host.trace)")
      check(
        before == NSRange(location: 1, length: 3) && before == selection(field.selectedTextRange),
        "editor changed")
      check(
        selection(field.markedTextRange) == before && field.text == "abcdef", "composition changed")
      if scenario == "second panel" {
        UIView.performWithoutAnimation { dialogs.close(2) }
        check(await waitUntil { owner.presentedViewController == nil }, "second dismissal")
      }
    }
    let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    let data = try! JSONSerialization.data(withJSONObject: ["failures": failures])
    print(String(decoding: data, as: UTF8.self))
    fflush(stdout)
    try! data.write(to: dir.appendingPathComponent("sheet-return.json"), options: .atomic)
    exit(0)
  }
}
