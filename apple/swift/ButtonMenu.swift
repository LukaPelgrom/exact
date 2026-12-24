import UIKit

func menuTarget(_ scene: Snapshot?, _ id: UInt32) -> UInt32? {
  // Ordinary panels use the same toggle command.
  guard let scene, let binding: ExactSceneInvocation = scene.row(id, .invocation),
    binding.command == 6, scene.role(binding.target) == .menu
  else { return nil }
  return binding.target
}

@MainActor
func bindButtonMenu(_ host: SessionView, _ view: UIView, _ node: ExactSceneNode?) {
  guard let button = view as? SceneButton else { return }
  guard let node, menuTarget(host.snapshot, node.node) != nil else {
    if button.showsMenuAsPrimaryAction {
      button.showsMenuAsPrimaryAction = false
      button.menu = nil
    }
    return
  }
  if button.showsMenuAsPrimaryAction { return }
  let deferred = UIDeferredMenuElement.uncached { [weak host, weak button] complete in
    complete(buttonMenuElements(host, button))
  }
  button.menu = UIMenu(children: [deferred])
  button.showsMenuAsPrimaryAction = true
}

// Resolve the current node on opening because the view can be recycled.
@MainActor
func buttonMenuElements(_ host: SessionView?, _ button: SceneButton?) -> [UIMenuElement] {
  guard let host, let button, let id = UInt32(exactly: button.tag), host.views[id] === button,
    let snapshot = host.snapshot, let opener = snapshot.node(id),
    let target = menuTarget(snapshot, id), let menu = snapshot.node(target)
  else { return [] }
  let opening = snapshot.header
  return menuElements(host, snapshot, menu, allowsGroup: false) { [weak host, weak button] live in
    guard let host, let button, button.isEnabled, host.views[id] === button,
      live.header.session == opening.session, live.header.generation == opening.generation
    else { return false }
    return live.acceptsTarget(id, generation: opener.generation) && menuTarget(live, id) == target
  }
}

@MainActor
private func menuItemLabels(_ snapshot: Snapshot, _ child: UInt32) -> (String, String?, String) {
  let explicit: ExactSceneLabel? = snapshot.row(child, .label)
  let name =
    explicit == nil ? "" : snapshot.name(child).trimmingCharacters(in: .whitespacesAndNewlines)
  var first: String?
  for id in snapshot.children(child) {
    guard let node = snapshot.node(id), node.kind == SceneKind.text.rawValue,
      ((snapshot.row(id, .authored) as ExactSceneAuthored?)?.state ?? 0) & SceneState.displayNone
        == 0
    else { continue }
    let value = snapshot.text(id).trimmingCharacters(in: .whitespacesAndNewlines)
    if value.isEmpty { continue }
    if let first { return (first, value, name) }
    first = value
  }
  return (first ?? name, nil, name)
}

typealias MenuSelection =
  @MainActor (SessionView, @escaping @MainActor (SessionView) -> Void) -> Void

@MainActor
func menuElements(
  _ host: SessionView, _ snapshot: Snapshot, _ menu: ExactSceneNode,
  allowsGroup: Bool = true, pop: MenuSelection? = nil,
  valid: @escaping @MainActor (Snapshot) -> Bool
) -> [UIMenuElement] {
  var sections: [[UIMenuElement]] = [[]]
  for child in snapshot.children(menu.node) {
    func menuState(_ scene: Snapshot) -> UInt32 {
      let role: ExactSceneAuthored? = scene.row(child, .authored)
      return (role?.state ?? 0) & (SceneState.displayNone | SceneState.checked)
    }
    let state = menuState(snapshot)
    if state & SceneState.displayNone != 0 { continue }
    if snapshot.role(child) == .separator {
      if !sections[sections.count - 1].isEmpty { sections.append([]) }
      continue
    }
    guard let row = snapshot.node(child),
      let part: ExactSceneDialogPart = snapshot.row(child, .dialogpart),
      part.owner == menu.node, part.part == 4
    else { continue }
    let enabled =
      row.flags & SceneFlag.disabled == 0 && (row.flags | menu.flags) & SceneFlag.authoredInert == 0
      && (pop != nil || snapshot.acceptsTarget(child, generation: row.generation))
    let (title, subtitle, name) = menuItemLabels(snapshot, child)
    let (symbol, image) = menuSymbol(host, snapshot, child, render: true)
    let current: @MainActor (Snapshot) -> Bool = { [weak host] live in
      guard let host, let owner: ExactSceneDialogPart = live.row(child, .dialogpart),
        owner.owner == menu.node, owner.part == 4, owner.style == part.style,
        live.node(menu.node)?.generation == menu.generation,
        live.parent(child) == Int64(menu.node),
        live.acceptsTarget(child, generation: row.generation),
        let node = live.node(child), node.flags & SceneFlag.disabled == 0
      else { return false }
      return menuState(live) == state
        && menuItemLabels(live, child) == (title, subtitle, name)
        && menuSymbol(host, live, child, render: false).key == symbol
    }
    if let binding: ExactSceneInvocation = snapshot.row(child, .invocation) {
      guard allowsGroup, binding.command == 6, let inner = snapshot.node(binding.target)
      else { continue }
      // A link nests its group. A bar can own sibling popovers in the same visit.
      let owner = snapshot.parent(menu.node)
      let groupOwner = snapshot.parent(inner.node)
      guard groupOwner == Int64(menu.node) || (owner >= 0 && groupOwner == owner)
      else { continue }
      let items =
        enabled
        ? menuElements(host, snapshot, inner, allowsGroup: false, pop: pop) { live in
          valid(live) && current(live) && live.parent(menu.node) == owner
            && live.parent(inner.node) == groupOwner && menuTarget(live, child) == inner.node
        } : []
      sections[sections.count - 1].append(
        UIMenu(title: name.isEmpty ? title : name, image: image, children: items))
      continue
    }
    var attributes: UIMenuElement.Attributes = enabled ? [] : .disabled
    if part.style == 2 { attributes.insert(.destructive) }
    let checked = state & SceneState.checked != 0
    @MainActor func deliver(_ host: SessionView) {
      guard let live = host.snapshot, valid(live), current(live),
        live.row(child, .invocation) as ExactSceneInvocation? == nil,
        let target = live.nativeTarget(child)
      else { return }
      host.nativeInput(target, .activate)
    }
    let action = UIAction(
      title: title, subtitle: subtitle, image: image, attributes: attributes,
      state: checked ? .on : .off
    ) {
      [weak host] _ in
      guard enabled, let host else { return }
      if let pop { return pop(host, deliver) }
      deliver(host)
    }
    if !name.isEmpty { action.accessibilityLabel = name }
    sections[sections.count - 1].append(action)
  }
  let nonEmpty = sections.filter { !$0.isEmpty }
  if nonEmpty.count <= 1 { return nonEmpty.first ?? [] }
  return nonEmpty.map { UIMenu(title: "", options: .displayInline, children: $0) }
}
