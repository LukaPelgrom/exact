import Foundation
import UIKit

@MainActor var inIdentifierRead = false
@MainActor var identifierFreeCount = 0
@MainActor var identifierNextCursor: UInt = 0x5000
@MainActor var identifierActiveCursors: Set<UInt> = []
@MainActor var identifierPendingDeltas: [(slot: UInt32, id: UInt32, value: String?)] = []
@MainActor var nextTakeRevision: UnsafeMutableRawPointer?
@MainActor var acknowledgeCount = 0
@MainActor var teardownReentryOwner: AnyObject?
@MainActor weak var teardownReentrySentinel: FrameSentinel?
@MainActor var abandonSwitchTarget: (SessionView, UInt32, UIView)?
@MainActor var abandonOwner: AnyObject?
@MainActor var lostDuringEndChecked = false

@_cdecl("exact_test_session_take")
func exactTestSessionTake(_ session: UnsafeMutableRawPointer?) -> UnsafeMutableRawPointer? {
  let raw: UInt = MainActor.assumeIsolated {
    let next = nextTakeRevision
    nextTakeRevision = nil
    return next.map { UInt(bitPattern: $0) } ?? 0
  }
  return UnsafeMutableRawPointer(bitPattern: raw)
}

@_cdecl("exact_test_session_acknowledge")
func exactTestSessionAcknowledge(
  _ session: UnsafeMutableRawPointer?, _ ack: UnsafePointer<ExactSceneAcknowledgement>?
) -> Bool {
  MainActor.assumeIsolated {
    acknowledgeCount += 1
    events.append("ack:\(ack?.pointee.revision ?? 0)")
    return true
  }
}

@_cdecl("exact_test_session_refuse")
func exactTestSessionRefuse(
  _ session: UnsafeMutableRawPointer?, _ ack: UnsafePointer<ExactSceneAcknowledgement>?
) -> Bool { false }

@_cdecl("exact_test_session_press")
func exactTestSessionPress(
  _ session: UnsafeMutableRawPointer?, _ target: UnsafePointer<ExactSceneTarget>?
) -> Bool { false }

@_cdecl("exact_test_session_run")
func exactTestSessionRun(_ session: UnsafeMutableRawPointer?) -> Bool { false }

@_cdecl("exact_test_session_identifiers")
func exactTestSessionIdentifiers(
  _ session: UnsafeMutableRawPointer?,
  _ cursor: OpaquePointer?,
  _ context: UnsafeMutableRawPointer?,
  _ receive: (
    @convention(c) (
      UnsafeMutableRawPointer?, UInt32, UInt32, UnsafePointer<UInt8>?, Int
    ) -> Void
  )?
) -> OpaquePointer? {
  let raw: UInt = MainActor.assumeIsolated {
    if inIdentifierRead {
      fputs("FAIL: nested exact_session_identifiers while reader is active\n", stderr)
      exit(2)
    }
    inIdentifierRead = true
    events.append("id-read:enter")
    let outRaw: UInt
    if let cursor {
      outRaw = UInt(bitPattern: cursor)
    } else {
      identifierNextCursor += 0x10
      outRaw = identifierNextCursor
      identifierActiveCursors.insert(identifierNextCursor)
    }
    let deltas = identifierPendingDeltas
    identifierPendingDeltas = []
    for delta in deltas {
      if let value = delta.value {
        let bytes = Array(value.utf8)
        bytes.withUnsafeBufferPointer { buf in
          receive?(context, delta.slot, delta.id, buf.baseAddress, buf.count)
        }
      } else {
        receive?(context, delta.slot, delta.id, nil, 0)
      }
    }
    events.append("id-read:exit")
    inIdentifierRead = false
    return outRaw
  }
  return OpaquePointer(bitPattern: raw)
}

@_cdecl("exact_test_identifier_cursor_free")
func exactTestIdentifierCursorFree(_ cursor: OpaquePointer?) {
  MainActor.assumeIsolated {
    guard let cursor else { return }
    if inIdentifierRead {
      fputs("FAIL: cursor freed while exact_session_identifiers is active\n", stderr)
      exit(2)
    }
    let addr = UInt(bitPattern: cursor)
    if identifierActiveCursors.remove(addr) == nil {
      fputs("FAIL: double-free of identifier cursor \(addr)\n", stderr)
      exit(2)
    }
    identifierFreeCount += 1
    events.append("cursor-free:\(addr)")
  }
}

