extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView else { fatalError("missing reorder window") }
    func require(_ check: Bool, _ message: String = "", line: Int = #line) {
      if !check { fatalError("reorder check at line \(line) \(message)") }
    }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String { find(name).flatMap { host.snapshot?.text($0) } ?? "" }
    func until(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        guard Date() < deadline else {
          fatalError(
            "\(label), saw \(text("reorder-status")), \(text("single-summary")) \(host.sessionError())"
          )
        }
        _ = RunLoop.main.run(mode: .default, before: deadline)
      }
    }
    func grip(_ item: String) -> NSView {
      host.views[find("single-grip-" + item)!]!
    }
    func actions(_ view: NSView) -> [NSAccessibilityCustomAction] {
      view.accessibilityCustomActions() ?? []
    }
    func center(_ view: NSView) -> NSPoint {
      view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
    }
    func send(_ type: NSEvent.EventType, _ point: NSPoint) {
      window.sendEvent(
        NSEvent.mouseEvent(
          with: type, location: point, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: type == .leftMouseUp ? 0 : 0.5)!)
    }
    func keyEvent(_ code: UInt16, _ characters: String, move: Bool, repeated: Bool) -> NSEvent {
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: move ? [.command, .option] : [],
        timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: window.windowNumber, context: nil, characters: characters,
        charactersIgnoringModifiers: characters, isARepeat: repeated, keyCode: code)!
    }
    func key(_ code: UInt16, _ characters: String, move: Bool = false, repeated: Bool = false) {
      window.sendEvent(keyEvent(code, characters, move: move, repeated: repeated))
    }

    until("Reorder tab") { find("tab-reorder") != nil }
    if !window.isKeyWindow { window.becomeKey() }
    require(host.performAccessiblePress(find("tab-reorder")!))
    until("first two rows") { find("single-grip-t2") != nil }
    window.layoutIfNeeded()
    require(text("reorder-status") == "Drops: 0 · none")
    let source = center(grip("t2"))
    let destination = center(grip("t1"))
    guard let list = host.views[find("single-list")!] as? SceneScrollView else {
      fatalError("missing native list")
    }
    let second = grip("t2")
    guard host.contentHit(at: source) === second else {
      fatalError(
        "missed t2 at \(source), grip \(second.visibleRect), hit \(String(describing: host.contentHit(at: source)))"
      )
    }
    let first = grip("t1")
    guard second.accessibilityLabel() == "Reorder t2",
      second.accessibilityRole() == (macCoreOffMain ? .handle : .button),
      actions(first).map(\.name) == ["Move down"],
      actions(second).map(\.name) == ["Move up", "Move down"],
      let moveUp = actions(second).first?.handler
    else { fatalError("incorrect grip actions or label") }
    require(actions(host.views[find("board-grip-c1")!]!).isEmpty)
    require(host.pointerInput.cursor(second) == (macCoreOffMain ? .openHand : .crosshair))
    require(window.makeFirstResponder(first))
    window.selectKeyView(following: first)
    require(window.firstResponder === second)
    let clip = list.contentView
    let start = clip.bounds.origin
    let frame = second.convert(second.bounds, to: clip)
    clip.scroll(to: NSPoint(x: start.x, y: frame.maxY + 1))
    require(window.firstResponder === second && actions(second).count == 2)
    require(!second.bounds.intersects(second.visibleRect), "the grip is still visible")
    func routeUp(repeated: Bool) -> Bool {
      host.pointerInput.route(host, keyEvent(126, "\u{f700}", move: true, repeated: repeated))
    }
    require(!routeUp(repeated: true), "offscreen grip consumed key repeat")
    require(!routeUp(repeated: false), "offscreen grip consumed Move up")
    require(!moveUp(), "offscreen grip accepted a saved action")
    clip.scroll(to: NSPoint(x: start.x, y: frame.midY))
    require(routeUp(repeated: true), "partially visible grip lost its shortcut")
    clip.scroll(to: start)
    func liftedRow(at point: NSPoint) -> CALayer? {
      let p = host.convert(point, from: nil)
      return host.layer?.sublayers?.first {
        $0.contents != nil && $0.frame.contains(p) && abs($0.frame.midY - p.y) < 1
      }
    }
    func effect(_ item: String) -> CABasicAnimation? {
      let handle: ExactSceneReorder = host.snapshot!.row(find("single-grip-" + item)!, .reorder)!
      let layer = host.views[handle.row_node]?.layer
      return layer?.animation(forKey: "exact.reorder") as? CABasicAnimation
    }
    func drag(_ line: Int = #line) {
      send(.leftMouseDown, source)
      send(.leftMouseDragged, destination)
      if liftedRow(at: destination) == nil {
        let frames = host.layer?.sublayers?.filter { $0.contents != nil }.map(\.frame) ?? []
        fatalError("no lift at \(destination) after drag at \(line), saw \(frames)")
      }
    }
    if !macCoreOffMain {
      let third = grip("t3")
      require(host.pointerInput.cursor(first) == .crosshair)
      drag()
      require(third.accessibilityPerformPress())
      until("switch to a grouped list") { third.isAccessibilitySelected() }
      require(actions(second).isEmpty && !moveUp() && liftedRow(at: destination) == nil)
      require(host.pointerInput.cursor(second) != .openHand, "the grouped list kept its grip")
      require(host.pointerInput.cursor(first) == .crosshair, "lost the authored cursor")
      require(second.accessibilityLabel() == "Reorder t2", "lost the authored label")
      require((second as? SceneBoxView)?.listensKey == false, "the grip kept its keyboard hook")
      send(.leftMouseUp, destination)
      require(third.accessibilityPerformPress())
      until("return to an ungrouped list") { actions(second).count == 2 }
      require(window.makeFirstResponder(second))
      drag()
      require(first.accessibilityPerformPress())
      until("disable t2 during a drag") { !second.isAccessibilityEnabled() }
      require(actions(second).isEmpty && liftedRow(at: destination) == nil)
      require(window.firstResponder !== second, "disabled grip kept keyboard focus")
      send(.leftMouseUp, destination)
      require(first.accessibilityPerformPress())
      until("enable t2") { second.isAccessibilityEnabled() }
      require(!second.isAccessibilitySelected() && window.makeFirstResponder(second))
      send(.leftMouseDown, source)
      send(.leftMouseUp, source)
      until("select t2 with a click") { second.isAccessibilitySelected() }
      require(!first.isAccessibilitySelected())
      require(text("board-summary").hasPrefix("down-up "), "the grip lost its pointer events")
    }
    // Follow each cancellation with a stale release. The next accepted drop fences them.
    drag()
    require(!moveUp())
    let hidden = effect("t2")
    until("neighbor displaced while the original is hidden") {
      effect("t2")?.keyPath == "opacity" && effect("t1")?.keyPath == "position.y"
        && effect("t1")?.isAdditive == true
    }
    require(hidden === effect("t2"), "unchanged opacity was installed again")
    key(53, "\u{1b}")
    send(.leftMouseUp, destination)
    require(effect("t2") == nil && effect("t1") == nil)
    if !macCoreOffMain {
      require(text("board-summary").hasPrefix("down-move-up "), "Escape left the button held")
    }
    drag()
    window.resignKey()
    window.becomeKey()
    send(.leftMouseUp, destination)
    drag()
    host.pointerInput.cancel()
    send(.leftMouseUp, destination)
    drag()
    list.isHidden = true
    send(.leftMouseUp, destination)
    list.isHidden = false
    require(liftedRow(at: destination) == nil && effect("t2") == nil)
    require(window.makeFirstResponder(second))
    send(.leftMouseDown, source)
    send(.leftMouseDragged, NSPoint(x: source.x + 22, y: source.y))
    send(.leftMouseUp, destination)
    send(.leftMouseDown, source)
    send(.leftMouseDragged, NSPoint(x: source.x, y: source.y + 5))
    send(.leftMouseUp, destination)
    drag()
    send(.leftMouseDragged, source)
    send(.leftMouseUp, source)
    let returning = liftedRow(at: source)
    send(.leftMouseDown, source)
    require(returning?.superlayer == nil, "the new press kept the previous lift")
    send(.leftMouseDragged, destination)
    send(.leftMouseUp, destination)
    send(.leftMouseUp, destination)
    until("move t2 before t1") {
      text("reorder-status") == "Drops: 1 · t2->t1"
        && text("single-summary").contains("t2, t1, t3, t4")
    }
    require(!moveUp(), "the first row accepted Move up")
    require(window.firstResponder === grip("t2"), "the moved row lost focus")
    if !macCoreOffMain {
      require(text("board-summary").hasPrefix("down-move-up "), "drop left the button held")
    }
    window.selectKeyView(following: grip("t2"))
    require(window.firstResponder === grip("t1"), "Tab did not follow the new order")
    require(window.makeFirstResponder(grip("t2")))
    let edge = list.contentView.convert(
      NSPoint(x: 24, y: list.contentView.bounds.maxY - 2), to: nil)
    let before = host.recycledViewCount
    let last = macCoreOffMain ? "t12" : "t32"
    send(.leftMouseDown, center(grip("t2")))
    send(.leftMouseDragged, edge)
    guard let lifted = liftedRow(at: edge), let image = lifted.contents else {
      fatalError("no lift at the edge")
    }
    let pixels = NSBitmapImageRep(cgImage: image as! CGImage)
    require(
      (pixels.colorAt(x: pixels.pixelsWide / 2, y: pixels.pixelsHigh / 2)?.alphaComponent ?? 0)
        > 0.8, "blank preview")
    until("autoscroll to last row") {
      let axis = list.mainAxis()
      return axis.maximum > 0 && axis.offset >= axis.maximum - 0.5
        && find("single-grip-" + last) != nil
    }
    if !macCoreOffMain {
      require(find("single-grip-t2") == nil)
      require(!moveUp(), "a recycled grip accepted the previous row's action")
      require(window.firstResponder !== second, "focus moved to an unrelated recycled row")
      if host.rowRecycleAllowed { require(host.recycledViewCount > before) }
    }
    send(.leftMouseUp, edge)
    until("append t2") {
      text("reorder-status") == "Drops: 2 · t2->end"
        && text("single-summary").contains("t1, t3, t4, t5")
        && find("single-grip-t2") != nil
    }
    until("lift removed") { lifted.superlayer == nil }
    let focus = grip("t2")
    require(actions(focus).map(\.name) == ["Move up"])
    if !macCoreOffMain {
      require(!moveUp() && focus.isAccessibilitySelected())
      require(!grip(last).isAccessibilitySelected())
    }
    require(focus.canBecomeKeyView && window.makeFirstResponder(focus))
    key(126, "\u{f700}", move: true, repeated: true)
    key(126, "\u{f700}", move: true)
    until("keyboard move") {
      text("reorder-status") == "Drops: 3 · t2->" + last
    }
    require(window.firstResponder === grip("t2"))
    guard let down = actions(grip("t2")).first(where: { $0.name == "Move down" })?.handler,
      down()
    else { fatalError("move down is unavailable") }
    until("accessible move") { text("reorder-status") == "Drops: 4 · t2->end" }
    require(!down())
    let top = list.contentView.convert(
      NSPoint(x: 24, y: list.contentView.bounds.minY + 2), to: nil)
    send(.leftMouseDown, center(grip("t2")))
    send(.leftMouseDragged, top)
    until("autoscroll back to the first row") {
      list.mainAxis().offset < 0.5 && find("single-grip-t1") != nil
    }
    send(.leftMouseUp, top)
    until("prepend the recycled row") {
      text("reorder-status") == "Drops: 5 · t2->t1"
        && text("single-summary").contains("t2, t1, t3, t4")
    }
    if !macCoreOffMain { require(grip("t2").isAccessibilitySelected()) }
    send(.leftMouseDown, center(grip("t2")))
    send(.leftMouseDragged, edge)
    until("scroll away before Escape") { list.mainAxis().offset >= list.mainAxis().maximum - 0.5 }
    key(53, "\u{1b}")
    send(.leftMouseUp, edge)
    until("cancel the offscreen drag") {
      !list.isLiveScrolling && liftedRow(at: edge) == nil
    }
    let tail = grip(last)
    require(window.makeFirstResponder(tail))
    key(125, "\u{f701}", move: true)
    key(126, "\u{f700}", move: true)
    let neighbor = macCoreOffMain ? "t11" : "t31"
    until("move the last row once") {
      text("reorder-status") == "Drops: 6 · " + last + "->" + neighbor
    }
    require(window.firstResponder === grip(last))
  }
}
