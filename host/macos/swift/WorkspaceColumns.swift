private final class MacTableHeading: NSTableHeaderCell {
  var actionNode: ExactSceneNode?
  var pressing: UInt32?
  var nodes = Set<UInt32>()

  override func draw(withFrame frame: NSRect, in controlView: NSView) {
    super.draw(withFrame: frame, in: controlView)
    let direction = accessibilitySortDirection()
    if direction != .unknown {
      drawSortIndicator(
        withFrame: frame, in: controlView, ascending: direction == .ascending, priority: 0)
    }
  }
}

@MainActor func macTableHeaderAction(_ host: SessionView, _ id: UInt32) -> Bool {
  (host.workspaceStorage as? MacWorkspace)?.table?.table.tableColumns.contains {
    ($0.headerCell as? MacTableHeading)?.pressing == id
  } == true
}

extension MacDataTable {
  func tableView(_ tableView: NSTableView, didClick column: NSTableColumn) {
    guard let cell = column.headerCell as? MacTableHeading, let action = cell.actionNode,
      let snapshot = host?.snapshot, !snapshot.hiddenByAuthor(action.node)
    else { return }
    let path = sequence(first: action.node) { UInt32(exactly: snapshot.parent($0)) }
    if path.contains(where: snapshot.displayNone) { return }
    cell.pressing = action.node
    defer { cell.pressing = nil }
    _ = host?.performAccessiblePress(action.node, queuedGeneration: action.generation)
  }

  func page(_ root: UInt32, _ snapshot: Snapshot, _ changed: Set<UInt32>?) -> UInt32? {
    let groups = snapshot.children(root)
    guard groups.count == 2, let row = snapshot.firstChild(groups[0]) else { return nil }
    for (key, id) in zip(macTableIDs, snapshot.children(row)) {
      guard let cell = table.tableColumn(withIdentifier: .init(key))?.headerCell as? MacTableHeading
      else { continue }
      if let changed, cell.nodes.contains(id), cell.nodes.isDisjoint(with: changed) { continue }
      let contents = snapshot.subtree([id])
      cell.nodes = Set(contents)
      cell.actionNode = snapshot.children(id).compactMap { snapshot.node($0) }.first {
        $0.flags & SceneFlag.pressable != 0
      }
      let bits = (snapshot.row(id, .authored) as ExactSceneAuthored?)?.state ?? 0
      let direction: NSAccessibilitySortDirection =
        bits & macAscending != 0 ? .ascending : bits & macDescending != 0 ? .descending : .unknown
      let label = contents.map(snapshot.text).filter { !$0.isEmpty }.joined(separator: " ")
      if cell.stringValue != label || cell.accessibilitySortDirection() != direction {
        cell.stringValue = label
        cell.setAccessibilitySortDirection(direction)
        table.headerView?.needsDisplay = true
      }
    }
    return groups[1]
  }

  private func content(_ id: UInt32, _ generation: UInt32, _ snapshot: Snapshot) -> Row {
    work.rowReads += 1
    let owner = UInt32(exactly: snapshot.parent(snapshot.parent(id)))
    let cells = (owner.map(snapshot.children) ?? []).map {
      snapshot.subtree([$0]).map(snapshot.text).filter { !$0.isEmpty }.joined(separator: " ")
    }
    return Row(
      id: id, generation: generation, owner: owner, cells: cells, selected: isSelected(id, snapshot)
    )
  }

  struct Row: Equatable {
    let id, generation: UInt32
    let owner: UInt32?
    let cells: [String]
    var selected: Bool

    subscript(key: String?) -> String? {
      guard let key, let i = macTableIDs.firstIndex(where: { $0.utf8.elementsEqual(key.utf8) }),
        cells.indices.contains(i)
      else { return nil }
      return cells[i]
    }
  }
}

private func macTableScroll(_ root: UInt32, _ snapshot: Snapshot) -> UInt32? {
  UInt32(exactly: snapshot.parent(root))
}