final class TeardownReentryModule: ExactModule {
  required init(context: ExactModuleContext) {
    super.init(context: context)
    events.append("TR:init")
    retainedContexts.append(context)
    let sentinel = FrameSentinel("teardown-reentry")
    teardownReentrySentinel = sentinel
    retainedTickets.append(context.frames { _ in _ = sentinel.label })
  }
  override func destroy() {
    events.append("TR:destroy")
    if let owner = teardownReentryOwner {
      teardownReentryOwner = nil
      AppModuleHost.detach(from: owner)
      _ = AppModuleHost.owned(by: owner).module(ForbiddenDuringCloseModule.self)
    }
  }
}

final class ForbiddenDuringCloseModule: ExactModule {
  required init(context: ExactModuleContext) {
    super.init(context: context)
    events.append("FORBIDDEN:init")
  }
  override func destroy() { events.append("FORBIDDEN:destroy") }
}

final class AbandonInitHatchModule: ExactModule, ExactHatchProvider {
  required init(context: ExactModuleContext) {
    super.init(context: context)
    events.append("AB:init")
    if let owner = abandonOwner {
      abandonOwner = nil
      AppModuleHost.detach(from: owner)
    }
    if let (session, id, view) = abandonSwitchTarget {
      abandonSwitchTarget = nil
      withHatchApply(session) {
        sameNameUsesAlternate = true
        session.snapshot?.set(.hatch, id, "switch-mod\0{\"v\":\"win\"}")
        hatchFace(session, id)
        let r120 = CGRect(x: 0, y: 0, width: 120, height: 40)
        withHatchFrame(session, id, view, r120) { session.frameView(view, r120) }
      }
    }
  }
  func updateHatch(_ name: String, view: UIView, data: [String: String]) {
    events.append("AB:update:\(name):\(view.tag)")
  }
  override func destroy() { events.append("AB:destroy") }
}

final class PromptHatchModule: ExactModule, ExactHatchProvider {
  func updateHatch(_ name: String, view: UIView, data: [String: String]) {
    events.append("P:update:\(name):\(view.tag)")
    view.accessibilityLabel = "mutated-label"
    view.accessibilityIdentifier = "mutated-id"
    if data["flipHidden"] == "1" {
      view.accessibilityElementsHidden.toggle()
    }
    if let field = view as? UITextField {
      field.isEnabled = false
      field.isUserInteractionEnabled = false
      field.placeholder = nil
    }
  }
  func endHatch(_ name: String, view: UIView) {
    events.append("P:end:\(name):\(view.tag)")
    if let (session, id) = searchCancelSwitchInEndTarget {
      searchCancelSwitchInEndTarget = nil
      session.snapshot?.set(.hatch, id, nil)
      hatchFace(session, id)
    }
    if let (session, id) = searchRebindOnEndTarget {
      searchRebindOnEndTarget = nil
      sameNameUsesAlternate = true
      session.snapshot?.set(.hatch, id, "switch-mod\0{\"v\":\"rep\"}")
      hatchFace(session, id)
    }
  }
  override func destroy() { events.append("P:destroy") }
}

final class DisposeOnFrameModule: ExactModule, ExactHatchProvider {
  var onFrameDispose: SessionView?
  func updateHatch(_ name: String, view: UIView, data: [String: String]) {
    events.append("DF:update:\(name):\(view.tag)")
  }
  func frameHatch(_ name: String, view: UIView, previous: CGRect) {
    events.append("DF:frame:\(name):\(view.tag):\(Int(previous.width))->\(Int(view.bounds.width))")
    if let host = onFrameDispose {
      onFrameDispose = nil
      host.dispose()
    }
  }
  func endHatch(_ name: String, view: UIView) {
    events.append("DF:end:\(name):\(view.tag)")
  }
  override func destroy() { events.append("DF:destroy") }
}

@MainActor
private func tabAccessibilityId(in session: SessionView) -> String? {
  guard let tbc = session.subviews.compactMap({ $0.next as? UITabBarController }).first else {
    return nil
  }
  if #available(iOS 18.0, *), let tab = tbc.tabs.first {
    return tab.accessibilityIdentifier
  }
  return tbc.tabBar.items?.first?.accessibilityIdentifier
}

