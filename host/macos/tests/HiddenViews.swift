@MainActor
private func checkDisplayNoneOwnership() {
  let host = SessionView(frame: .zero)
  host.session = Unmanaged.passUnretained(host).toOpaque()
  host.snapshot = Snapshot()
  host.snapshot!.shadows = [3]
  var number: UInt64 = 0
  func update(_ state: UInt32) {
    host.snapshot?.authored = [
      1: ExactSceneAuthored(state: state), 2: ExactSceneAuthored(state: state),
    ]
    try! host.apply(
      makeRevision(&number, whole: number == 0, roots: [1, 2, 3]) { rev, add in
        add(1, .text, 0, 0, 0, 50, 20, [])
        add(2, .text, 0, 0, 20, 50, 20, [])
        add(3, .box, SceneFlag.nativeHover, 0, 0, 240, 120, [])
        rev.dialogs = [ExactSceneDialog(node: 3, commanded: 1)]
      })
    precondition(host.views[3]!.isHidden)
    precondition(appOuterShadowCarriers(host, 3).isEmpty, "closed dialog forced a shadow pass")
  }
  update(0)
  let first = host.views[1]!
  let second = host.views[2]!
  second.isHidden = true
  update(macDisplayNoneMask)
  update(macDisplayNoneMask)
  precondition(first.isHidden && second.isHidden)
  for scale: Float in [0, 1] {
    try! host.apply(
      makeRevision(&number, whole: false, roots: [1, 2, 3]) { rev, _ in
        rev.transforms = [1, 2, 3].map { ExactSceneTransform(node: $0, scale: scale) }
        rev.raising = [1, 2, 3]
      })
    precondition(first.isHidden && second.isHidden && host.views[3]!.isHidden, "scale \(scale)")
  }
  update(0)
  precondition(!first.isHidden && second.isHidden)
}

@MainActor
private func checkRouteVisibility() {
  let host = SessionView(frame: CGRect(x: 0, y: 0, width: 240, height: 120))
  host.session = Unmanaged.passUnretained(host).toOpaque()
  host.snapshot = Snapshot()
  host.snapshot!.shadows = [1, 2]
  var number: UInt64 = 0
  func update(
    _ order: [UInt32], display: UInt32? = nil, scale: Float? = nil, withholdBack: Bool = false
  ) {
    let whole = number == 0
    let revision = makeRevision(&number, whole: whole, roots: [1, 2]) { rev, add in
      rev.entries = order.map { ExactSceneEntry(node: $0, back_withheld: withholdBack ? 1 : 0) }
      if let display {
        host.snapshot!.authored[1] = ExactSceneAuthored(state: display)
        rev.presented.append(1)
      }
      if let scale {
        rev.transforms = [ExactSceneTransform(node: 1, scale: scale)]
        rev.raising = [1]
      }
      if whole {
        add(1, .box, 0, 0, 0, 240, 120, [])
        add(2, .box, 0, 0, 0, 240, 120, [])
      }
    }
    try! host.apply(revision)
  }
  func check(_ visible: UInt32?) {
    for id: UInt32 in [1, 2] {
      let view = host.views[id]!
      let mounted = appOuterShadowCarriers(host, id).filter { $0.superview === host }
      precondition(view.isHidden == (id != visible), "revision \(number), root \(id)")
      precondition(
        mounted.count == (id == visible ? 1 : 0), "shadow at revision \(number), root \(id)")
    }
  }
  update([2, 1], display: macDisplayNoneMask, withholdBack: true)
  check(nil)
  precondition(!host.routeRoots.backAllowed, "Back withheld by the route")
  update([], display: 0)
  check(1)
  precondition(!host.routeRoots.backAllowed, "Display change must preserve Back policy")
  update([1, 2])
  check(2)
  precondition(host.routeRoots.backAllowed, "Replacement route allows Back")
  update([], display: macDisplayNoneMask)
  check(2)
  update([2, 1])
  check(nil)
  update([], display: 0)
  check(1)
  update([], scale: 0)
  check(nil)
  update([], display: macDisplayNoneMask, scale: 1)
  check(nil)
  update([], display: 0)
  check(1)
}

@MainActor
private func checkHiddenContainer() {
  let host = SessionView(frame: .zero)
  host.session = Unmanaged.passUnretained(host).toOpaque()
  host.snapshot = Snapshot()
  var number: UInt64 = 0
  func update(_ hidden: Bool) {
    let whole = number == 0
    host.snapshot!.authored[1] = hidden ? ExactSceneAuthored(state: macDisplayNoneMask) : nil
    try! host.apply(
      makeRevision(&number, whole: whole, roots: [1]) { rev, add in
        rev.presented = [1]
        if whole {
          rev.header.tables = 1 << SceneTable.node.rawValue
          add(1, .box, 0, 0, 0, 0, 0, [2])
          add(2, .text, 0, 0, 0, 50, 20, [])
        } else if let row = host.snapshot!.authored[1] {
          // A side row can arrive without a table mask or any node changes.
          rev.roles = [row]
        }
      })
  }
  update(false)
  let label = host.views[2]!
  precondition(label.superview === host)
  update(true)
  precondition(label.isHiddenOrHasHiddenAncestor, "display none on a layout-only parent")
  update(false)
  precondition(label.superview === host && !label.isHiddenOrHasHiddenAncestor)
  precondition(host.hiddenByScene.isEmpty)
}

