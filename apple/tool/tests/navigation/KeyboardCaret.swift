#if SCROLL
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
      let prior = root.fakeKeyboard.overrideFrame
      let floated = CGRect(x: 40, y: 310, width: 290, height: 220)
      root.fakeKeyboard.overrideFrame = floated
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: floated)
      check(
        KeyboardHost.keyboardGuide(in: sheet)?.0 == 3 && openKeyboardMinY(in: root) == nil,
        "a settled floating guide inherited the old docked height")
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
      final class ActiveNote: UITextView {
        var selecting = false
        override var isTracking: Bool { selecting || super.isTracking }
        override var isFirstResponder: Bool { true }
      }
      final class NoteList: UIScrollView {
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
      list.contentInset = UIEdgeInsets(top: 78, left: 0, bottom: 336, right: 0)
      check(!caretVisible(), "the new inset must cover the caret")
      KeyboardHost.revealCaret(in: list, owner: body, previous: nil, clearance: 336)
      check(caretVisible(), "docked keyboard left the insertion point covered")
      let visible = list.bounds.inset(by: list.adjustedContentInset)
      check(visible.contains(note.frame), "a short editor must fit above the keyboard")
      list.contentOffset = .zero
      list.contentInset.bottom = 662
      KeyboardHost.revealCaret(in: list, owner: body, previous: 336, clearance: 662)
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
      KeyboardHost.revealCaret(in: list, owner: body, previous: 336, clearance: 662)
      check(unchanged(), "a keyboard resize interrupted the parent's drag")
      page.simulatedDrag = false
      body.scrollInsets.applied[8] = nil
      list.simulatedDeceleration = true
      KeyboardHost.revealInsertionPoint(note, in: body)
      check(unchanged(), "a selection moved the page during inner deceleration")
      KeyboardHost.revealCaret(in: page, owner: body, previous: nil, clearance: 662)
      check(unchanged(), "a keyboard resize interrupted inner deceleration")
      list.simulatedDeceleration = false
      KeyboardHost.revealCaret(in: page, owner: body, previous: nil, clearance: 662)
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
      KeyboardHost.revealCaret(in: list, owner: body, previous: 662, clearance: 662)
      check(list.contentOffset == .zero, "unchanged keyboard reclaimed a manual scroll")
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
      list.contentOffset = .zero
      revealResizedEditor(list, in: body)
      check(
        caretVisible() && list.contentInset == .zero,
        "a shorter port must reveal the caret without a second inset")
      // An undocked keyboard can move over a stationary caret. Only the
      // enclosing list should move, even without a settled-height listener.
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
      for (dx, dy): (CGFloat, CGFloat) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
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
          "the caret stopped inside the clipped band")
      }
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