@MainActor
func runTestIdentifierCursorProbes() {
  let check = HatchProbeMain.check
  guard #available(iOS 26.0, *) else { return }

  // 1. Verify initial install, rename, and removal on actual tab under -D TEST_IDENTIFIERS.
  do {
    identifierFreeCount = 0
    let s = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let ptr = UnsafeMutableRawPointer(bitPattern: 0x6000)!
    s.session = ptr
    let acc = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    let layer = CALayer()
    configureTabAccessorySession(
      s, accId: 51, view: acc, layer: layer, origin: CGPoint(x: 12, y: 40), hatch: "marker\0{}")
    identifierPendingDeltas = [(1, 11, "tab-home-v1")]
    s.syncTestIdentifiers(ptr)
    withHatchApply(s) {
      hatchFace(s, 51)
      s.syncTabBarHost()
    }
    check(
      tabAccessibilityId(in: s) == "tab-home-v1",
      "initial tab identifier must install on live tab: \(String(describing: tabAccessibilityId(in: s)))"
    )
    identifierPendingDeltas = [(1, 11, "tab-home-v2")]
    s.syncTestIdentifiers(ptr)
    check(
      tabAccessibilityId(in: s) == "tab-home-v2",
      "renamed tab identifier must update live tab: \(String(describing: tabAccessibilityId(in: s)))"
    )
    identifierPendingDeltas = [(1, 11, nil)]
    s.syncTestIdentifiers(ptr)
    check(
      tabAccessibilityId(in: s) == nil,
      "removed tab identifier must clear live tab: \(String(describing: tabAccessibilityId(in: s)))"
    )
    s.dispose()
    check(identifierFreeCount == 1, "tab identifier lifecycle cursor freed once")
    _ = HatchProbeMain.takeEvents()
  }

  // 2. Existing cursor rename (UAF risk) and initial cursor allocation (leak risk) with disposal on tab rebuild.
  for initialRead in [false, true] {
    identifierFreeCount = 0
    let s = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let ptr = UnsafeMutableRawPointer(bitPattern: initialRead ? 0x6001 : 0x6002)!
    s.session = ptr
    let acc = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    let layer = CALayer()
    configureTabAccessorySession(
      s, accId: 52, view: acc, layer: layer, origin: CGPoint(x: 12, y: 40),
      hatch: "dispose-on-frame\0{}")

    if !initialRead {
      identifierPendingDeltas = [(1, 11, "tab-home-v1")]
      s.syncTestIdentifiers(ptr)
      _ = HatchProbeMain.takeEvents()
    }
    withHatchApply(s) {
      hatchFace(s, 52)
      s.syncTabBarHost()
    }
    _ = HatchProbeMain.takeEvents()

    if let mod = AppModuleHost.attached(to: s)?.module(DisposeOnFrameModule.self)
      as? DisposeOnFrameModule
    {
      mod.onFrameDispose = s
    }
    identifierPendingDeltas = [(1, 11, initialRead ? "tab-home-init" : "tab-home-v2")]
    beginHatchBorrow(s)
    s.syncTestIdentifiers(ptr)
    let aliveAfterSync = hatchSessionAlive(s, ptr)
    endHatchBorrow(s)
    let ev = HatchProbeMain.takeEvents()
    check(!aliveAfterSync, "hatchSessionAlive must be false after syncTestIdentifiers disposal")
    check(identifierFreeCount == 1, "cursor must be freed once (initial=\(initialRead)): \(ev)")
    let readExit = ev.firstIndex(of: "id-read:exit")!
    let framePos = ev.firstIndex(where: { $0.hasPrefix("DF:frame:dispose-on-frame:52:") })!
    let cursorFreePos = ev.firstIndex(where: { $0.hasPrefix("cursor-free:") })!
    let endPos = ev.firstIndex(of: "DF:end:dispose-on-frame:52")!
    let destroyPos = ev.firstIndex(of: "DF:destroy")!
    let sessionFreePos = ev.firstIndex(of: "free:\(UInt(bitPattern: ptr))")!
    check(
      readExit < framePos && framePos < cursorFreePos && cursorFreePos < endPos
        && endPos < destroyPos && destroyPos < sessionFreePos,
      "exact ordering (reader exit -> frame -> cursor free -> end -> destroy -> session free): \(ev)"
    )
    check(
      ev.filter { $0.hasPrefix("DF:frame:") }.count == 1,
      "tab rebuild during syncTestIdentifiers must deliver only final settled frame: \(ev)"
    )
    check(s.testIdentifiers.cursor == nil, "cursor must remain nil on closed session")
  }

  // 3. Production ApplierTake.swift revision turn: disposal during syncTestIdentifiers must not register acknowledgement observer or invoke acknowledge.
  do {
    identifierFreeCount = 0
    acknowledgeCount = 0
    let s = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let ptr = UnsafeMutableRawPointer(bitPattern: 0x6010)!
    s.session = ptr
    let acc = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    let layer = CALayer()
    configureTabAccessorySession(
      s, accId: 52, view: acc, layer: layer, origin: CGPoint(x: 12, y: 40),
      hatch: "dispose-on-frame\0{}")
    identifierPendingDeltas = [(1, 11, "tab-take-v1")]
    s.syncTestIdentifiers(ptr)
    withHatchApply(s) {
      hatchFace(s, 52)
      s.syncTabBarHost()
    }
    _ = HatchProbeMain.takeEvents()
    if let mod = AppModuleHost.attached(to: s)?.module(DisposeOnFrameModule.self)
      as? DisposeOnFrameModule
    {
      mod.onFrameDispose = s
    }
    identifierPendingDeltas = [(1, 11, "tab-take-v2")]
    nextTakeRevision = UnsafeMutableRawPointer(bitPattern: 0x7100)
    s.take()
    check(
      s.acknowledgement == nil,
      "revision take must not synchronously register acknowledgement observer after syncTestIdentifiers disposal"
    )
    check(
      acknowledgeCount == 0,
      "revision take must not invoke inline acknowledge after syncTestIdentifiers disposal"
    )
    check(identifierFreeCount == 1, "revision take cursor freed once")
    _ = HatchProbeMain.takeEvents()
  }

  // 4. Production ApplierTake.swift empty turn: disposal in completeModuleCommands must skip syncTestIdentifiers.
  do {
    identifierFreeCount = 0
    let s = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let ptr = UnsafeMutableRawPointer(bitPattern: 0x6011)!
    s.session = ptr
    s.onCompleteCommands = { [weak s] _ in s?.dispose() }
    identifierPendingDeltas = [(1, 11, "should-not-read")]
    nextTakeRevision = nil
    s.take()
    let ev = HatchProbeMain.takeEvents()
    check(
      !ev.contains("id-read:enter"),
      "empty take disposal in completeModuleCommands must skip syncTestIdentifiers: \(ev)"
    )
    check(
      !ev.contains("world:drain"),
      "empty take disposal in completeModuleCommands must skip drainWorldCommands: \(ev)"
    )
    identifierPendingDeltas = []
  }

  // 5. Production ApplierTake.swift empty turn: disposal in syncTestIdentifiers must skip drainWorldCommands.
  do {
    identifierFreeCount = 0
    let s = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let ptr = UnsafeMutableRawPointer(bitPattern: 0x6012)!
    s.session = ptr
    let acc = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    let layer = CALayer()
    configureTabAccessorySession(
      s, accId: 52, view: acc, layer: layer, origin: CGPoint(x: 12, y: 40),
      hatch: "dispose-on-frame\0{}")
    identifierPendingDeltas = [(1, 11, "tab-empty-v1")]
    s.syncTestIdentifiers(ptr)
    withHatchApply(s) {
      hatchFace(s, 52)
      s.syncTabBarHost()
    }
    _ = HatchProbeMain.takeEvents()
    if let mod = AppModuleHost.attached(to: s)?.module(DisposeOnFrameModule.self)
      as? DisposeOnFrameModule
    {
      mod.onFrameDispose = s
    }
    identifierPendingDeltas = [(1, 11, "tab-empty-v2")]
    nextTakeRevision = nil
    s.take()
    let ev = HatchProbeMain.takeEvents()
    check(
      !ev.contains("world:drain"),
      "empty take disposal in syncTestIdentifiers must skip drainWorldCommands: \(ev)"
    )
    check(identifierFreeCount == 1, "empty take disposal cursor freed once")
  }
}

