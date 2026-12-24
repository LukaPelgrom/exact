import UIKit

// Measure from both ends because conversion can change the candidate’s length.
@MainActor private final class MarkedRange {
  static let key = unsafeBitCast(MarkedRange.self, to: UnsafeRawPointer.self)
  let generation: UInt32
  var prefix = 0
  var suffix = 0
  var secure = false
  var settled: String?
  var observer: CFRunLoopObserver?

  init(_ generation: UInt32) { self.generation = generation }

  func update(_ input: TextInputView, _ range: UITextRange) {
    prefix = input.offset(from: input.beginningOfDocument, to: range.start)
    suffix = input.offset(from: range.end, to: input.endOfDocument)
    secure = secure || input.textInputIsSecure
    settled = nil
  }

  deinit { observer.map(CFRunLoopObserverInvalidate) }
}

extension SessionView {
  func forgetMarkedRange(_ input: TextInputView) {
    objc_setAssociatedObject(input, MarkedRange.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  func observeMarkedRange(_ input: TextInputView, beforeWrite: String? = nil) {
    let id = UInt32(clamping: input.tag)
    let previous = objc_getAssociatedObject(input, MarkedRange.key) as? MarkedRange
    if let range = input.markedTextRange {
      if let previous, previous.observer != nil { return previous.update(input, range) }
      guard views[id] === input, let scene = snapshot, let node = scene.node(id),
        let hints: ExactSceneFieldHints = scene.row(id, .fieldhints), hints.editor_events & 2 != 0
      else { return }
      let mark = MarkedRange(node.generation)
      mark.secure = previous?.secure ?? false
      mark.update(input, range)
      objc_setAssociatedObject(input, MarkedRange.key, mark, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
      // Unmarking unchanged text can skip both the edit and selection delegates.
      mark.observer = CFRunLoopObserverCreateWithHandler(
        nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 0
      ) { [weak self, weak input] observer, _ in
        guard let self, let input, self.views[id] === input else {
          return CFRunLoopObserverInvalidate(observer)
        }
        if input.markedTextRange == nil { self.textInputDidChangeSelection(input) }
      }
      CFRunLoopAddObserver(CFRunLoopGetMain(), mark.observer, .commonModes)
      return
    }
    // An app assignment can arrive between unmarking and the queued callback.
    if previous?.settled == nil { previous?.settled = beforeWrite }
    guard let mark = previous, let observer = mark.observer else { return }
    CFRunLoopObserverInvalidate(observer)
    mark.observer = nil
    // UIKit may announce selection before it installs the final candidate.
    DispatchQueue.main.async { [weak self, weak input, weak mark] in
      guard let self, let input, let mark else { return }
      guard input.markedTextRange == nil else { return self.observeMarkedRange(input) }
      self.settleFieldLength(input)
      self.forgetMarkedRange(input)
      guard self.views[id] === input, let scene = self.snapshot, let current = scene.node(id),
        mark.generation == current.generation, current.flags & SceneFlag.disabled == 0,
        !scene.fieldInert(id), let target = scene.nativeTarget(id)
      else { return }
      let value = mark.settled ?? input.textInputText
      // A controlled editor with only a completion handler has no input turn to settle it.
      let readers = SceneFlag.fieldInput | SceneFlag.fieldChange
      if current.flags & (readers | SceneFlag.fieldComputed) == SceneFlag.fieldComputed {
        self.dirtyFields[id] = (value, .composition)
      }
      let segment = value.utf16.dropFirst(max(0, mark.prefix)).dropLast(max(0, mark.suffix))
      let data = String(segment) ?? ""
      let secure = mark.secure || input.textInputIsSecure
      let request = UInt64(data.utf8.count) << 1 | (secure ? 1 : 0)
      self.nativeInput(target, .compositionend, request: request, value: data + value)
    }
  }
}
