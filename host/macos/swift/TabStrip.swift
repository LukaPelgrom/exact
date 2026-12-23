import AppKit

// AppKit manages segment identifiers only when the control owns its child
// lookup. Stop traversal at the hidden cell before AppKit flattens its children.
private final class MacTabCell: NSSegmentedCell {
  override func accessibilityChildren() -> [Any]? {
    isAccessibilityElement() ? super.accessibilityChildren() : []
  }
}

/// A plain, single-selection tab or radio row owns one focus stop. Its scene buttons
/// remain the action targets and take over again if the row changes shape.
final class MacTabStrip: NSSegmentedControl {
  private var buttons: [SceneControlView] = []
  private var selection = -1
  private var segments: [(tab: Bool, id: String)] = []

  var selectedNode: UInt32? {
    buttons.indices.contains(selection) ? buttons[selection].nodeId : nil
  }

  static func inGroup(_ view: NSView?) -> MacTabStrip? {
    (view as? SceneBoxView)?.subviews.first { $0 is MacTabStrip } as? MacTabStrip
  }

  static func sync(_ host: SessionView, _ snapshot: Snapshot, _ ids: [UInt32]) {
    var groups = Set<UInt32>()
    for id in ids {
      if macTabContainer(snapshot, id) || inGroup(host.views[id]) != nil {
        groups.insert(id)
      }
      if let parent = UInt32(exactly: snapshot.parent(id)), macTabContainer(snapshot, parent) {
        groups.insert(parent)
      }
    }
    for id in groups {
      guard let group = host.views[id] as? SceneBoxView else { continue }
      let existing = inGroup(group)
      let hidden = snapshot.isAccessibilityHidden(id)
      guard let row = tabs(in: group, host, snapshot, hidden) else {
        guard let existing else { continue }
        group.axHidden = hidden
        existing.restoreButtons(in: group)
        host.keyViewLoopDirty = true
        continue
      }
      let strip = existing ?? MacTabStrip(frame: .zero)
      if existing == nil {
        strip.cell = MacTabCell()
        strip.trackingMode = .selectOne
        strip.segmentStyle = .rounded
        strip.target = strip
        strip.action = #selector(choose)
        group.addSubview(strip)
      }
      group.axHidden = true
      let enabled = strip.isEnabled
      strip.configure(group, row.buttons, row.selection, hidden, radio: row.radio)
      if existing == nil || enabled != strip.isEnabled { host.keyViewLoopDirty = true }
    }
  }

  private func restoreButtons(in group: SceneBoxView) {
    let restored = buttons.filter { $0.superview === group }
    for button in restored { button.isHidden = false }
    if let window, window.firstResponder === self {
      let eligible = restored.filter { $0.acceptsFirstResponder && !$0.isHiddenOrHasHiddenAncestor }
      let target = eligible.first { $0.choiceSelected } ?? eligible.first
      window.makeFirstResponder(target)
    }
    removeFromSuperview()
  }

  private static func tabs(
    in group: SceneBoxView, _ host: SessionView, _ snapshot: Snapshot, _ hidden: Bool
  )
    -> (buttons: [SceneControlView], selection: Int, radio: Bool)?
  {
    let role = snapshot.role(group.nodeId)
    guard macTabContainer(role), !group.hasAuthoredPaint, !group.isPressable,
      !group.pointerEventsNone
    else { return nil }
    let radio = role == .radiogroup
    let itemRole: SceneRole = radio ? .radio : .tab
    let mask = radio ? macCheckedMask : macSelectedMask
    let children = snapshot.children(group.nodeId)
    guard children.count >= 2 else { return nil }
    var tabs: [SceneControlView] = []
    var selected: Int?
    for child in children {
      guard let button = host.views[child] as? SceneControlView, button.superview === group,
        button.isPressable, !button.hasAuthoredPaint, !button.pointerEventsNone,
        !button.listensKey, !button.listensHover, snapshot.role(child) == itemRole,
        button.axHidden == hidden,
        button.frame.width > 0, button.frame.height > 0,
        let node = snapshot.node(child), node.kind == SceneKind.button.rawValue,
        let authored: ExactSceneAuthored = snapshot.row(child, .authored)
      else { return nil }
      let labels = snapshot.children(child)
      guard labels.count == 1, let label = snapshot.node(labels[0]),
        label.kind == SceneKind.text.rawValue, label.width == 0,
        !button.axLabel.isEmpty, button.axLabel == snapshot.text(labels[0])
      else { return nil }
      if let previous = tabs.last?.frame {
        guard abs(previous.maxX - button.frame.minX) <= 1, previous.minY == button.frame.minY,
          previous.height == button.frame.height
        else { return nil }
      }
      if authored.state & mask != 0 {
        guard selected == nil else { return nil }
        selected = tabs.count
      }
      tabs.append(button)
    }
    return selected.map { (tabs, $0, radio) }
  }