@MainActor
func runAdoptedPromptFieldProbes() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect

  let s = SessionView()
  let alert = UIAlertController(title: "Rename", message: nil, preferredStyle: .alert)
  var promptField: UITextField!
  alert.addTextField { promptField = $0 }
  s.dialogues.controllers[70] = alert
  s.views[70] = promptField
  s.adoptedPromptFields.insert(70)
  promptField.tag = 70
  s.snapshot?.nodes[69] = ExactSceneNode(
    node: 69, generation: 1, kind: SceneKind.box.rawValue, flags: 0, x: 0, y: 0, width: 200,
    height: 44, children_offset: 0, children_count: 0)
  s.snapshot?.nodes[70] = ExactSceneNode(
    node: 70, generation: 1, kind: SceneKind.field.rawValue, flags: SceneFlag.editable, x: 0, y: 0,
    width: 200, height: 32, children_offset: 0, children_count: 0)
  s.snapshot?.parents[70] = 69
  s.snapshot?.names[70] = "Prompt Title"
  s.testIdentifiers.names[70] = (1, "prompt-field-id")

  // 1. Visibility matrix: hidden-on-self, hidden-on-ancestor, visible; provider mutating vs non-mutating; then reveal.
  let hiddenAuthored = ExactSceneAuthored(
    node: 70, role: 0, state: SceneState.hidden, value: 0)
  let ancestorHiddenAuthored = ExactSceneAuthored(
    node: 69, role: 0, state: SceneState.hidden, value: 0)
  for (label, selfHidden, ancHidden) in [
    ("hidden-self", true, false),
    ("hidden-ancestor", false, true),
    ("visible", false, false),
  ] {
    let expectedHidden = selfHidden || ancHidden
    s.snapshot?.authored[70] = selfHidden ? hiddenAuthored : nil
    s.snapshot?.authored[69] = ancHidden ? ancestorHiddenAuthored : nil
    for flipHidden in [false, true] {
      promptField.accessibilityElementsHidden = expectedHidden
      let payload = flipHidden ? "{\"flipHidden\":\"1\"}" : "{}"
      s.snapshot?.set(.hatch, 70, "prompt-field\0\(payload)")
      hatchFace(s, 70)
      expect(["P:update:prompt-field:70"], "bind prompt (\(label), flip=\(flipHidden))")
      s.snapshot?.set(.hatch, 70, nil)
      check(
        !hatchBindingLost(s, 70, promptField),
        "adopted alert prompt field must be excluded from hatch-loss view replacement")
      hatchFace(s, 70)
      expect(
        ["P:end:prompt-field:70", "fieldFace:70"],
        "prompt clear restores after endHatch (\(label), flip=\(flipHidden))")
      check(
        s.views[70] === alert.textFields?.first && promptField.isEnabled
          && promptField.isUserInteractionEnabled
          && promptField.accessibilityLabel == "Prompt Title"
          && promptField.accessibilityIdentifier == "prompt-field-id"
          && promptField.placeholder == "field-70",
        "adopted alert prompt must stay attached and keep input enabled independently of aria-hidden (\(label))"
      )
      check(
        promptField.accessibilityElementsHidden == expectedHidden,
        "adopted alert prompt accessibility visibility must match authored state (\(label), flip=\(flipHidden))"
      )
    }
    if expectedHidden {
      // Reveal previously hidden prompt and confirm restoration exposes it.
      s.snapshot?.authored[70] = nil
      s.snapshot?.authored[69] = nil
      s.snapshot?.set(.hatch, 70, "prompt-field\0{}")
      hatchFace(s, 70)
      _ = HatchProbeMain.takeEvents()
      s.snapshot?.set(.hatch, 70, nil)
      hatchFace(s, 70)
      _ = HatchProbeMain.takeEvents()
      check(
        !promptField.accessibilityElementsHidden,
        "revealing hidden prompt must expose field after restoration (\(label))")
    }
  }

  // 2. Malformed JSON on adopted alert prompt.
  s.snapshot?.set(.hatch, 70, "prompt-field\0{}")
  hatchFace(s, 70)
  expect(["P:update:prompt-field:70"], "rebind prompt hatch before malformed JSON")
  s.snapshot?.set(.hatch, 70, "prompt-field\0{bad")
  check(
    !hatchBindingLost(s, 70, promptField), "malformed JSON must not detach adopted alert prompt")
  hatchFace(s, 70)
  expect(
    ["P:end:prompt-field:70", "fieldFace:70"], "malformed JSON restores prompt after endHatch")
  check(s.views[70] === alert.textFields?.first && promptField.isEnabled, "prompt intact")

  // 3. Replacement cancelled during endHatch restores prompt once.
  s.snapshot?.set(.hatch, 70, "prompt-field\0{}")
  hatchFace(s, 70)
  expect(["P:update:prompt-field:70"], "rebind prompt before cancelled replacement")
  searchCancelSwitchInEndTarget = (s, 70)
  sameNameUsesAlternate = true
  s.snapshot?.set(.hatch, 70, "switch-mod\0{\"v\":\"rep\"}")
  hatchFace(s, 70)
  expect(["P:end:prompt-field:70", "fieldFace:70"], "cancelled switch restores prompt once")
  check(s.views[70] === alert.textFields?.first && promptField.isEnabled, "prompt stays attached")

  s.dispose()
  expect(["P:destroy"], "prompt session teardown")
}

