func macEditorArrow(_ chord: MacKeyChord) -> Bool {
  let arrows = NSUpArrowFunctionKey...NSRightArrowFunctionKey
  return chord.modifiers.subtracting(.shift) == .command && chord.key.utf16.count == 1
    && chord.key.utf16.first.map { arrows.contains(Int($0)) } == true
}

func macBarShortcut(_ snapshot: Snapshot, _ node: ExactSceneNode) -> Bool {
  let shortcut: ExactSceneShortcut? = snapshot.row(node.node, .shortcut)
  return shortcut != nil && isAppToolbarChromeNode(snapshot, node.node)
    && snapshot.acceptsTarget(node.node, generation: node.generation)
}
