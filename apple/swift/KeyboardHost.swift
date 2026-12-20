import ObjectiveC
import UIKit

// The controller owns the observer so sessions without keyboard support carry no state.
@MainActor
final class KeyboardHost: NSObject {
  private weak var controller: ScreenController?
  private let onRest: ((SessionView) -> Void)?
  private weak var pendingWindow: UIWindow?
  private var generation: UInt = 0
  private weak var owner: SessionView?
  private weak var editor: UIView?
  private var observedFrame: CGRect?
  private var undockedFrame: CGRect?
  private var laidOutMinY: CGFloat?
  private var fitting = false
  private weak var resize: UIViewPropertyAnimator?

  private static let key = Unmanaged.passUnretained(KeyboardHost.self as AnyObject).toOpaque()

  private static func attached(to controller: ScreenController) -> KeyboardHost? {
    objc_getAssociatedObject(controller, key) as? KeyboardHost
  }

  static func ensure(on controller: ScreenController, onRest: ((SessionView) -> Void)? = nil) {
    guard attached(to: controller) == nil else { return }
    let host = KeyboardHost(controller: controller, onRest: onRest)
    objc_setAssociatedObject(controller, key, host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  static func recordLayout(on controller: ScreenController, base: CGRect, minY: CGFloat?) {
    guard base.width > 0, base.height > 0 else { return }
    attached(to: controller)?.laidOutMinY = minY
  }

  @objc private func guideChanged(_ note: NSNotification) {
    guard let reported = observedFrame, reported != .zero,
      let root = controller?.viewIfLoaded, let window = root.window,
      Self.belongs(note, to: window)
    else { return }
    let guide = root.keyboardLayoutGuide.layoutFrame
    guard !guide.isEmpty, guide.minY < root.safeAreaLayoutGuide.layoutFrame.maxY else {
      undockedFrame = nil
      return
    }
    // Suggestions can stretch the guide to full width. Keep the last floating position.
    guard guide.width < root.bounds.width else { return }
    // UIKit may finish undocking before it sends a new end frame.
    let frame = root.convert(guide, to: window.screen.coordinateSpace)
    if laidOutMinY != nil {
      if frame != reported { applyKeyboardFrame(frame) }
      return
    }
    guard frame != (undockedFrame ?? reported) else { return }
    undockedFrame = frame
    if let controller { keyboardGuideMoved(controller) }
    #if FIELD && SCROLL
      revealActive(in: window)
    #endif
  }

  #if FIELD && SCROLL
    private func revealActive(in window: UIWindow) {
      guard window.isKeyWindow, !window.isHidden,
        let input = activeEditor(in: window) as? (UIView & UITextInput),
        let id = UInt32(exactly: input.tag),
        let session = controller?.sessions.first(where: { $0.views[id] === input })
      else { return }
      Self.revealInsertionPoint(input, in: session)
    }

    static func revealCaret(
      in scroll: UIScrollView, owner: SessionView, previous: CGFloat?, clearance: CGFloat
    ) {
      guard previous != clearance else { return }
      revealCaret(in: scroll, owner: owner)
    }

    // Ignore the text view tracking its own selection tap. Enclosing scrolls still take priority.
    private static func isScrolling(_ input: UIView) -> Bool {
      sequence(first: input, next: { $0.superview }).dropFirst().contains { view in
        guard let scroll = view as? UIScrollView else { return false }
        return scroll.isTracking || scroll.isDragging || scroll.isDecelerating
      }
    }

    fileprivate static func revealCaret(in scroll: UIScrollView, owner: SessionView) {
      guard let window = scroll.window, window.isKeyWindow,
        !window.isHidden, let screen = window.rootViewController as? ScreenController,
        let input = attached(to: screen)?.activeEditor(in: window) as? (UIView & UITextInput),
        input.isDescendant(of: scroll), owns(input, in: owner), !nativeSearchField(input),
        !isScrolling(input)
      else { return }
      reveal(input, in: scroll, owner: owner)
    }

    static func revealInsertionPoint(_ input: UIView & UITextInput, in owner: SessionView) {
      guard input.isFirstResponder, let window = input.window, window.isKeyWindow, !window.isHidden,
        let screen = window.rootViewController as? ScreenController,
        let host = attached(to: screen),
        let id = UInt32(exactly: input.tag), owner.views[id] === input, !nativeSearchField(input)
      else { return }
      if host.laidOutMinY != nil {
        #if VIEWPORT
          guard !isScrolling(input) else { return }
          revealDockedCaret(input, in: owner)
        #endif
        return
      }

      guard let rect = host.undockedFrame ?? host.observedFrame, !rect.isEmpty,
        let end = input.selectedTextRange?.end
      else { return }
      let caret = input.convert(input.caretRect(for: end), to: window)
      let keyboard = window.convert(rect, from: window.screen.coordinateSpace)
      guard !caret.isEmpty, !caret.intersection(keyboard).isEmpty else { return }

      // Intersect clips from the window inward. Each scroll view’s own insets limit travel.
      var opening = window.bounds
      var choice: (UIScrollView, CGPoint)?
      let path = sequence(first: input as UIView, next: { $0.superview })
      for view in path.dropFirst().reversed() {
        let port = view as? UIScrollView
        guard port != nil || view.clipsToBounds else { continue }
        let visible = view.bounds.inset(by: port?.adjustedContentInset ?? .zero)
        let clear = visible.inset(by: credit(view, in: owner))
        let clip = view.convert(
          view.clipsToBounds ? clear.intersection(view.bounds) : clear, to: window)
        // Moving a parent carries this clip along with the caret.
        if !clip.contains(caret) { choice = nil }
        opening = opening.intersection(clip)
        guard let scroll = port else { continue }
        guard !scroll.isTracking, !scroll.isDragging, !scroll.isDecelerating else { return }
        guard !opening.isEmpty, scroll.isScrollEnabled, let key = UInt32(exactly: view.tag),
          owner.views[key] === scroll
        else { continue }
        let cursor = scroll.convert(caret, from: window)
        let exposed = scroll.convert(opening, from: window)
        let keys = scroll.convert(keyboard, from: window)
        let scale = max(1, scroll.traitCollection.displayScale)
        var best: CGFloat = .infinity
        var target = scroll.contentOffset
        func tryMove(_ distance: CGFloat, horizontal: Bool) {
          let step = (distance * scale).rounded(.awayFromZero) / scale
          guard abs(step) < best else { return }
          let dx = horizontal ? step : 0
          let dy = horizontal ? 0 : step
          let next = visible.offsetBy(dx: dx, dy: dy)
          guard exposed.contains(cursor.offsetBy(dx: -dx, dy: -dy)) else { return }
          if horizontal {
            guard next.minX >= 0, next.maxX <= scroll.contentSize.width else { return }
          } else {
            guard next.minY >= 0, next.maxY <= scroll.contentSize.height else { return }
          }
          best = abs(step)
          target = CGPoint(x: scroll.contentOffset.x + dx, y: scroll.contentOffset.y + dy)
        }
        // The keyboard edge itself can be behind an enclosing clip.
        tryMove(cursor.maxY - min(keys.minY, exposed.maxY), horizontal: false)
        tryMove(cursor.minY - max(keys.maxY, exposed.minY), horizontal: false)
        tryMove(cursor.maxX - min(keys.minX, exposed.maxX), horizontal: true)
        tryMove(cursor.minX - max(keys.maxX, exposed.minX), horizontal: true)
        if best.isFinite { choice = (scroll, target) }
      }
      if let (port, offset) = choice { port.setContentOffset(offset, animated: false) }
    }

    private static func credit(_ view: UIView, in owner: SessionView) -> UIEdgeInsets {
      guard let id = UInt32(exactly: view.tag), owner.views[id] === view else { return .zero }
      return reorderCredit(owner, id)
    }

    fileprivate static func reveal(
      _ input: UIView & UITextInput, in scroll: UIScrollView, owner: SessionView
    ) {
      guard scroll.isScrollEnabled, let end = input.selectedTextRange?.end else { return }
      let paid = credit(scroll, in: owner)
      let visible = scroll.bounds.inset(by: scroll.adjustedContentInset).inset(by: paid)
      let caret = input.convert(input.caretRect(for: end), to: scroll)
      guard !visible.isEmpty, !caret.isEmpty, !visible.contains(caret) else { return }
      // Fit the editor around the caret vertically and reveal only the caret horizontally.
      let field = input.convert(input.bounds, to: scroll)
      let height = min(visible.height, field.height)
      let top = min(max(field.minY, caret.midY - height / 2), field.maxY - height)
      // Include edges cleared by document padding without extending native scroll travel.
      let target = CGRect(
        x: caret.minX - paid.left, y: top - paid.top,
        width: caret.width + paid.left + paid.right, height: height + paid.top + paid.bottom)
      scroll.scrollRectToVisible(target, animated: false)
    }
  #endif

  private init(controller: ScreenController, onRest: ((SessionView) -> Void)?) {
    self.onRest = onRest
    self.controller = controller
    super.init()
    func observe(_ action: Selector, _ names: Notification.Name...) {
      for name in names {
        NotificationCenter.default.addObserver(self, selector: action, name: name, object: nil)
      }
    }
    observe(
      #selector(handleKeyboard(_:)), UIResponder.keyboardWillChangeFrameNotification,
      UIResponder.keyboardWillShowNotification, UIResponder.keyboardWillHideNotification)
    #if FIELD && SCROLL
      let follows = true
    #else
      let follows = followsKeyboardGuide(controller)
    #endif
    if follows {
      controller.viewIfLoaded?.keyboardLayoutGuide.followsUndockedKeyboard = true
      observe(#selector(guideChanged(_:)), UIResponder.keyboardDidChangeFrameNotification)
    }
    guard onRest != nil else { return }
    observe(
      #selector(editingBegan(_:)), UITextField.textDidBeginEditingNotification,
      UITextView.textDidBeginEditingNotification)
    observe(
      #selector(expire(_:)), UIWindow.didResignKeyNotification, UIWindow.didBecomeHiddenNotification
    )
    observe(
      #selector(settled(_:)), UIResponder.keyboardDidChangeFrameNotification,
      UIResponder.keyboardDidShowNotification, UIResponder.keyboardDidHideNotification)
  }

  deinit { NotificationCenter.default.removeObserver(self) }

  private static func endFrame(_ note: NSNotification) -> CGRect? {
    (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue
  }

  @objc private func handleKeyboard(_ notification: NSNotification) {
    let root = controller?.viewIfLoaded
    if let window = root?.window, !Self.belongs(notification, to: window) { return }
    let end = Self.endFrame(notification)
    let rect: CGRect
    if notification.name == UIResponder.keyboardWillHideNotification {
      // A pinch can report a hide at the floating destination. Confirm it with the guide.
      if let end, end == observedFrame, let root, let window = root.window {
        let live = root.keyboardLayoutGuide.layoutFrame
        if !live.isEmpty, live.width < root.bounds.width, live.intersects(root.bounds),
          root.convert(live, to: window.screen.coordinateSpace) == end
        {
          return
        }
      }
      rect = .zero
    } else {
      guard let end else { return }
      rect =
        (end.origin.x + end.origin.y + end.size.width + end.size.height).isFinite ? end : .zero
    }
    applyKeyboardFrame(rect, info: notification.userInfo)
  }

  private func applyKeyboardFrame(_ rect: CGRect, info: [AnyHashable: Any]? = nil) {
    if onRest != nil { cancelPending() }
    let moved = observedFrame != rect && undockedFrame != rect
    if rect == .zero || (moved && !rect.isEmpty) { undockedFrame = nil }
    observedFrame = rect
    guard let controller, let root = controller.viewIfLoaded else { return }
    let minY = openKeyboardMinY(in: root)
    // The last editor owns the final zero on undock, even after it resigns.
    if onRest != nil, let window = root.window, !window.isHidden, window.isKeyWindow,
      minY == nil || selectEditor(in: controller, window: window),
      let owner, owner.window === window, controller.sessions.contains(where: { $0 === owner })
    {
      pendingWindow = window
    }
    if minY != laidOutMinY {
      root.setNeedsLayout()
      guard root.window != nil else { return }
      // A zero-duration dismissal would add the unfinished motion to the restored frame.
      if let resize, resize.state == .active { resize.stopAnimation(true) }
      if let duration = info?[UIResponder.keyboardAnimationDurationUserInfoKey] as? TimeInterval,
        duration.isFinite, duration > 0
      {
        let raw = info?[UIResponder.keyboardAnimationCurveUserInfoKey] as? Int ?? 0
        // A nested convenience animator cannot stop. Use a separate one and keep the
        // keyboard’s duration even when its curve has no public UIView name.
        let animator =
          raw > UIView.AnimationCurve.linear.rawValue
          ? UIViewPropertyAnimator(duration: duration, dampingRatio: 1)
          : UIViewPropertyAnimator(duration: duration, curve: .init(rawValue: raw) ?? .easeInOut)
        animator.addAnimations {
          let previous = self.fitting
          self.fitting = true
          defer { self.fitting = previous }
          root.layoutIfNeeded()
          #if VIEWPORT
            for view in controller.sessions { view.publishPendingViewport(forKeyboard: true) }
          #endif
        }
        resize = animator
        animator.startAnimation()
      } else {
        root.layoutIfNeeded()
      }
    }
    if moved { keyboardGuideMoved(controller) }
    #if FIELD && SCROLL
      if moved, minY == nil, !rect.isEmpty, let window = root.window {
        revealActive(in: window)
      }
    #endif
  }

  // An editor in a sheet or search bar can sit outside its session’s view hierarchy.
  static func owns(_ input: UIView, in view: SessionView) -> Bool {
    guard let window = view.window, input.window === window else { return false }
    #if FIELD
      if let host = (input as? any TextInputView)?.textInputHost {
        guard host === view, let id = UInt32(exactly: input.tag) else { return false }
        return host.views[id] === input
      }
      // A replaced search field can still be attached during the transition.
      if nativeSearchField(input) { return false }
    #endif
    return input.isDescendant(of: view)
  }

  private func activeEditor(in window: UIWindow) -> UIView? {
    if let editor, editor.window === window, editor.isFirstResponder { return editor }
    editor = Self.firstResponder(in: window)
    return editor
  }

  private func selectEditor(in controller: ScreenController, window: UIWindow) -> Bool {
    // Retain the recipient of a future dismissal after the editor resigns.
    guard let input = activeEditor(in: window),
      let view = controller.sessions.first(where: { Self.owns(input, in: $0) })
    else { return false }
    owner = view
    return true
  }

  static func firstResponder(in view: UIView) -> UIView? {
    // Look past forwarding containers and stop before the editor’s private subviews.
    let focused = view.isFirstResponder
    if focused && (view is UITextField || view is UITextView) { return view }
    for child in view.subviews {
      if let input = firstResponder(in: child) { return input }
    }
    return focused ? view : nil
  }

  private func cancelPending() {
    generation &+= 1
    pendingWindow = nil
  }

  // Focus can move between key windows without a hide or frame change.
  @objc private func editingBegan(_ note: NSNotification) {
    guard let input = note.object as? UIView, let window = input.window,
      window.isKeyWindow, !window.isHidden,
      let controller, let host = controller.viewIfLoaded?.window,
      host.screen === window.screen
    else { return }
    let target = window === host ? controller.sessions.first { Self.owns(input, in: $0) } : nil
    if target !== owner { retireEditor() }
    if let target {
      owner = target
      editor = input
    }
  }

  @objc private func expire(_ note: NSNotification) {
    guard let window = note.object as? UIWindow,
      window === pendingWindow || window === owner?.window
    else { return }
    retireEditor()
  }

  private func retireEditor() {
    cancelPending()
    owner = nil
    editor = nil
  }

  private static func belongs(_ note: NSNotification, to window: UIWindow) -> Bool {
    if let screen = note.object as? UIScreen, screen !== window.screen { return false }
    return note.userInfo?[UIResponder.keyboardIsLocalUserInfoKey] as? Bool != false
  }

  @objc private func settled(_ note: NSNotification) {
    guard let onRest, let controller, let window = pendingWindow, Self.belongs(note, to: window)
    else { return }
    guard controller.viewIfLoaded?.window === window, !window.isHidden, window.isKeyWindow else {
      cancelPending()
      return
    }
    let end =
      note.name == UIResponder.keyboardDidHideNotification ? CGRect.zero : Self.endFrame(note)
    guard let end, end == observedFrame, let view = owner else { return }
    let current = generation
    // Removing a field can finish dismissal before the queued viewport report runs.
    DispatchQueue.main.async { [weak self, weak view, weak window] in
      guard let self, self.generation == current, let window, self.pendingWindow === window,
        !window.isHidden, window.isKeyWindow, let view, view.window === window,
        let controller = self.controller, controller.sessions.contains(where: { $0 === view })
      else { return }
      if openKeyboardMinY(in: controller.view) == nil {
        self.retireEditor()
      } else {
        self.cancelPending()
        guard let input = self.activeEditor(in: window), Self.owns(input, in: view) else { return }
      }
      onRest(view)
    }
  }

  // A sheet above the keyboard still needs the guide in its own coordinates.
  static func keyboardGuide(in view: UIView) -> (UInt8, CGRect)? {
    guard let window = view.window, let screen = window.rootViewController as? ScreenController,
      let root = screen.viewIfLoaded, let host = attached(to: screen)
    else { return nil }
    let docked = dockedKeyboardFrame(in: root)
    let local: CGRect
    if host.observedFrame == .zero { return (1, .zero) }
    if let reported = host.observedFrame {
      // The guide can move while notifications still report a line at the bottom.
      let live = root.keyboardLayoutGuide.layoutFrame
      if docked == nil, !live.isEmpty, live.width < root.bounds.width,
        live.minY < root.safeAreaLayoutGuide.layoutFrame.maxY
      {
        local = live
      } else {
        let frame = host.undockedFrame ?? reported
        guard !frame.isEmpty else { return (1, .zero) }
        local = root.convert(frame, from: window.screen.coordinateSpace)
      }
    } else if let docked {
      local = docked
    } else {
      let guide = root.keyboardLayoutGuide.layoutFrame
      guard guide.minY < root.safeAreaLayoutGuide.layoutFrame.maxY else { return (1, .zero) }
      local = guide
    }
    guard !local.isEmpty, local.intersects(root.bounds) else { return (1, .zero) }
    let rect = view.convert(local, from: root).offsetBy(
      dx: -view.bounds.minX, dy: -view.bounds.minY)
    return (docked == nil ? 3 : 2, rect)
  }

  private static func observer(for host: UIView) -> KeyboardHost? {
    var at: UIResponder? = host.next
    while let current = at, !(current is ScreenController) { at = current.next }
    guard let screen = at as? ScreenController else { return nil }
    return attached(to: screen)
  }

  static func animatingResize(_ view: SessionView) -> Bool {
    UIView.inheritedAnimationDuration > 0 && observer(for: view)?.fitting == true
  }

  static func overlapRect(in host: UIView) -> CGRect? {
    guard let screenRect = observer(for: host)?.observedFrame else { return nil }
    guard !screenRect.isEmpty else { return .zero }
    let local =
      host.window.map { host.convert(screenRect, from: $0.screen.coordinateSpace) }
      ?? host.convert(screenRect, from: nil)
    // A narrow floating keyboard can cross the bottom without blocking the whole window.
    let safe = host.bounds.inset(by: host.safeAreaInsets)
    guard (local.origin.x + local.origin.y + local.size.width + local.size.height).isFinite,
      local.minX <= safe.minX + 1, local.maxX >= safe.maxX - 1,
      local.maxY >= host.bounds.maxY - 1
    else { return .zero }
    let overlap = host.bounds.intersection(local)
    return overlap.isNull || overlap.isEmpty ? .zero : overlap
  }
}

#if FIELD && SCROLL && VIEWPORT
  // A port that ends at the docked keyboard already paid for it in its frame.
  @MainActor private func endsAtKeyboard(_ scroll: UIScrollView) -> Bool {
    guard let screen = scroll.window?.rootViewController as? ScreenController,
      let root = screen.viewIfLoaded, let top = openKeyboardMinY(in: root)
    else { return false }
    let edge = scroll.convert(scroll.bounds, to: root).maxY
    return abs(edge - top) <= 1 / max(1, scroll.traitCollection.displayScale)
  }

  @MainActor func revealResizedEditor(_ scroll: UIScrollView, in owner: SessionView) {
    guard endsAtKeyboard(scroll), let id = UInt32(exactly: scroll.tag),
      owner.views[id] === scroll, owner.scrollInsets.applied[id]?.keyboard != true
    else { return }
    KeyboardHost.revealCaret(in: scroll, owner: owner)
  }

  // An enclosing scroll view can clip the caret even after the editor reveals it.
  @MainActor private func revealDockedCaret(_ input: UIView & UITextInput, in owner: SessionView) {
    var parent = input.superview
    while let view = parent, view !== owner {
      if let scroll = view as? UIScrollView, let id = UInt32(exactly: view.tag),
        owner.views[id] === scroll,
        owner.scrollInsets.applied[id]?.keyboard == true || endsAtKeyboard(scroll)
      {
        KeyboardHost.reveal(input, in: scroll, owner: owner)
      }
      parent = view.superview
    }
  }
#endif

@inline(__always) private func followsKeyboardGuide<T: UIViewController>(_: T) -> Bool { false }
@inline(__always) private func keyboardGuideMoved<T: UIViewController>(_: T) {}