@MainActor
func runTabSwitchUnchangedLayoutProbe() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect
  guard #available(iOS 26.0, *) else { return }

  for rotated in [false, true] {
    let word = rotated ? "acc-rot" : "marker"
    let s = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let acc = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    let layer = CALayer()
    configureTabAccessorySession(
      s, accId: 53, view: acc, layer: layer, hatch: "\(word)\0{\"v\":\"a\"}")
    withHatchApply(s) {
      hatchFace(s, 53)
      s.syncTabBarHost()
    }
    _ = HatchProbeMain.takeEvents()

    // Face-only switch A -> B without layout change.
    sameNameUsesAlternate = true
    s.snapshot?.set(.hatch, 53, "switch-mod\0{\"v\":\"b\"}")
    hatchFace(s, 53)
    expect(
      ["A:end:\(word):53", "B:update:switch-mod:53"], "face-only switch A -> B on tab accessory")

    // Intervening unchanged sync and layout must stay silent.
    s.syncTabBarHost()
    s.layoutTabBarHost()
    expect(
      [],
      "unchanged tab layout after A->B switch must stay silent and preserve B's first placement (rotated=\(rotated))"
    )

    // Wrapper resizes and UIKit autoresizing moves child to 320x48 before layoutTabBarHost.
    let wrap = acc.superview!
    let r320 = CGRect(x: 0, y: 0, width: 320, height: 48)
    wrap.bounds = r320
    s.frameView(acc, r320)
    s.layoutTabBarHost()
    expect(
      ["B:frame:switch-mod:53:0->320"],
      "first real resize after switch delivers one B frame from zero even when autoresizing moved child (rotated=\(rotated))"
    )
    check(layer.frame == r320, "layer settled at 320x48 after autoresized layout")
    s.dispose()
    _ = HatchProbeMain.takeEvents()
  }

  // First binding by face alone on an already adopted unbound accessory after slot pruning.
  do {
    let s = SessionView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let acc = UIView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    let layer = CALayer()
    configureTabAccessorySession(s, accId: 54, view: acc, layer: layer, hatch: nil)
    withHatchApply(s) { s.syncTabBarHost() }
    expect([], "unbound accessory adoption produces no hatch callbacks and prunes unbound slot")

    // Face-only first binding must stay silent on unchanged sync/layout.
    s.snapshot?.set(.hatch, 54, "marker\0{\"v\":\"first\"}")
    hatchFace(s, 54)
    expect(["A:update:marker:54:5"], "face-only first bind on pruned adopted accessory")
    s.syncTabBarHost()
    s.layoutTabBarHost()
    expect([], "stable layout after face-only first bind stays silent")

    // Subsequent autoresizes deliver 0->320 and 320->360.
    let wrap = acc.superview!
    let r320 = CGRect(x: 0, y: 0, width: 320, height: 48)
    wrap.bounds = r320
    s.frameView(acc, r320)
    s.layoutTabBarHost()
    expect(
      ["A:frame:marker:54:0->320"],
      "first resize on face-bound pruned accessory must deliver frame from zero")
    let r360 = CGRect(x: 0, y: 0, width: 360, height: 48)
    wrap.bounds = r360
    s.frameView(acc, r360)
    s.layoutTabBarHost()
    expect(
      ["A:frame:marker:54:320->360"],
      "second resize on face-bound pruned accessory must deliver frame from 320")
    s.dispose()
    _ = HatchProbeMain.takeEvents()
  }
}