@MainActor
private func checkInheritedState(_ host: SessionView, _ revNum: inout UInt64) {
  try! host.apply(
    makeRevision(&revNum, whole: true, roots: [1]) { _, add in
      add(1, .box, SceneFlag.authoredInert, 0, 0, 240, 100, [2])
      add(2, .box, 0, 0, 0, 240, 100, [3])
      add(3, .scroll, SceneFlag.scrolls, 0, 0, 240, 100, [4, 5, 6])
      add(4, .text, 0, 0, 0, 40, 20, [])
      add(5, .pressable, SceneFlag.pressable, 0, 30, 80, 30, [])
      add(6, .pressable, SceneFlag.pressable | SceneFlag.disabled, 0, 30, 80, 30, [])
    })
  let scroller = host.views[3] as! SceneScrollView
  let label = host.views[4] as! SceneTextView
  let action = host.views[5] as! SceneBoxView
  let top = host.views[6] as! SceneControlView
  let point = top.convert(NSPoint(x: 40, y: 15), to: scroller.superview)
  precondition(scroller.hitTest(point) !== top)
  precondition(host.views[2] == nil && !top.mouseDownCanMoveWindow)
  for (blocked, reader) in [(false, false), (true, false), (false, false), (true, true)] {
    if reader { label.addSubview(NSView()) }
    try! host.apply(
      makeRevision(&revNum, whole: false, roots: [1]) { _, add in
        add(1, .box, blocked ? SceneFlag.authoredInert : 0, 0, 0, 240, 100, [2])
      })
    precondition(
      scroller.isAccessibilityElement() != blocked && label.axHidden == blocked,
      "scroll or text visibility did not follow inertness")
    precondition(
      action.isDisabled == blocked && action.isAccessibilityEnabled() != blocked,
      "button enablement did not follow inertness")
    precondition(!top.acceptsFirstResponder && !top.isAccessibilityEnabled())
    let hit = scroller.hitTest(point)
    precondition((hit === top) != blocked && hit !== action, "click passed a disabled button")
    if !blocked {
      top.pointerEventsNone = true
      precondition(scroller.hitTest(point) === action, "pointer opt-out blocked the lower button")
      top.pointerEventsNone = false
    }
    let placements = reader ? 1 : 0
    precondition(
      label.configurations == 1 + placements && host.lastApplyPlacementCount == placements,
      "inherited state caused \(host.lastApplyPlacementCount) placements")
  }
}

func macTabContainer(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  macTabContainer(snapshot.role(id))
}

func macTabContainer(_ role: SceneRole) -> Bool { role == .tablist || role == .radiogroup }

@MainActor func syncMacTabs(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32]) {
  MacTabStrip.sync(host, snapshot, ids)
}

