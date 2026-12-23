#if SCROLL
  final class SearchEditor: UISearchTextField {
    var editingNow = true
    var marked: UITextRange?
    override var markedTextRange: UITextRange? { marked }
    var attempts = 0
    override var isFirstResponder: Bool { editingNow }
    override func becomeFirstResponder() -> Bool {
      attempts += 1
      editingNow = true
      return true
    }
    var dismissed = false
    override func endEditing(_ force: Bool) -> Bool {
      dismissed = true
      return true
    }
  }
  final class EditorContainer: UIView {
    override var isFirstResponder: Bool { subviews.first?.isFirstResponder == true }
  }
  final class CommandField: UITextField, TextInputView {
    weak var textInputHost: SessionView?
    var mockEditing = false
    override var isFirstResponder: Bool { mockEditing }
    override func endEditing(_ force: Bool) -> Bool {
      textInputHost?.calls.append(force ? "forced" : "editor blur")
      return true
    }
    var textInputIsEnabled: Bool { isEnabled }
    override var canBecomeFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool {
      textInputHost?.calls.append("focus")
      return true
    }
  }

  extension SessionView {
    struct Insets {
      struct Contribution {
        var keyboard = true
        var credit = UIEdgeInsets.zero
      }
      var applied: [UInt32: Contribution] = [:]
    }
  }

  class ViewportScroll: UIScrollView {
    var animatedReveal = CGRect.null
  }

  private final class GuideSheet: UIView {
    var reports: [CGRect] = []
  }

  @MainActor func keyboardGuideMoved(_ screen: ScreenController) {
    for case let sheet as GuideSheet in screen.viewIfLoaded?.subviews ?? [] {
      if let (_, frame) = KeyboardHost.keyboardGuide(in: sheet) { sheet.reports.append(frame) }
    }
  }

  extension KeyboardResizeMain {
    static func checkGuides(_ root: FakeRootView, openRect: CGRect) {
      let sheet = UIView(frame: CGRect(x: 20, y: 120, width: 280, height: 410))
      root.addSubview(sheet)
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      check(
        KeyboardHost.keyboardGuide(in: sheet)?.0 == 1,
        "resting guide must ignore the home indicator")
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      let docked = KeyboardHost.keyboardGuide(in: sheet)
      check(
        docked?.0 == 2 && docked?.1 == openRect.offsetBy(dx: -20, dy: -120),
        "a nested guide retains the portion below the sheet")
      let pane = UIView(frame: CGRect(x: 40, y: 0, width: 210, height: 410))
      let embedded = UIView(frame: pane.bounds)
      sheet.addSubview(pane)
      pane.addSubview(embedded)
      check(
        openKeyboardMinY(in: pane) == 388 && FoldHost.sampleKeyboardHeight(of: embedded) == 22,
        "embedded session lost the local docked overlap")
      let prior = root.fakeKeyboard.overrideFrame
      let floated = CGRect(x: 40, y: 310, width: 290, height: 220)
      root.fakeKeyboard.overrideFrame = floated
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: floated)
      check(
        KeyboardHost.keyboardGuide(in: sheet)?.0 == 3 && openKeyboardMinY(in: root) == nil,
        "a settled floating guide inherited the old docked height")
      check(
        openKeyboardMinY(in: pane) == nil && FoldHost.sampleKeyboardHeight(of: embedded) == 0
          && KeyboardHost.keyboardGuide(in: pane)?.1 == floated.offsetBy(dx: -60, dy: -120),
        "floating keyboard spanning a child reserved its bottom edge")
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: floated)
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: floated)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: floated)
      check(
        KeyboardHost.keyboardGuide(in: sheet)?.1 == floated.offsetBy(dx: -20, dy: -120),
        "the first pinch hid an on-screen floating guide")
      postKeyboard(
        UIResponder.keyboardWillHideNotification,
        screenRect: floated.offsetBy(dx: 0, dy: root.bounds.height))
      check(KeyboardHost.keyboardGuide(in: sheet)?.0 == 1, "offscreen dismissal left a stale guide")
      root.fakeKeyboard.overrideFrame = prior
      for x: CGFloat in [-90, 70] {
        let rect = CGRect(x: x, y: 604, width: 320, height: 240)
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: rect)
        let guide = KeyboardHost.keyboardGuide(in: sheet)
        check(
          guide?.0 == 3 && guide?.1 == rect.offsetBy(dx: -20, dy: -120),
          "floating guide must follow motion outside the sheet")
      }
      // A pinch can report the resting bottom line before the end notification.
      let line = CGRect(x: 0, y: root.bounds.maxY, width: root.bounds.width, height: 0)
      for x: CGFloat in [80, 30] {
        let live = CGRect(x: x, y: 240, width: 240, height: 210)
        root.fakeKeyboard.overrideFrame = live
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: line)
        check(
          KeyboardHost.keyboardGuide(in: sheet)?.1 == live.offsetBy(dx: -20, dy: -120),
          "a resting line masked a floating keyboard guide")
      }
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      check(KeyboardHost.keyboardGuide(in: sheet)?.1 == .zero, "dismissal must clear the guide")
      root.fakeKeyboard.overrideFrame = prior
      sheet.removeFromSuperview()
      check(KeyboardHost.keyboardGuide(in: sheet) == nil, "detached guide must be absent")
    }

    static func checkGuideReports(_ root: FakeRootView) {
      let sheet = GuideSheet(frame: CGRect(x: 20, y: 120, width: 280, height: 410))
      root.addSubview(sheet)
      defer { sheet.removeFromSuperview() }
      let floated = CGRect(x: 40, y: 310, width: 290, height: 220)
      let line = CGRect(x: 0, y: root.bounds.maxY, width: root.bounds.width, height: 0)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: line)
      // The reported line stays put through a drag and a return to rest.
      sheet.reports.removeAll()
      root.fakeKeyboard.overrideFrame = floated
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: line)
      let local = floated.offsetBy(dx: -20, dy: -120)
      check(sheet.reports == [local], "the sheet missed the floating guide")
      let rest = CGRect(
        x: 0, y: root.safeAreaLayoutGuide.layoutFrame.maxY,
        width: root.bounds.width, height: root.safeAreaInsets.bottom)
      root.fakeKeyboard.overrideFrame = rest
      for _ in 0..<2 {
        postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: line)
      }
      check(sheet.reports == [local, .zero], "the sheet kept a withdrawn floating guide")
      root.fakeKeyboard.overrideFrame = floated
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: line)
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: floated)
      check(
        sheet.reports == [local, .zero, local] && KeyboardHost.keyboardGuide(in: sheet)?.1 == local,
        "a pinch dismissed the last live guide before the frame caught up")
      root.fakeKeyboard.overrideFrame = rest
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: floated)
      check(
        sheet.reports == [local, .zero, local, .zero], "a real dismissal kept a floating guide")
    }

    static func checkBackSwipe(_ root: FakeRootView, _ body: SessionView, _ shown: CGRect) {
      let sheet = GuideSheet(frame: CGRect(x: 12, y: 70, width: 300, height: 500))
      root.addSubview(sheet)
      let outgoing = KeyboardField()
      let returning = KeyboardField()
      body.addSubview(outgoing)
      body.addSubview(returning)
      let prior = root.fakeKeyboard.overrideFrame
      defer {
        root.fakeKeyboard.overrideFrame = prior
        sheet.removeFromSuperview()
        outgoing.removeFromSuperview()
        returning.removeFromSuperview()
        postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      }
      let top = shown.minY + 42
      let side = CGRect(
        x: root.bounds.maxX, y: top, width: shown.width, height: root.bounds.maxY - top)
      func sample(_ y: CGFloat, _ phase: String) {
        root.layoutIfNeeded()
        check(
          body.lastResize.maxY == y,
          "\(phase): content ends at \(body.lastResize.maxY), expected \(y)")
        check(openKeyboardMinY(in: root) == y, "\(phase): viewport lost the guide")
        check(
          FoldHost.sampleKeyboardHeight(of: body) == Float(root.bounds.maxY - y),
          "\(phase): fold host disagreed with the viewport")
        let local = KeyboardHost.keyboardGuide(in: body)
        check(
          local?.0 == 2
            && local?.1 == CGRect(x: 0, y: y, width: shown.width, height: root.bounds.maxY - y),
          "\(phase): controller read a different docked rectangle")
      }
      outgoing.mockEditing = true
      root.fakeKeyboard.overrideFrame = shown
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: shown)
      sample(shown.minY, "outgoing editor")
      outgoing.mockEditing = false
      returning.mockEditing = true
      root.fakeKeyboard.overrideFrame = side
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: shown)
      sample(top, "back swipe handoff")
      check(sheet.reports.last?.minY == top - 70, "handoff missed the local guide change")
      let reports = sheet.reports.count
      let layouts = body.resizeCount
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: shown)
      check(
        sheet.reports.count == reports && body.resizeCount == layouts,
        "repeating the handoff caused work")
      returning.mockEditing = false
      outgoing.mockEditing = true
      root.fakeKeyboard.overrideFrame = shown
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: shown)
      sample(shown.minY, "cancelled back swipe")
      outgoing.mockEditing = false
      returning.mockEditing = true
      root.fakeKeyboard.overrideFrame = side.offsetBy(dx: -2 * shown.width, dy: 0)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: shown)
      sample(top, "completed back swipe")
      for end in [shown.offsetBy(dx: shown.width, dy: 0), shown.offsetBy(dx: 0, dy: shown.height)] {
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: end)
        check(
          openKeyboardMinY(in: root) == nil && KeyboardHost.keyboardGuide(in: body)?.0 == 1,
          "departing notification reused an active editor")
      }
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: shown)
      returning.mockEditing = false
      let foreign = KeyboardField()
      root.addSubview(foreign)
      foreign.mockEditing = true
      check(openKeyboardMinY(in: root) == nil, "a foreign editor claimed the sideways guide")
      foreign.removeFromSuperview()
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: shown)
      root.layoutIfNeeded()
      check(
        openKeyboardMinY(in: root) == nil && body.lastResize == root.bounds,
        "a departing guide beside the window held space after resignation")
      check(KeyboardHost.keyboardGuide(in: body)?.0 == 1, "departing guide appeared to float")
    }

    static func checkCarets(_ root: FakeRootView, openRect: CGRect) {
      // A tall editor can straddle both edges. UIKit owns the insertion point.
      let noteController = ScreenController()
      let panel = FakeRootView(frame: root.bounds)
      noteController.view = panel
      KeyboardHost.ensure(on: noteController)
      let phone = KeyboardWindow(frame: panel.bounds)
      phone.rootViewController = noteController
      phone.isHidden = false
      let body = SessionView(frame: panel.bounds, identity: 4)
      panel.addSubview(body)
      noteController.sessions = [body]
      checkGuides(panel, openRect: openRect)
      checkBackSwipe(panel, body, openRect)
      final class ActiveNote: UITextView {
        var selecting = false
        override var isTracking: Bool { selecting || super.isTracking }
        override var isFirstResponder: Bool { true }
      }
      final class NoteList: ViewportScroll {
        var simulatedDrag = false
        var simulatedDeceleration = false
        override var isDecelerating: Bool { simulatedDeceleration }
        override var isDragging: Bool { simulatedDrag }
      }
      let list = NoteList(frame: panel.bounds)
      list.contentInsetAdjustmentBehavior = .never
      list.contentSize = CGSize(width: 390, height: 1200)
      body.addSubview(list)
      let note = ActiveNote(frame: CGRect(x: 16, y: 570, width: 358, height: 160))
      note.text = "Visible insertion point"
      note.selectedRange = NSRange(location: 7, length: 0)
      list.addSubview(note)
      panel.layoutIfNeeded()
      func caretVisible() -> Bool {
        let caret = note.caretRect(for: note.selectedTextRange!.end)
        return !caret.isEmpty
          && list.bounds.inset(by: list.adjustedContentInset)
            .contains(note.convert(caret, to: list))
      }
      check(caretVisible(), "the editor must start visible")
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
      // The native keyboard can settle before the port receives its inset.
      func changeInset(_ scroll: UIScrollView, from prior: CGFloat?, to bottom: CGFloat) {
        let reveal = KeyboardHost.prepareCaretReveal(
          in: scroll, owner: body, previous: prior, clearance: bottom)
        scroll.contentInset.bottom = bottom
        reveal?()
      }
      let firstReveal = KeyboardHost.prepareCaretReveal(
        in: list, owner: body, previous: nil, clearance: 336)
      list.contentInset = UIEdgeInsets(top: 78, left: 0, bottom: 336, right: 0)
      check(!caretVisible(), "the new inset must cover the caret")
      firstReveal?()
      check(caretVisible(), "docked keyboard left the insertion point covered")
      let visible = list.bounds.inset(by: list.adjustedContentInset)
      check(visible.contains(note.frame), "a short editor must fit above the keyboard")
      check(
        KeyboardHost.prepareCaretReveal(in: list, owner: body, previous: 336, clearance: 336)
          == nil,
        "unchanged keyboard reclaimed a manual scroll")
      changeInset(list, from: 336, to: 662)
      let clip = list.bounds.inset(by: list.adjustedContentInset)
      check(
        caretVisible() && note.frame.intersection(clip).height == clip.height,
        "a tall editor must expose its caret and fill the available height")
      // Another line can move below the same keyboard without a new inset.
      list.tag = 8
      note.tag = 9
      body.views[8] = list
      body.views[9] = note
      note.text = "One\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight"
      note.selectedRange = NSRange(location: note.text.utf16.count, length: 0)
      note.layoutIfNeeded()
      check(!caretVisible(), "the last line must start below the keyboard")
      let before = list.contentOffset
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(list.contentOffset == before, "an uncovered list followed an edit")
      body.scrollInsets.applied[8] = .init()
      body.views[9] = nil
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(list.contentOffset == before, "a retired editor moved the list")
      body.views[9] = note
      phone.current = false
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(list.contentOffset == before, "an inactive window followed an edit")
      phone.current = true
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(caretVisible(), "typing below the keyboard left the last line covered")
      list.contentOffset = before
      // Both the viewport and the selection can request a reveal while
      // UIKit is still moving a different scroll view on the editor's path.
      let page = NoteList(frame: panel.bounds)
      page.contentInsetAdjustmentBehavior = .never
      page.contentSize = list.frame.size
      page.contentInset.bottom = 662
      body.addSubview(page)
      page.addSubview(list)
      page.tag = 10
      body.views[10] = page
      body.scrollInsets.applied[10] = .init()
      let offset = page.contentOffset
      func unchanged() -> Bool {
        list.contentOffset == before && page.contentOffset == offset
      }
      page.simulatedDrag = true
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(unchanged(), "the docked editor moved during its parent's drag")
      changeInset(list, from: 336, to: 662)
      check(unchanged(), "a keyboard resize interrupted the parent's drag")
      page.simulatedDrag = false
      body.scrollInsets.applied[8] = nil
      list.simulatedDeceleration = true
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(unchanged(), "a selection moved the page during inner deceleration")
      page.contentInset.bottom = 0
      changeInset(page, from: nil, to: 662)
      check(unchanged(), "a keyboard resize interrupted inner deceleration")
      list.simulatedDeceleration = false
      page.contentInset.bottom = 0
      changeInset(page, from: nil, to: 662)
      check(page.contentOffset != offset, "the outer list failed to resume")
      page.contentOffset = offset
      body.scrollInsets.applied[8] = .init()
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(caretVisible() && page.contentOffset == offset, "the inner list failed to resume")
      body.addSubview(list)
      page.removeFromSuperview()
      body.views[10] = nil
      body.scrollInsets.applied[10] = nil
      // Tapping a partly visible line changes only the selection. The
      // enclosing list can still expose the full caret above the keyboard.
      note.selectedRange = NSRange(location: 9, length: 0)
      let third = note.convert(note.caretRect(for: note.selectedTextRange!.end), to: list)
      list.contentOffset.y = third.midY + 2 - clip.height - list.adjustedContentInset.top
      let manual = list.contentOffset
      check(!caretVisible(), "the third line must start clipped")
      list.simulatedDrag = true
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(list.contentOffset == manual, "a selection interrupted the reader's drag")
      list.simulatedDrag = false
      note.selecting = true
      KeyboardHost.revealInsertionPoint(note, in: body)
      note.selecting = false
      check(caretVisible(), "a selection stayed behind the docked keyboard until typing")
      check(note.selectedRange == NSRange(location: 9, length: 0), "reveal moved the selection")
      note.selectedRange = NSRange(location: note.text.utf16.count, length: 0)
      list.contentOffset = .zero
      panel.setNeedsLayout()
      panel.layoutIfNeeded()
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
      changeInset(list, from: 662, to: 662)
      check(list.contentOffset == .zero, "unchanged keyboard reclaimed a manual scroll")
      // Changing the keyboard height alone must not undo a manual scroll.
      changeInset(list, from: 662, to: 612)
      check(list.contentOffset == .zero, "a shorter keyboard reclaimed a manual scroll")
      changeInset(list, from: 612, to: 662)
      check(list.contentOffset == .zero, "a taller keyboard reclaimed a manual scroll")
      // Document padding can pay part of the obstruction. The adjusted
      // inset then describes more travel than the keyboard leaves visible.
      list.contentInset.bottom -= 40
      list.contentOffset.y = clip.minY - list.adjustedContentInset.top
      body.scrollInsets.applied[8]?.credit.bottom = 40
      check(caretVisible(), "the native inset alone must allow the last line")
      KeyboardHost.revealInsertionPoint(note, in: body)
      let last = note.convert(note.caretRect(for: note.selectedTextRange!.end), to: list)
      check(
        list.bounds.inset(by: list.adjustedContentInset).maxY - 40 >= last.maxY,
        "credited padding left the caret under the keyboard")
      check(list.contentInset.bottom == 622, "revealing the caret rewrote the signed range")
      // Growing a header shrinks the list from above. The keyboard stays
      // put and the bottom inset remains the same.
      body.scrollInsets.applied[8]?.credit.bottom = 0
      list.contentInset.bottom = 336
      list.contentOffset.y = last.maxY - openRect.minY + 12
      check(caretVisible(), "the caret must start above the fixed keyboard")
      let selection = note.selectedRange
      let insetResize = followVisibleCaret(in: body, framing: [8])
      list.frame = list.frame.inset(by: UIEdgeInsets(top: 140, left: 0, bottom: 0, right: 0))
      check(!caretVisible(), "the growing header must cover the caret")
      insetResize?()
      check(caretVisible(), "a shorter inset list left the caret covered")
      check(
        list.contentInset.bottom == 336 && note.selectedRange == selection,
        "revealing the resized editor changed its inset or selection")
      if #available(iOS 17.4, *) {
        let frame = list.frame
        let size = list.contentSize
        let editor = note.frame
        for (matches, y) in [(false, 356), (true, 356), (false, 150), (true, 150)] {
          list.frame.size = CGSize(width: 653, height: 556)
          list.contentSize = CGSize(width: 653, height: 943)
          list.contentInset = UIEdgeInsets(top: 0, left: 0, bottom: 230, right: 0)
          list.contentOffset.y = 483
          note.frame = CGRect(x: 36, y: 858, width: 180, height: 40)
          list.animatedReveal = note.frame.offsetBy(dx: matches ? 0 : 32, dy: 0)
          list.scrollRectToVisible(list.animatedReveal, animated: true)
          check(list.isScrollAnimating, "the field reveal must start before reflow")
          let reflow = followVisibleCaret(in: body, framing: [8])
          list.frame.size = CGSize(width: 280, height: 564)
          list.contentSize = CGSize(width: 280, height: 690)
          note.frame = CGRect(x: 40, y: 604, width: 180, height: 40)
          list.bounds.origin.y = CGFloat(y)
          reflow?()
          check(
            list.contentOffset.y == (matches ? 310 : CGFloat(y)),
            "reflow lost the animated field target")
          list.stopScrollingAndZooming()
        }
        for (gap, enabled) in [(0.0, true), (12.0, true), (0.0, false)] {
          list.isScrollEnabled = enabled
          list.frame.size = CGSize(width: 653, height: 556)
          list.contentSize = CGSize(width: 653, height: 943)
          note.frame = CGRect(x: 36, y: 858, width: 180, height: 40)
          list.contentOffset.y = 572 + gap
          let reflow = followVisibleCaret(in: body, framing: [8])
          list.frame.size = CGSize(width: 280, height: 564)
          list.contentSize = CGSize(width: 280, height: 690)
          note.frame = CGRect(x: 40, y: 604, width: 180, height: 40)
          list.bounds.origin.y = 356
          reflow?()
          check(
            list.contentOffset.y == (gap == 0 && enabled ? 310 : 356),
            "a docked field lost its lower edge")
        }
        list.isScrollEnabled = true
        // Closing the display wraps text above a visible editor. The port grows taller.
        list.frame.size = CGSize(width: 951, height: 669)
        list.contentSize = CGSize(width: 951, height: 720)
        list.contentInset = UIEdgeInsets(top: 82, left: 0, bottom: 264, right: 0)
        list.contentOffset.y = 315
        note.frame = CGRect(x: 16, y: 664, width: 300, height: 40)
        note.selectedRange = NSRange(location: 0, length: 0)
        note.layoutIfNeeded()
        note.contentOffset = .zero
        check(caretVisible(), "the editor must start above the inner keyboard")
        let narrow = followVisibleCaret(in: body, framing: [8])
        list.frame.size = CGSize(width: 466, height: 678)
        list.contentSize = CGSize(width: 466, height: 830)
        list.contentInset.bottom = 304
        note.frame.origin.y += 110
        check(!caretVisible(), "the cover must wrap the rows above the editor")
        narrow?()
        check(caretVisible(), "a narrower list left the visible caret behind the keyboard")
        note.selectedRange = selection
        list.frame = frame
        list.contentSize = size
        list.contentInset = UIEdgeInsets(top: 78, left: 0, bottom: 336, right: 0)
        note.frame = editor
        note.layoutIfNeeded()
      }
      // The reader may have left the first few lines in view.
      for partial in [false, true] {
        list.contentOffset.y = partial ? note.frame.midY - list.bounds.height + 336 : 0
        let opening = list.bounds.inset(by: list.adjustedContentInset)
        check(opening.intersects(note.frame) == partial, "wrong editor exposure")
        check(!caretVisible(), "the reader must start away from the editor")
        let reading = list.contentOffset
        let readingResize = followVisibleCaret(in: body, framing: [8])
        list.frame = list.frame.inset(by: UIEdgeInsets(top: 24, left: 0, bottom: 0, right: 0))
        readingResize?()
        check(list.contentOffset == reading, "a shorter list reclaimed a manual scroll")
      }
      // A content resize spends the keyboard clearance in the frame.
      body.scrollInsets.applied.removeAll()
      list.contentInset = .zero
      list.frame = CGRect(x: 0, y: 404, width: 390, height: 100)
      list.contentOffset = .zero
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(list.contentOffset == .zero, "an unrelated port followed the keyboard")
      list.frame.size.height = 104
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(caretVisible(), "an edit stayed below the resized viewport")
      list.frame = panel.bounds
      list.contentOffset = .zero
      check(caretVisible(), "the last line must fit before the frame shrinks")
      let frameResize = followVisibleCaret(in: body, framing: [8])
      list.frame = CGRect(x: 0, y: 404, width: 390, height: 104)
      frameResize?()
      check(
        caretVisible() && list.contentInset == .zero,
        "a shorter port must reveal the caret without a second inset")
      // An undocked keyboard can move over a stationary caret. Only the
      // enclosing list should move, even without a settled-height listener.
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      list.frame = panel.bounds
      list.contentOffset = .zero
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(caretVisible(), "the editor must fit with the keyboard hidden")
      let hiddenResize = followVisibleCaret(in: body, framing: [8])
      list.frame = list.frame.inset(by: UIEdgeInsets(top: 180, left: 0, bottom: 0, right: 0))
      check(!caretVisible(), "the header must hide the last line without a keyboard")
      hiddenResize?()
      check(caretVisible(), "a shorter list clipped the editor without a software keyboard")
      // Typing with hardware keys brings the insertion point back.
      list.contentOffset = .zero
      check(!caretVisible(), "the last line must start below the shorter list")
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(caretVisible(), "typing with no software keyboard left the caret hidden")
      list.contentOffset = .zero
      let outside = CGRect(x: 0, y: panel.bounds.maxY + 44, width: 390, height: 220)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: outside)
      check(list.contentOffset == .zero, "an offscreen keyboard reclaimed a manual scroll")
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(caretVisible(), "typing with an offscreen keyboard left the caret hidden")
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      list.frame = panel.bounds
      list.contentOffset = .zero
      list.contentInset = UIEdgeInsets(top: 12, left: 0, bottom: 14, right: 0)
      let savedInsets = list.adjustedContentInset
      func cursor() -> CGRect {
        note.convert(note.caretRect(for: note.selectedTextRange!.end), to: panel)
      }
      func floatKeys(_ rect: CGRect) {
        let screen = phone.screen.coordinateSpace.convert(rect, from: panel)
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: screen)
        postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: screen)
      }
      let initialCursor = cursor()
      let keys = CGRect(
        x: initialCursor.minX - 20, y: initialCursor.minY - 8, width: 200, height: 112)
      let count = body.resizeCount
      // UIKit reports a resting bottom line while the guide follows the
      // floating keyboard. A second drag can report that very same line.
      let bottomLine = CGRect(x: 0, y: panel.bounds.maxY, width: panel.bounds.width, height: 0)
      panel.fakeKeyboard.overrideFrame = keys.offsetBy(dx: 90, dy: 0)
      floatKeys(bottomLine)
      check(cursor() == initialCursor, "the undocked guide moved an uncovered editor")
      panel.fakeKeyboard.overrideFrame = keys
      floatKeys(bottomLine)
      check(
        abs(cursor().maxY - keys.minY) < 1 && body.resizeCount == count
          && list.adjustedContentInset == savedInsets
          && FoldHost.sampleKeyboardHeight(of: body) == 0,
        "the empty notification hid a moving keyboard guide")
      check(panel.keyboardLayoutGuide.followsUndockedKeyboard, "the keyboard guide stayed docked")
      list.contentOffset = .zero
      floatKeys(bottomLine)
      check(list.contentOffset == .zero, "the same guide reclaimed a manual scroll")
      // An edit can cause UIKit to stretch the guide across the window
      // while its keyboard remains in the same place.
      panel.fakeKeyboard.overrideFrame = CGRect(
        x: 0, y: keys.minY, width: panel.bounds.width, height: keys.height)
      floatKeys(bottomLine)
      check(list.contentOffset == .zero, "a width-only guide change moved the editor")
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(abs(cursor().maxY - keys.minY) < 1, "the editor forgot the floating guide")
      panel.fakeKeyboard.overrideFrame = keys
      list.contentOffset = .zero
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: bottomLine)
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(list.contentOffset == .zero, "a stale guide reclaimed the editor after dismissal")
      panel.fakeKeyboard.overrideFrame = .zero
      floatKeys(keys.offsetBy(dx: 90, dy: 0))
      check(cursor() == initialCursor, "a keyboard beside the insertion point moved the list")
      floatKeys(keys)
      check(
        abs(cursor().maxY - keys.minY) < 1 && caretVisible(),
        "a floating keyboard covered the insertion point")
      check(
        body.resizeCount == count && list.adjustedContentInset == savedInsets
          && FoldHost.sampleKeyboardHeight(of: body) == 0,
        "a floating rectangle changed the viewport or the safe area")
      list.contentOffset = .zero
      floatKeys(keys)
      check(list.contentOffset == .zero, "duplicate floating frame reclaimed a manual scroll")
      // A keyboard that starts out floating can report its original
      // rectangle throughout a drag away from the caret and back.
      panel.fakeKeyboard.overrideFrame = keys.offsetBy(dx: 90, dy: 0)
      floatKeys(keys)
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(cursor() == initialCursor, "a stale floating report overruled the guide")
      panel.fakeKeyboard.overrideFrame = keys
      floatKeys(keys)
      check(abs(cursor().maxY - keys.minY) < 1, "the return drag left the caret covered")
      list.contentOffset = .zero
      floatKeys(keys)
      check(list.contentOffset == .zero, "a repeated drag reclaimed a manual scroll")
      let beside = keys.offsetBy(dx: 90, dy: 0)
      panel.fakeKeyboard.overrideFrame = beside
      floatKeys(beside)
      panel.fakeKeyboard.overrideFrame = keys
      floatKeys(beside)
      check(abs(cursor().maxY - keys.minY) < 1, "the guide lost the drag onto the caret")
      list.contentOffset = .zero
      floatKeys(beside)
      check(list.contentOffset == .zero, "a stale report replayed a completed drag")
      floatKeys(keys)
      check(list.contentOffset == .zero, "a late report replayed a completed drag")
      panel.fakeKeyboard.overrideFrame = .zero
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(
        cursor().intersection(keys).isEmpty && caretVisible(), "an edit stayed under floating keys")
      list.contentOffset.y = 160
      let below = CGRect(x: cursor().minX - 20, y: cursor().maxY - 104, width: 200, height: 112)
      list.simulatedDrag = true
      floatKeys(below)
      check(list.contentOffset.y == 160, "a floating keyboard interrupted a drag")
      list.simulatedDrag = false
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(abs(cursor().minY - below.maxY) < 1, "the closer opening below the keys was ignored")
      // A horizontal port can expose the caret to the left without moving vertically.
      list.contentSize = CGSize(width: 900, height: list.bounds.height - 26)
      list.contentOffset = CGPoint(x: 0, y: -12)
      let side = CGRect(x: cursor().minX - 4, y: cursor().minY - 38, width: 148, height: 120)
      body.views[9] = nil
      floatKeys(side.offsetBy(dx: -2, dy: 0))
      check(list.contentOffset.x == 0, "a retired editor moved the strip")
      body.views[9] = note
      floatKeys(side)
      check(
        abs(cursor().maxX - side.minX) < 1 && list.contentOffset.y == -12,
        "the horizontal port failed to reveal its caret beside floating keys")

      // A parent can cover the nearest exit even when the whole inner
      // viewport has room. The keyboard and the parent stay still.
      let outer = NoteList(frame: CGRect(x: 0, y: 52, width: 390, height: 370))
      outer.tag = 10
      outer.contentInsetAdjustmentBehavior = .never
      outer.contentSize = CGSize(width: 390, height: 1000)
      body.addSubview(outer)
      body.views[10] = outer
      outer.addSubview(list)
      list.frame = CGRect(x: 0, y: 80, width: 390, height: 400)
      list.contentInset = .zero
      list.contentSize = CGSize(width: 390, height: 1200)
      let rest = CGPoint(x: 0, y: 505)
      list.contentOffset = rest
      let anchor = CGPoint(x: 0, y: 80)
      outer.contentOffset = anchor
      func outerOpening() -> CGRect {
        outer.convert(outer.bounds.inset(by: outer.adjustedContentInset), to: panel)
      }
      let top = cursor().minY - outerOpening().minY - 6
      outer.contentInset.top = top
      outer.contentOffset = anchor
      let across = CGRect(x: 0, y: cursor().minY - 4, width: 390, height: 90)
      check(outerOpening().contains(cursor()) && caretVisible(), "nested caret must start visible")
      floatKeys(across)
      check(
        cursor().minY >= across.maxY && outerOpening().contains(cursor()) && caretVisible(),
        "the nearest opening put the caret under a parent inset")
      check(
        outer.contentOffset == anchor && outer.contentInset.top == top,
        "the outer reader moved when the inner editor had room")

      // The same edge can move into the parent document without
      // moving the controller or increasing native scroll travel.
      outer.contentInset.top = 0
      outer.contentOffset = anchor
      body.scrollInsets.applied[10] = .init(keyboard: false)
      body.scrollInsets.applied[10]?.credit.top = top
      list.contentOffset = rest
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(
        cursor().minY >= across.maxY && outer.contentOffset == anchor,
        "a floating keyboard pushed the caret under a credited header")
      body.scrollInsets.applied[10] = nil
      outer.contentInset.top = top
      outer.contentOffset = anchor
      list.contentOffset = rest
      outer.simulatedDrag = true
      floatKeys(across.offsetBy(dx: 0, dy: 1))
      check(
        list.contentOffset == rest && outer.contentOffset == anchor,
        "the inner editor moved during its parent's drag")
      outer.simulatedDrag = false
      outer.contentInset.bottom = outerOpening().maxY - cursor().maxY - 4
      floatKeys(across)
      check(
        list.contentOffset == rest && outer.contentOffset == anchor,
        "a fully obstructed opening moved the reader")

      // A fixed clipping view can hide the same exit without contributing
      // any inset. The outer scroll view can still carry the whole clip.
      outer.contentInset = .zero
      outer.contentOffset = anchor
      let mask = UIView(
        frame: list.frame.inset(by: UIEdgeInsets(top: top, left: 0, bottom: 0, right: 0)))
      mask.clipsToBounds = true
      outer.addSubview(mask)
      list.frame.origin = CGPoint(x: 0, y: -top)
      mask.addSubview(list)
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(
        cursor().minY >= across.maxY && mask.convert(mask.bounds, to: panel).contains(cursor()),
        "the nearest opening put the caret outside a clipping view")
      list.contentOffset = rest
      list.isScrollEnabled = false
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(
        cursor().maxY <= across.minY && outerOpening().contains(cursor())
          && list.contentOffset == rest && outer.contentOffset != anchor,
        "an immobile inner view prevented its parent from uncovering the caret")
      outer.contentOffset = anchor
      mask.bounds.origin.y += 60
      let hidden = cursor()
      check(
        !mask.convert(mask.bounds, to: panel).contains(hidden),
        "the fixed clip must hide the caret")
      floatKeys(across.offsetBy(dx: 0, dy: -60))
      check(
        outer.contentOffset == anchor,
        "the parent tried to fix a caret hidden inside a fixed clip")
      // The inner list can scroll beyond the keyboard edge to clear the
      // clipped band. Place the caret just outside each edge in turn.
      list.isScrollEnabled = true
      mask.bounds.origin = .zero
      mask.frame = outer.bounds.insetBy(dx: 100, dy: 90)
      list.frame = mask.bounds.insetBy(dx: -80, dy: -80)
      list.contentSize = CGSize(width: 900, height: 1200)
      note.frame.origin.x = 400
      let opening = mask.convert(mask.bounds, to: panel)
      let edges: [(CGFloat, CGFloat)] = [(0, -1), (0, 1), (-1, 0), (1, 0)]
      let corners: [(CGFloat, CGFloat)] = [(-1, -1), (-1, 1), (1, -1), (1, 1)]
      for (dx, dy) in edges + corners {
        let target = CGPoint(
          x: opening.midX + dx * (opening.width - hidden.width) / 2,
          y: opening.midY + dy * (opening.height - hidden.height) / 2)
        let start = cursor()
        list.contentOffset = CGPoint(
          x: list.contentOffset.x + start.midX - target.x - dx * 50,
          y: list.contentOffset.y + start.midY - target.y - dy * 50)
        let covered = cursor()
        let floating = CGRect(
          x: covered.midX - 100 + dx * 75, y: covered.midY - 56 + dy * 30,
          width: 200, height: 112)
        check(floating.contains(covered) && !opening.intersects(floating), "invalid clipped band")
        floatKeys(floating)
        check(
          opening.contains(cursor()) && abs(cursor().midX - target.x) < 1
            && abs(cursor().midY - target.y) < 1 && outer.contentOffset == anchor,
          dx * dy == 0
            ? "the caret stopped inside the clipped band"
            : "the caret stayed outside the clip corner")
      }
      // Put the caret 50 points past both trailing edges. The keyboard covers
      // the nearest corner, so one axis must travel farther than 50 points.
      let start = cursor()
      list.contentOffset = CGPoint(
        x: list.contentOffset.x + start.maxX - opening.maxX - 50,
        y: list.contentOffset.y + start.maxY - opening.maxY - 50)
      let corner = CGRect(x: opening.maxX - 10, y: opening.maxY - 20, width: 200, height: 112)
      check(corner.contains(cursor()), "invalid keyboard corner")
      let right = list.bounds.maxX
      list.contentSize.width = right + 40
      let cornerOffset = list.contentOffset
      floatKeys(corner)
      check(
        list.contentOffset == cornerOffset && outer.contentOffset == anchor,
        "an unreachable corner moved the editor")
      list.contentSize.width = right + 51
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(
        abs(cursor().maxX - opening.maxX) < 1 && abs(cursor().maxY - corner.minY) < 1,
        "the caret missed the only reachable corner exit")
      list.contentSize.width = 900
      list.contentOffset = cornerOffset
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(
        abs(cursor().maxX - corner.minX) < 1 && abs(cursor().maxY - opening.maxY) < 1
          && outer.contentOffset == anchor,
        "the caret missed the shorter corner exit")
      checkGuideReports(panel)
      phone.isHidden = true
      phone.rootViewController = nil
    }
  }