@MainActor
func runTeardownReentryModuleCacheProbe() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect

  let owner = NSObject()
  let host = AppModuleHost.owned(by: owner)
  _ = host.module(TeardownReentryModule.self)
  expect(["TR:init"], "construct teardown-reentry module")
  teardownReentryOwner = owner
  AppModuleHost.detach(from: owner)
  expect(
    ["TR:destroy"],
    "teardown reentry must block second module cache construction and recursive detach")
  check(teardownReentrySentinel == nil, "closed module context released frame sentinel")
  check(AppModuleHost.attached(to: owner) == nil, "host disassociated after close completes")
}

@MainActor
func runAbandonedHatchInitProbes() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect

  // (a) Direct-detach during B's init while queuing winning C face + placement 120.
  do {
    let s = SessionView()
    let v = UIView(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
    v.tag = 80
    s.views[80] = v
    abandonOwner = s
    abandonSwitchTarget = (s, 80, v)
    s.snapshot?.set(.hatch, 80, "abandon-init\0{}")
    hatchFace(s, 80)
    expect(
      ["AB:init", "AB:destroy", "B:update:switch-mod:80", "B:frame:switch-mod:80:0->120"],
      "abandoned init returning nil must not clear winning successor C's first frame"
    )
    s.dispose()
    _ = HatchProbeMain.takeEvents()
  }

  // (b) Retained search editor ends A, B's init is abandoned with no successor -> editor restores once and slot prunes.
  do {
    let s = SessionView()
    weak var weakEditor: UISearchTextField?
    autoreleasepool {
      let editor = UISearchTextField()
      weakEditor = editor
      editor.tag = 81
      s.views[81] = editor
      s.snapshot?.nodes[81] = ExactSceneNode(
        node: 81, generation: 1, kind: SceneKind.field.rawValue, flags: SceneFlag.editable, x: 0,
        y: 0, width: 100, height: 32, children_offset: 0, children_count: 0)
      s.snapshot?.names[81] = "Search Abandoned"
      s.testIdentifiers.names[81] = (1, "search-abandoned")
      s.snapshot?.set(.hatch, 81, "search-label\0{\"v\":\"a\"}")
      hatchFace(s, 81)
      expect(["A:update:search-label:81:1"], "bind A on search editor before abandoned B init")
      abandonOwner = s
      abandonSwitchTarget = nil
      s.snapshot?.set(.hatch, 81, "abandon-init\0{}")
      hatchFace(s, 81)
      expect(
        ["A:end:search-label:81", "AB:init", "A:destroy", "AB:destroy", "fieldFace:81"],
        "abandoned B init with no successor must restore search editor once")
      check(
        editor.accessibilityLabel == "Search Abandoned"
          && editor.accessibilityIdentifier == "search-abandoned" && editor.isEnabled,
        "restored search editor properties after abandoned B init")
      s.views.removeValue(forKey: 81)
    }
    check(weakEditor == nil, "unbound slot after abandoned init must prune cleanly")
    s.dispose()
    _ = HatchProbeMain.takeEvents()
  }
}

