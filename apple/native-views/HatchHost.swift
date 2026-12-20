import Foundation
import ObjectiveC
import UIKit

/// Session-owned UIKit element hatch coordinator (`LLP 1075.003.000`, `P12`).
@MainActor
final class HatchHost {
  private static let key = unsafeBitCast(HatchHost.self, to: UnsafeRawPointer.self)
  private final class Token {}
  private struct Key: Equatable {
    let name: String
    let type: ObjectIdentifier
  }
  private enum Goal: Equatable {
    case none
    case refuse(String)
    case bind(String, [String: String], ExactModule.Type)
    static func == (lhs: Goal, rhs: Goal) -> Bool {
      switch (lhs, rhs) {
      case (.none, .none): return true
      case (.refuse(let a), .refuse(let b)): return a == b
      case (.bind(let na, let da, let ta), .bind(let nb, let db, let tb)):
        return na == nb && da == db && ObjectIdentifier(ta) == ObjectIdentifier(tb)
      default: return false
      }
    }
    var key: Key? {
      if case .bind(let name, _, let type) = self {
        return Key(name: name, type: ObjectIdentifier(type))
      }
      return nil
    }
  }
  private typealias Live = (name: String, provider: ExactHatchProvider, lastFrame: CGRect?)
  private typealias Notice = (rect: CGRect, source: Token?)
  private typealias Retry = (rect: CGRect, body: () -> Void, source: Token?)
  private final class Slot {
    let view: UIView
    let id: UInt32
    var goal: Goal = .none
    var live: Live?
    var settledRect: CGRect?
    var notice: Notice?
    var retry: Retry?
    var (writing, retiring, dirty, restore, ending) = (false, false, false, false, false)
    var queued: UInt8 = 0
    init(_ view: UIView, _ id: UInt32) { (self.view, self.id) = (view, id) }
  }
  private final class Batch {
    let token = Token()
    var (retirements, frames) = ([Slot](), [Slot]())
    var savedBlocked: [(slot: Slot, notice: Notice?, retry: Retry?)] = []
    var faceIds: [UInt32] = []
    var (faceSet, forcedFaces, refreshRoots) = (Set<UInt32>(), Set<UInt32>(), Set<UInt32>())
    var fullRefresh = false
  }

  private var slots: [ObjectIdentifier: Slot] = [:]
  private var touched: [Slot] = []
  private var (ends, updates, frames) = (ArraySlice<Slot>(), ArraySlice<Slot>(), ArraySlice<Slot>())
  private var collector: Batch?
  private var (writers, holds, borrows) = (0, 0, 0)
  private var (draining, closing, finished, needsAppearance) = (false, false, false, false)
  private var pendingSession: UnsafeMutableRawPointer?
  private var pendingTail: (() -> Void)?