  private func configure(
    _ group: SceneBoxView, _ tabs: [SceneControlView], _ selected: Int, _ hidden: Bool, radio: Bool
  ) {
    selection = selected
    if !buttons.elementsEqual(tabs, by: ===) {
      for old in buttons where old.superview === group { old.isHidden = false }
    }
    buttons = tabs
    if segmentCount != tabs.count { segmentCount = tabs.count }
    // AppKit exposes the cell as the group in the window's accessibility tree.
    if let cell, cell.isAccessibilityElement() == hidden {
      cell.setAccessibilityElement(!hidden)
    }
    cell?.setAccessibilityLabel(group.axLabel)
    cell?.setAccessibilityIdentifier(group.axIdentifier)
    setAccessibilityLabel(group.axLabel)
    setAccessibilityIdentifier(group.axIdentifier)
    let row = tabs.first!.frame.union(tabs.last!.frame)
    let width = min(row.width, max(0, group.bounds.maxX - row.minX))
    let scale = width / row.width
    for (i, button) in tabs.enumerated() {
      if label(forSegment: i) != button.axLabel { setLabel(button.axLabel, forSegment: i) }
      if toolTip(forSegment: i) != button.toolTip {
        setToolTip(button.toolTip, forSegment: i)
      }
      setEnabled(!button.isDisabled, forSegment: i)
      setWidth(button.frame.width * scale, forSegment: i)
    }
    isEnabled = !group.isDisabled && tabs.contains { !$0.isDisabled }
    if selectedSegment != selection { selectedSegment = selection }
    let height = min(row.height, intrinsicContentSize.height)
    var box = NSRect(x: row.minX, y: floor(row.midY - height / 2), width: width, height: height)
    #if canImport(AppKit, _version: 2700)
      if #available(macOS 27, *) {
        // AppKit can leave the selection highlight at its old width during a role change.
        NSAnimationContext.beginGrouping()
        NSAnimationContext.current.duration = 0
        defer { NSAnimationContext.endGrouping() }
        role = radio ? .valueSelection : .tabs
        if !radio {
          box = group.bounds
          // AppKit adds space outside the fixed widths, even in a narrower frame.
          let total = tabs.reduce(0) { $0 + $1.frame.width }
          layoutSubtreeIfNeeded()
          let spacing = (intrinsicContentSize.width - total * scale) / CGFloat(segmentCount)
          let fits = tabs.enumerated().allSatisfy { i, button in
            let w = button.frame.width * box.width / total - spacing
            guard let font, w > 0 else { return false }
            setWidth(w, forSegment: i)
            return (button.axLabel as NSString).size(withAttributes: [.font: font]).width <= w
          }
          layoutSubtreeIfNeeded()
          let size = intrinsicContentSize
          if !fits || size.width > box.width || size.height > box.height {
            role = .valueSelection
            for i in tabs.indices { setWidth(tabs[i].frame.width * scale, forSegment: i) }
          }
        }
        cell?.setAccessibilityRole(radio ? .radioGroup : .tabGroup)
      }
    #endif
    frame = box
    syncSegments(tabs: cell?.accessibilityRole() == .tabGroup)
    // AppKit clears the responder when its view is hidden or removed.
    if isEnabled, let window, let focused = window.firstResponder as? SceneControlView,
      tabs.contains(where: { $0 === focused })
    {
      window.makeFirstResponder(self)
    }
    for button in tabs where !button.isHidden { button.isHidden = true }
  }

  override var font: NSFont? {
    didSet {
      guard font != oldValue, let group = superview as? SceneBoxView,
        let host = group.enclosingSessionView(), let snapshot = host.snapshot
      else { return }
      Self.sync(host, snapshot, [group.nodeId])
    }
  }

  // AppKit keeps a segment's identifier by index even when the item changes.
  private func syncSegments(tabs: Bool) {
    let unchanged = segments.elementsEqual(buttons) {
      $0.tab == tabs && $0.id.utf8.elementsEqual($1.axIdentifier.utf8)
    }
    guard !unchanged,
      let items = cell?.accessibilityChildren() as? [NSAccessibilityProtocol],
      items.count == buttons.count
    else { return }
    for (item, button) in zip(items, buttons) {
      item.setAccessibilitySubrole(tabs ? .tabButtonSubrole : nil)
      item.setAccessibilityIdentifier(button.axIdentifier)
    }
    segments = buttons.map { (tabs, $0.axIdentifier) }
  }

  override var acceptsFirstResponder: Bool { isEnabled }

  override func keyDown(with event: NSEvent) {
    guard isEnabled, buttons.indices.contains(selection),
      event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty,
      event.keyCode == 123 || event.keyCode == 124
    else {
      super.keyDown(with: event)
      return
    }
    let step = event.keyCode == 123 ? -1 : 1
    var next = selection
    for _ in 1..<segmentCount {
      next = (next + step + segmentCount) % segmentCount
      if isEnabled(forSegment: next) {
        selectedSegment = next
        choose()
        return
      }
    }
  }

  @objc private func choose() {
    let index = selectedSegment
    if let group = superview as? SceneBoxView, let host = group.enclosingSessionView(),
      isEnabled, buttons.indices.contains(index), isEnabled(forSegment: index),
      buttons[index].superview === group
    {
      _ = host.performAccessiblePress(buttons[index].nodeId)
    }
    // The app can decline or defer a change. Only a published selection sticks.
    if selectedSegment != selection { selectedSegment = selection }
  }
}

// AppKit installs the glass cutout on flush. It erases even the selected label in a bitmap.
@MainActor func cacheMacDisplay(_ host: SessionView, _ view: NSView, _ bitmap: NSBitmapImageRep) {
  var cutouts: [CALayer] = []
  func visit(_ layer: CALayer) {
    if layer.compositingFilter as? String == "destOut" { cutouts.append(layer) }
    for child in layer.sublayers ?? [] where !child.isHidden { visit(child) }
  }
  for group in host.views.values {
    if let layer = MacTabStrip.inGroup(group)?.layer { visit(layer) }
  }
  for layer in cutouts { layer.isHidden = true }
  view.cacheDisplay(in: view.bounds, to: bitmap)
  for layer in cutouts { layer.isHidden = false }
}