@MainActor
func runThrowingBlockedRetryProbes() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect
  enum Abort: Error { case boom }

  // (a) Parent queues 240 retry inside outer 320 setter; throwing child queues 280; parent 240 survives.
  do {
    let s = SessionView()
    let v = FrameReentryAccessoryView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    v.tag = 82
    s.views[82] = v
    s.snapshot?.set(.hatch, 82, "marker\0{\"v\":\"a\"}")
    hatchFace(s, 82)
    expect(["A:update:marker:82:1"], "mount v for throwing blocked-retry probe")
    let r240 = CGRect(x: 0, y: 0, width: 240, height: 46)
    let r280 = CGRect(x: 0, y: 0, width: 280, height: 52)
    let r320 = CGRect(x: 0, y: 0, width: 320, height: 48)
    v.on320 = {
      withHatchFrame(s, 82, v, r240) { s.frameView(v, r240) }
      _ = try? withHatchApply(s) {
        withHatchFrame(s, 82, v, r280) { s.frameView(v, r280) }
        throw Abort.boom
      }
    }
    withHatchApply(s) {
      withHatchFrame(s, 82, v, r320) { s.frameView(v, r320) }
    }
    expect(
      ["A:frame:marker:82:0->240"],
      "throwing nested scope must restore parent blocked retry 240 and discard failed 280")
    check(v.bounds == r240, "physical view settled at parent 240, not failed 280: \(v.bounds)")
    s.dispose()
    _ = HatchProbeMain.takeEvents()
  }

  // (b) Committed grandchild (260) inside throwing middle scope followed by 290 write before throw wins over outer (320), failed 280, and failed 290.
  do {
    let s = SessionView()
    let v = FrameReentryAccessoryView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    v.tag = 83
    s.views[83] = v
    s.snapshot?.set(.hatch, 83, "marker\0{\"v\":\"a\"}")
    hatchFace(s, 83)
    _ = HatchProbeMain.takeEvents()
    let r260 = CGRect(x: 0, y: 0, width: 260, height: 50)
    let r280 = CGRect(x: 0, y: 0, width: 280, height: 52)
    let r290 = CGRect(x: 0, y: 0, width: 290, height: 54)
    let r320 = CGRect(x: 0, y: 0, width: 320, height: 48)
    v.on320 = {
      _ = try? withHatchApply(s) {
        withHatchFrame(s, 83, v, r280) { s.frameView(v, r280) }
        withHatchApply(s) {
          withHatchFrame(s, 83, v, r260) { s.frameView(v, r260) }
        }
        withHatchFrame(s, 83, v, r290) { s.frameView(v, r290) }
        throw Abort.boom
      }
    }
    withHatchFrame(s, 83, v, r320) { s.frameView(v, r320) }
    expect(["A:frame:marker:83:0->260"], "committed grandchild retry 260 must survive middle throw")
    check(v.bounds == r260, "physical view settled at committed grandchild 260")
    s.dispose()
    _ = HatchProbeMain.takeEvents()
  }

  // (c) Disposal inside throwing nested scope cancels all retries cleanly.
  do {
    let s = SessionView()
    let v = FrameReentryAccessoryView(frame: CGRect(x: 0, y: 0, width: 200, height: 44))
    v.tag = 84
    s.views[84] = v
    s.snapshot?.set(.hatch, 84, "marker\0{\"v\":\"a\"}")
    hatchFace(s, 84)
    _ = HatchProbeMain.takeEvents()
    let r280 = CGRect(x: 0, y: 0, width: 280, height: 52)
    let r320 = CGRect(x: 0, y: 0, width: 320, height: 48)
    v.on320 = {
      _ = try? withHatchApply(s) {
        withHatchFrame(s, 84, v, r280) { s.frameView(v, r280) }
        s.dispose()
        throw Abort.boom
      }
    }
    withHatchFrame(s, 84, v, r320) { s.frameView(v, r320) }
    expect(
      ["A:end:marker:84", "A:destroy"], "disposal inside throwing retry ends and destroys once")
  }
}