  static func attached(to owner: AnyObject) -> HatchHost? {
    objc_getAssociatedObject(owner, key) as? HatchHost
  }
  static func of(_ owner: AnyObject) -> HatchHost {
    if let existing = attached(to: owner) { return existing }
    let host = HatchHost()
    objc_setAssociatedObject(owner, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }
  func beginBorrow() { borrows += 1 }
  func endBorrow() {
    guard borrows > 0 else { return }
    borrows -= 1
    if borrows == 0, let raw = pendingSession {
      pendingSession = nil
      exact_session_free(raw)
    }
  }
  func beginDispose() -> Bool {
    guard !closing else { return false }
    (closing, holds) = (true, holds + 1)
    return true
  }
  func releaseSession(_ raw: UnsafeMutableRawPointer) {
    if borrows > 0 { pendingSession = raw } else { exact_session_free(raw) }
  }
  func finishDispose(_ owner: SessionView, _ tail: @escaping (SessionView) -> Void) {
    if holds == 1 {
      holds = 0
      runClose { tail(owner) }
    } else {
      (pendingTail, holds) = ({ tail(owner) }, holds - 1)
    }
  }
  func isActive(_ view: UIView) -> Bool {
    slots[ObjectIdentifier(view)].map { $0.live != nil || $0.retiring || $0.ending } ?? false
  }
  func isLost(_ owner: SessionView, _ id: UInt32, _ view: UIView) -> Bool {
    guard let s = slots[ObjectIdentifier(view)], s.live != nil || s.ending else { return false }
    if isAdoptedPromptFieldHook(owner, id, view) { return false }
    return decode(owner, id).key == nil
  }
  func frameDiffers(_ view: UIView, _ rect: CGRect) -> Bool {
    guard let s = slots[ObjectIdentifier(view)] else { return false }
    if let notice = s.notice { return notice.rect != rect }
    return s.settledRect.map { $0 != rect } ?? false
  }
  func withApply<R>(_ owner: SessionView, _ body: () throws -> R) rethrows -> R {
    guard !closing else { return try body() }
    let (parent, batch) = (collector, Batch())
    (collector, holds) = (batch, holds + 1)
    var committed = false
    defer {
      if !committed { discard(batch) }
      collector = parent
      releaseHold()
    }
    let result = try body()
    (committed, collector) = (true, nil)
    if !closing {
      publish(owner, batch)
      drain(owner)
    }
    return result
  }
  func face(_ owner: SessionView, _ id: UInt32, replacing: UIView? = nil) {
    submit(owner) { b in
      if let prev = replacing, prev !== owner.views[id], let s = slots[ObjectIdentifier(prev)] {
        s.retry = nil
        b.retirements.append(s)
      }
      if b.faceSet.insert(id).inserted { b.faceIds.append(id) }
    }
  }
  func invalidateFace(_ owner: SessionView, _ id: UInt32) {
    guard !closing, !(collector == nil && needsAppearance), let view = owner.views[id],
      slots[ObjectIdentifier(view)] != nil
    else { return }
    submit(owner) { b in
      b.forcedFaces.insert(id)
      if b.faceSet.insert(id).inserted { b.faceIds.append(id) }
    }
  }
  func retire(_ owner: SessionView, _ view: UIView) {
    guard let s = slots[ObjectIdentifier(view)] else { return }
    s.retry = nil
    submit(owner) { $0.retirements.append(s) }
  }
  func place(
    _ owner: SessionView, _ id: UInt32, _ view: UIView, _ rect: CGRect,
    _ body: @escaping () -> Void
  ) {
    guard !closing else { return }
    let s = slotFor(view, id)
    guard !s.retiring else { return }
    if let b = collector {
      if s.writing, s.notice?.source !== b.token || s.retry?.source !== b.token {
        b.savedBlocked.append((s, s.notice, s.retry))
      }
      s.notice = (rect, b.token)
      b.frames.append(s)
    } else {
      s.notice = (rect, nil)
      push(&frames, s, 4)
    }
    if s.writing {
      s.retry = (rect, body, collector?.token)
      return
    }
    (writers, holds, s.writing) = (writers + 1, holds + 1, true)
    defer {
      (s.retry, s.writing, writers) = (nil, false, writers - 1)
      touched.append(s)
      releaseHold()
      drain(owner)
    }
    var (currentRect, next): (CGRect, (() -> Void)?) = (rect, body)
    while let run = next {
      run()
      guard !closing, !s.retiring, owner.views[s.id] === s.view else {
        s.retry = nil
        break
      }
      s.settledRect = currentRect
      guard let queued = s.retry else { break }
      (currentRect, next, s.retry) = (queued.rect, queued.body, nil)
    }
  }
  func armAppearance() { if !closing { needsAppearance = true } }
  func flushAppearance(_ owner: SessionView) {
    guard !closing, needsAppearance else { return }
    needsAppearance = false
    submit(owner) { $0.fullRefresh = true }
  }
  func refreshScoped(_ owner: SessionView, _ roots: Set<UInt32>) {
    guard !roots.isEmpty else { return }
    submit(owner) { $0.refreshRoots.formUnion(roots) }
  }

  private func submit(_ owner: SessionView, _ body: (Batch) -> Void) {
    guard !closing else { return }
    if let b = collector {
      body(b)
      return
    }
    let b = Batch()
    body(b)
    publish(owner, b)
    drain(owner)
  }
  private func slotFor(_ view: UIView, _ id: UInt32) -> Slot {
    let key = ObjectIdentifier(view)
    if let s = slots[key] {
      if s.id == id { return s }
      if s.live != nil && !s.retiring { publishRetire(s) }
    }
    let fresh = Slot(view, id)
    slots[key] = fresh
    touched.append(fresh)
    return fresh
  }
  private func liveKey(_ live: Live) -> Key {
    Key(name: live.name, type: ObjectIdentifier(type(of: live.provider)))
  }
  private func push(_ q: inout ArraySlice<Slot>, _ s: Slot, _ bit: UInt8) {
    guard s.queued & bit == 0 else { return }
    s.queued |= bit
    q.append(s)
  }
  private func publishRetire(_ s: Slot) {
    (s.retiring, s.dirty, s.restore, s.notice, s.retry, s.settledRect, s.goal) = (
      true, false, false, nil, nil, nil, .none
    )
    if s.live != nil { push(&ends, s, 1) }
    touched.append(s)
  }
  private func markRefresh(_ s: Slot) {
    guard !s.retiring, s.live != nil, !s.dirty, s.goal.key != nil else { return }
    s.dirty = true
    push(&updates, s, 2)
  }
  private func discard(_ b: Batch) {
    for saved in b.savedBlocked.reversed() {
      let s = saved.slot
      if !closing && !s.retiring {
        if s.retry?.source === b.token { s.retry = saved.retry }
        if s.notice?.source === b.token {
          s.notice = saved.notice
          if let notice = saved.notice, notice.source == nil { push(&frames, s, 4) }
        }
      }
      touched.append(s)
    }
    for s in b.frames {
      if s.retry?.source === b.token { s.retry = nil }
      if s.notice?.source === b.token {
        s.notice = nil
        touched.append(s)
      }
    }
    touched.append(contentsOf: b.retirements)
  }
  private func publish(_ owner: SessionView, _ b: Batch) {
    for s in b.retirements { publishRetire(s) }
    for id in b.faceIds {
      guard let view = owner.views[id] else { continue }
      let next = decode(owner, id)
      if case .none = next, slots[ObjectIdentifier(view)] == nil { continue }
      let s = slotFor(view, id)
      guard !s.retiring else { continue }
      if !b.forcedFaces.contains(id), let live = s.live, liveKey(live) == next.key, s.goal == next {
        continue
      }
      if s.goal.key != next.key {
        if s.notice?.source !== b.token { s.notice = nil }
        if s.live != nil { push(&ends, s, 1) }
      }
      if next.key == nil { s.notice = nil }
      (s.goal, s.dirty) = (next, true)
      push(&updates, s, 2)
    }
    for s in b.frames {
      if let r = s.retry, r.source === b.token { s.retry = (r.rect, r.body, nil) }
      guard s.notice?.source === b.token else { continue }
      if !s.retiring && (s.live != nil || s.dirty) {
        s.notice = (s.notice!.rect, nil)
        push(&frames, s, 4)
      } else {
        s.notice = nil
        touched.append(s)
      }
    }
    if b.fullRefresh {
      for s in slots.values { markRefresh(s) }
    } else if !b.refreshRoots.isEmpty, let snap = owner.snapshot {
      for id in snap.subtree(Array(b.refreshRoots)) {
        if let v = owner.views[id], let s = slots[ObjectIdentifier(v)] { markRefresh(s) }
      }
    }
  }
  private func drain(_ owner: SessionView) {
    guard !draining, writers == 0, !closing else { return }
    guard !ends.isEmpty || !updates.isEmpty || !frames.isEmpty else {
      pruneIfIdle()
      return
    }
    let saved = collector
    (draining, holds, collector) = (true, holds + 1, nil)
    defer {
      (collector, draining) = (saved, false)
      releaseHold()
    }
    while !closing {
      if let s = ends.popFirst() {
        s.queued &= ~1
        guard let live = s.live else { continue }
        if !s.retiring, s.goal.key == liveKey(live), owner.views[s.id] === s.view { continue }
        s.live = nil
        if !s.retiring,
          s.view is UISearchTextField || isAdoptedPromptFieldHook(owner, s.id, s.view)
        {
          s.restore = true
        }
        s.ending = true
        live.provider.endHatch(live.name, view: s.view)
        s.ending = false
        touched.append(s)
      } else if let s = updates.popFirst() {
        s.queued &= ~2
        stepUpdate(owner, s)
      } else if let s = frames.popFirst() {
        s.queued &= ~4
        guard !s.retiring, let notice = s.notice, notice.source == nil else { continue }
        s.notice = nil
        guard owner.views[s.id] === s.view, var live = s.live else {
          if owner.views[s.id] !== s.view, s.live != nil { publishRetire(s) }
          touched.append(s)
          continue
        }
        let prev = live.lastFrame ?? .zero
        live.lastFrame = notice.rect
        s.live = live
        live.provider.frameHatch(live.name, view: s.view, previous: prev)
      } else {
        break
      }
    }
  }
  private func stepUpdate(_ owner: SessionView, _ s: Slot) {
    guard s.dirty, !s.retiring else { return }
    s.dirty = false
    func alive() -> Bool {
      guard !closing, !s.retiring, !s.dirty else { return false }
      if owner.views[s.id] !== s.view {
        publishRetire(s)
        return false
      }
      return true
    }
    func finishUnbound() {
      if alive(), s.live == nil, s.restore {
        s.restore = false
        if let editor = s.view as? UISearchTextField {
          restoreSearchEditorAfterHatchEnd(owner, s.id, editor)
        } else if let field = s.view as? UITextField {
          restorePromptFieldAfterHatchEnd(owner, s.id, field)
        }
      }
      touched.append(s)
    }
    guard alive() else { return }
    switch s.goal {
    case .none, .refuse:
      if case .refuse(let message) = s.goal {
        s.goal = .none
        owner.refuse(message)
      }
      finishUnbound()
    case .bind(let name, let data, let moduleType):
      if let live = s.live, liveKey(live) != s.goal.key {
        push(&ends, s, 1)
        s.dirty = true
        push(&updates, s, 2)
        return
      }
      if #available(iOS 17.0, *) { s.view.updateTraitsIfNeeded() }
      guard alive() else { return }
      let provider =
        s.live?.provider
        ?? (AppModuleHost.owned(by: owner).module(moduleType) as? ExactHatchProvider)
      guard alive() else { return }
      guard let provider else {
        (s.goal, s.notice) = (.none, nil)
        finishUnbound()
        return
      }
      s.restore = false
      if s.live == nil {
        if s.settledRect == nil && s.notice == nil && s.view.superview != nil {
          let size = s.view.bounds.size
          s.settledRect = CGRect(
            x: s.view.center.x - size.width / 2, y: s.view.center.y - size.height / 2,
            width: size.width, height: size.height
          )
        }
        s.live = (name, provider, nil)
      }
      provider.updateHatch(name, view: s.view, data: data)
    }
  }
  private func decode(_ owner: SessionView, _ id: UInt32) -> Goal {
    guard let snap = owner.snapshot else { return .none }
    let raw = stringBytes {
      exact_snapshot_side_text(snap.raw, SceneTable.hatch.rawValue, UInt64(id), $0)
    }
    guard let sep = raw.utf8.firstIndex(of: 0), sep > raw.startIndex else { return .none }
    let name = String(raw[..<sep])
    guard let mod = exactAppHatch(name),
      let data = try? JSONSerialization.jsonObject(
        with: Data(raw[raw.utf8.index(after: sep)...].utf8)) as? [String: String]
    else { return .none }
    guard mod is ExactHatchProvider.Type else {
      return .refuse(
        "hatch \"\(name)\" requires \(mod) to conform to ExactHatchProvider; add ExactHatchProvider conformance to \(mod)"
      )
    }
    return .bind(name, data, mod)
  }
  private func releaseHold() {
    holds -= 1
    guard holds == 0 else { return }
    if closing {
      let tail = pendingTail
      pendingTail = nil
      runClose { tail?() }
      return
    }
    pruneIfIdle()
  }
  private func pruneIfIdle() {
    guard holds == 0, writers == 0, !draining, collector == nil,
      ends.isEmpty, updates.isEmpty, frames.isEmpty
    else { return }
    (ends, updates, frames) = ([], [], [])
    guard !touched.isEmpty else { return }
    let candidates = touched
    touched = []
    for s in candidates
    where s.live == nil && !s.dirty && !s.restore && !s.writing && !s.ending && s.notice == nil {
      let k = ObjectIdentifier(s.view)
      if slots[k] === s { slots.removeValue(forKey: k) }
    }
  }
  private func runClose(_ tail: () -> Void) {
    guard !finished else { return }
    finished = true
    let active = slots.values.compactMap { s -> (Slot, Live)? in
      (s.retry, s.notice, s.restore) = (nil, nil, false)
      guard let live = s.live else { return nil }
      s.live = nil
      return (s, live)
    }
    slots.removeAll()
    (touched, ends, updates, frames, needsAppearance) = ([], [], [], [], false)
    for (s, live) in active {
      s.ending = true
      live.provider.endHatch(live.name, view: s.view)
      s.ending = false
    }
    tail()
  }
}

#if (NAVIGATION || ALERTS) && !COLOUR_SCOPES
  class HatchSceneContentBase: UIView {
    override func traitCollectionDidChange(_ previous: UITraitCollection?) {
      super.traitCollectionDidChange(previous)
      guard previous?.userInterfaceStyle != traitCollection.userInterfaceStyle,
        let host = (self as? SceneContent)?.host
      else { return }
      HatchHost.of(host).armAppearance()
      host.setNeedsLayout()
    }
  }
#endif

@inline(__always) private func restoreSearchEditorAfterHatchEnd<T: UIView>(
  _: T, _: UInt32, _: UISearchTextField
) {}
@inline(__always) private func isAdoptedPromptFieldHook<T: UIView>(
  _: T, _: UInt32, _: UIView
) -> Bool { false }
@inline(__always) private func restorePromptFieldAfterHatchEnd<T: UIView>(
  _: T, _: UInt32, _: UITextField
) {}
