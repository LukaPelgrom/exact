extension MacDataTable {
  func tableView(
    _ tableView: NSTableView, typeSelectStringFor column: NSTableColumn?, row index: Int
  )
    -> String?
  {
    guard rows.indices.contains(index), let snapshot = host?.snapshot else { return nil }
    let row = rows[index]
    guard snapshot.acceptsWorkspaceRow(row.id, generation: row.generation) else { return nil }
    // A reading can change without a cell patch.
    let reading = snapshot.sideText(row.id, .keyboardhints)
    return reading.isEmpty ? row[column?.identifier.rawValue] : reading
  }
}
