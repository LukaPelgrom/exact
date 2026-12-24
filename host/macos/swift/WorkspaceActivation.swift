extension MacDataTable {
  func installActivation() {
    table.target = self
    table.doubleAction = #selector(activateRow)
  }

  @objc private func activateRow() {
    let index = table.clickedRow
    guard !applying, rows.indices.contains(index) else { return }
    let row = rows[index]
    host?.activateWorkspaceRow(row.id, generation: row.generation)
  }
}

extension MacWorkspace {
  func activateListRow(_ target: ExactSceneTarget) {
    guard !showingTable, let host, let snapshot = host.snapshot,
      let root = resolve(options.rows, in: host), let body = snapshot.children(root).last
    else { return }
    // Only the selection button is pressable directly inside a body cell.
    let row = snapshot.parent(snapshot.parent(target.node))
    guard snapshot.parent(row) == body else { return }
    host.activateWorkspaceRow(target.node, generation: target.generation)
  }
}

extension SessionView {
  func activateWorkspaceRow(_ id: UInt32, generation: UInt32) {
    flushPendingFocusOut()
    guard let session, let snapshot, snapshot.acceptsWorkspaceRow(id, generation: generation)
    else { return }
    let ready = prepareAppFieldPress(self) {
      self.session == session && self.snapshot === snapshot
        && snapshot.acceptsWorkspaceRow(id, generation: generation)
    }
    guard ready else { return }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: id, generation: generation)
    if postAppNativeEvent(session, target, SceneNativeEvent.doubletap.rawValue, "", snapshot) {
      take()
    }
  }
}