#endif

#if VIEWPORT
  extension KeyboardResizeMain {
    static func checkSearchSelection(
      _ session: SessionView, _ nav: UINavigationController, _ binding: SearchEvents,
      _ search: SearchEditor
    ) {
      func replaceEditor(
        markedSource: Bool = false, markedDestination: Bool = false, focusedCaret: Int? = nil
      ) -> String? {
        let next = SearchEditor()
        session.addSubview(next)
        defer {
          next.removeFromSuperview()
          binding.editor = search
          session.views[binding.id] = search
          search.marked = nil
          search.editingNow = true
        }
        next.editingNow = false
        search.editingNow = true
        search.text = "🌲Alps"
        next.text = search.text
        // Both fields select two letters. Only an unmarked move may replace "ps" with "Al".
        for (field, offset) in [(search, 2), (next, 4)] {
          let start = field.position(from: field.beginningOfDocument, offset: offset)!
          let end = field.position(from: start, offset: 2)!
          field.selectedTextRange = field.textRange(from: start, to: end)
        }
        if markedSource { search.marked = search.selectedTextRange }
        if markedDestination { next.marked = next.selectedTextRange }
        preserveSidebarEdit(nav)
        search.editingNow = false
        binding.editor = next
        session.views[binding.id] = next
        if let focusedCaret {
          let caret = next.position(from: next.beginningOfDocument, offset: focusedCaret)!
          next.selectedTextRange = next.textRange(from: caret, to: caret)
          next.editingNow = true
        }
        finishQueuedWork()
        if focusedCaret != nil { check(next.attempts == 0, "focused replacement took focus twice") }
        check(next.editingNow && !search.editingNow, "replacement field lost the edit")
        return next.selectedTextRange.flatMap { next.text(in: $0) }
      }
      check(
        replaceEditor(markedSource: false, markedDestination: false) == "Al",
        "replacement field lost the selection")
      check(
        replaceEditor(markedSource: true, markedDestination: false) == "ps",
        "copied a selection from marked text")
      check(
        replaceEditor(markedSource: false, markedDestination: true) == "ps",
        "overwrote the new composition")
      check(replaceEditor(focusedCaret: 6) == "Al", "expanding search lost the selection")
      check(replaceEditor(focusedCaret: 3) == "", "expanding search replaced a new caret")
    }
  }
#endif