@MainActor
func runDeinitAndEndingLossProbes() {
  let check = HatchProbeMain.check
  let expect = HatchProbeMain.expect

  // 1. Implicit SessionView.deinit teardown without explicit dispose(): one end, one destroy, one free, no double-deinit.
  weak var weakSession: SessionView?
  let ptr = UnsafeMutableRawPointer(bitPattern: 0x7007)!
  autoreleasepool {
    let s = SessionView()
    weakSession = s
    s.session = ptr
    let v = UIView()
    v.tag = 85
    s.views[85] = v
    s.snapshot?.set(.hatch, 85, "marker\0{\"v\":\"deinit\"}")
    hatchFace(s, 85)
    expect(["A:update:marker:85:6"], "mount binding before implicit deinit")
  }
  check(weakSession == nil, "SessionView deallocated cleanly via deinit")
  expect(
    ["free:\(UInt(bitPattern: ptr))", "A:end:marker:85", "A:destroy"],
    "implicit SessionView.deinit runs free, endHatch, and destroy cleanly")

  // 2. Clearing an ordinary retained view during its outgoing endHatch reports hatchBindingLost == true.
  let sLoss = SessionView()
  let vLoss = UIView()
  vLoss.tag = 86
  sLoss.views[86] = vLoss
  sLoss.snapshot?.set(.hatch, 86, "check-loss-in-end\0{}")
  hatchFace(sLoss, 86)
  expect(["A:update:check-loss-in-end:86:1"], "mount ordinary view for loss-during-end check")
  lostDuringEndChecked = false
  searchCancelSwitchInEndTarget = (sLoss, 86)
  sameNameUsesAlternate = true
  sLoss.snapshot?.set(.hatch, 86, "switch-mod\0{\"v\":\"rep\"}")
  hatchFace(sLoss, 86)
  check(
    lostDuringEndChecked,
    "hatchBindingLost must return true while outgoing endHatch is on the stack and payload is cleared"
  )
  sLoss.dispose()
  _ = HatchProbeMain.takeEvents()
}

@MainActor
func runEdgeCaseProbes() {
  runTestIdentifierCursorProbes()
  runAdoptedPromptFieldProbes()
  runTabSwitchUnchangedLayoutProbe()
  runTeardownReentryModuleCacheProbe()
  runAbandonedHatchInitProbes()
  runThrowingBlockedRetryProbes()
  runDeinitAndEndingLossProbes()
}