@MainActor
func checkInertTabs(_ host: SessionView, _ number: inout UInt64) {
  let snapshot = host.snapshot!
  snapshot.roles = [2: .tablist, 3: .tab, 4: .tab]
  snapshot.authored = [3: ExactSceneAuthored(state: macSelectedMask), 4: ExactSceneAuthored()]
  snapshot.texts = [5: "Day", 6: "Week"]
  try! host.apply(
    makeRevision(&number, whole: true, roots: [1]) { _, add in
      add(1, .box, 0, 0, 0, 200, 32, [2])
      add(2, .box, 0, 0, 0, 200, 32, [3, 4])
      add(3, .button, SceneFlag.pressable, 0, 0, 100, 32, [5])
      add(4, .button, SceneFlag.pressable, 100, 0, 100, 32, [6])
      add(5, .text, 0, 0, 0, 0, 0, [])
      add(6, .text, 0, 0, 0, 0, 0, [])
    })
  let group = host.views[2]!
  let strip = MacTabStrip.inGroup(group)!
  for inert in [true, false] {
    try! host.apply(
      makeRevision(&number, whole: false, roots: [1]) { _, add in
        add(1, .box, inert ? SceneFlag.authoredInert : 0, 0, 0, 200, 32, [2])
      })
    precondition(MacTabStrip.inGroup(group) === strip, "inertness replaced the tab strip")
    precondition(strip.isEnabled != inert && strip.selectedSegment == 0)
    let hit = group.hitTest(NSPoint(x: 50, y: 16))
    precondition(inert ? hit == nil : hit === strip, "tab strip hit did not follow inertness")
  }
  #if canImport(AppKit, _version: 2700)
    if #available(macOS 27, *) {
      let window = host.window!
      precondition(window.makeFirstResponder(strip))
      for turn in 0...10 {
        let radio = turn % 2 == 1
        snapshot.roles =
          radio ? [2: .radiogroup, 3: .radio, 4: .radio] : [2: .tablist, 3: .tab, 4: .tab]
        for selected in 0...1 {
          snapshot.authored = [3: ExactSceneAuthored(), 4: ExactSceneAuthored()]
          snapshot.authored[UInt32(3 + selected)]!.state = radio ? macCheckedMask : macSelectedMask
          for width: CGFloat in [200, 70, 200] {
            group.frame.size.width = width
            syncMacTabs(host, snapshot, [2])
            window.layoutIfNeeded()
            let tabs = !radio && width == 200
            precondition(MacTabStrip.inGroup(group) === strip && window.firstResponder === strip)
            precondition(
              strip.selectedSegment == selected && strip.role == (tabs ? .tabs : .valueSelection))
            let cell = strip.cell!
            let items = cell.accessibilityChildren() as! [NSAccessibilityProtocol]
            precondition(cell.accessibilityRole() == (radio ? .radioGroup : .tabGroup))
            precondition(
              items.count == 2
                && items.allSatisfy {
                  $0.accessibilitySubrole()?.rawValue == (radio ? "AXSegment" : "AXTabButton")
                })
            precondition(
              items.map { ($0.accessibilityValue() as! NSNumber).intValue } == [
                1 - selected, selected,
              ])
          }
        }
      }
      for title in ["Previous calendar week", "Week"] {
        snapshot.texts[6] = title
        host.views[4]!.setAccessibilityLabel(title)
        syncMacTabs(host, snapshot, [4])
        window.layoutIfNeeded()
        precondition(strip.role == (title == "Week" ? .tabs : .valueSelection))
        precondition(strip.selectedSegment == 1 && window.firstResponder === strip)
      }
      checkNarrowTabs(host, &number)
    }
  #endif
}

#if canImport(AppKit, _version: 2700)
  @available(macOS 27, *)
  @MainActor private func checkNarrowTabs(_ host: SessionView, _ number: inout UInt64) {
    let snapshot = host.snapshot!
    let weekdays = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    let rows: [([String], [Float], Int)] = [
      (["Today", "This week", "All"], [68, 95, 17], 2),
      (["Day", "List", "Grid", "All"], Array(repeating: 26, count: 4), 2),
      (weekdays, Array(repeating: 27, count: 7), 1),
      (["M", "T", "W", "T", "F", "S", "S"], Array(repeating: 5, count: 7), 1),
    ]
    let groups = rows.indices.map { UInt32(100 + 20 * $0) }
    try! host.apply(
      makeRevision(&number, whole: true, roots: groups) { _, add in
        for (index, group) in groups.enumerated() {
          let (labels, widths, selected) = rows[index]
          let ids = labels.indices.map { group + UInt32(1 + $0) }
          snapshot.roles[group] = .tablist
          add(group, .box, 0, 0, Float(index * 44), widths.reduce(0, +), 44, ids)
          var x: Float = 0
          for (i, id) in ids.enumerated() {
            snapshot.roles[id] = .tab
            snapshot.authored[id] = ExactSceneAuthored(state: i == selected ? macSelectedMask : 0)
            snapshot.texts[id + 10] = labels[i]
            add(id, .button, SceneFlag.pressable, x, 0, widths[i], 44, [id + 10])
            add(id + 10, .text, 0, 0, 0, 0, 0, [])
            x += widths[i]
          }
        }
      })
    for (group, row) in zip(groups, rows) {
      let (labels, widths, selected) = row
      let mounted = MacTabStrip.inGroup(host.views[group])!
      let rounded = NSSegmentedControl(frame: mounted.frame.offsetBy(dx: 220, dy: 0))
      rounded.cell = NSSegmentedCell()
      rounded.trackingMode = .selectOne
      rounded.segmentStyle = .rounded
      rounded.segmentCount = labels.count
      for i in labels.indices {
        rounded.setLabel(labels[i], forSegment: i)
        rounded.setWidth(CGFloat(widths[i]), forSegment: i)
      }
      rounded.selectedSegment = selected
      host.addSubview(rounded)
      defer { rounded.removeFromSuperview() }
      host.window!.layoutIfNeeded()
      precondition(mounted.role == .valueSelection && mounted.font == rounded.font, "\(labels)")
      for i in widths.indices {
        precondition(mounted.width(forSegment: i) == CGFloat(widths[i]), "segment width changed")
      }
      precondition(mounted.frame.width == CGFloat(widths.reduce(0, +)))
      precondition(
        mounted.intrinsicContentSize == rounded.intrinsicContentSize, "rounded size changed")
      precondition(
        mounted.frame == mounted.superview!.bounds && mounted.selectedSegment == selected)
      let pixels = captureRGBA(mounted)
      precondition(
        pixels.contains { $0 != 0 } && pixels == captureRGBA(rounded),
        "rounded pixels changed for \(labels)")
    }
  }
#endif
