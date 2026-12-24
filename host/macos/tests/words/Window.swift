// NSTableView ignores row clicks while the offscreen window is inactive.
class WordsWindow: NSWindow {
  override var isKeyWindow: Bool { true }
}

private struct Page: Equatable {
  var headings: [String]
  var ids: [Data]
  var rows: [[String]]
  var selected: Int
  var word, detail: String?
  var actions: String
  var directions: [NSAccessibilitySortDirection]
  var arrows: [Data]
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    guard let window, let host = sessionView, let workspace = host.workspaceStorage as? MacWorkspace
    else { fatalError("Missing workspace") }
    func settle() {
      let deadline = Date().addingTimeInterval(15)
      while (!macDraftReady(host) || host.testIds.isEmpty) && Date() < deadline {
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
      }
      precondition(macDraftReady(host))
      window.layoutIfNeeded()
    }
    settle()
    let menus = NSApp.mainMenu!.items.compactMap(\.submenu)
    precondition(menus.map(\.title) == ["", "ファイル", "編集", "表示", "ウインドウ"])
    precondition(menus[1].items.map(\.title).starts(with: ["開く…", "選択部分から新規書類", "保存", "別名で保存…"]))
    precondition(menus[3].items.map(\.title).starts(with: ["表で表示", "エディタに移動", "パネルの幅をリセット"]))
    if !workspace.showingTable { workspace.toggleTable() }
    settle()
    let table = window.firstResponder as! NSTableView
    let header = table.headerView!
    let columns = table.tableColumns
    let headings = ["Word", "Meaning", "Times Read", "Last Read"]
    // The first two IDs are canonically equivalent but have distinct UTF-8 bytes.
    let ids = ["caf\u{e9}", "cafe\u{301}", "reads", "last"].map { Data($0.utf8) }
    let today = ["今日", "today", "20", "Monday"]
    let rook = ["rook", "a bird", "2", "Today"]
    let fern = ["fern", "a plant", "10", "Yesterday"]
    var report: [String] = []
    func click(_ view: NSView, _ rect: NSRect, count: Int = 1) {
      let point = view.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
      func mouse(_ type: NSEvent.EventType) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: point, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 0, clickCount: count, pressure: 1)!
      }
      if let button = view as? SceneControlView {
        button.mouseDown(with: mouse(.leftMouseDown))
        button.mouseUp(with: mouse(.leftMouseUp))
      } else {
        NSApp.postEvent(mouse(.leftMouseUp), atStart: true)
        view.mouseDown(with: mouse(.leftMouseDown))
      }
      settle()
    }
    func click(_ index: Int) {
      click(header, header.headerRect(ofColumn: index))
    }
    // Compare the rendered header with AppKit drawing the requested arrow independently.
    func draw(_ cell: NSTableHeaderCell, adding direction: NSAccessibilitySortDirection = .unknown)
      -> Data
    {
      let frame = NSRect(x: 0, y: 0, width: 150, height: 26)
      let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 150, pixelsHigh: 26, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 600, bitsPerPixel: 32)!
      NSGraphicsContext.saveGraphicsState()
      defer { NSGraphicsContext.restoreGraphicsState() }
      NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
      // Keep the sort indicator visible in both window appearances.
      NSColor.gray.setFill()
      frame.fill()
      cell.draw(withFrame: frame, in: header)
      if direction != .unknown {
        cell.drawSortIndicator(
          withFrame: frame, in: header, ascending: direction == .ascending, priority: 0)
      }
      return Data(bytes: bitmap.bitmapData!, count: bitmap.bytesPerRow * bitmap.pixelsHigh)
    }
    func reference(_ column: NSTableColumn, _ direction: NSAccessibilitySortDirection) -> Data {
      let cell = column.headerCell
      let original = cell.accessibilitySortDirection()
      defer { cell.setAccessibilitySortDirection(original) }
      cell.setAccessibilitySortDirection(.unknown)
      return draw(cell, adding: direction)
    }
    func check(_ index: Int, _ sorts: Int, _ sorted: Int? = nil, _ ascending: Bool = true) {
      let directions: [NSAccessibilitySortDirection] = headings.indices.map {
        $0 == sorted ? (ascending ? .ascending : .descending) : .unknown
      }
      let actual = Page(
        headings: columns.map { $0.headerCell.stringValue },
        ids: columns.map { Data($0.identifier.rawValue.utf8) },
        rows: (0..<table.numberOfRows).map { row in
          columns.map {
            table.dataSource!.tableView!(table, objectValueFor: $0, row: row) as! String
          }
        },
        selected: table.selectedRow, word: workspace.text("word"),
        detail: workspace.text("meaning"),
        actions: host.snapshot!.text(host.testIds.first { $0.value == "counts" }!.key),
        directions: columns.map { $0.headerCell.accessibilitySortDirection() },
        arrows: columns.map { draw($0.headerCell) })
      let expected = Page(
        headings: headings, ids: ids,
        rows: [[rook, fern, today], [fern, rook, today], [today, fern, rook]][index],
        selected: index, word: "rook", detail: "a bird", actions: "\(sorts)/1",
        directions: directions,
        arrows: zip(columns, directions).map(reference))
      report.append(
        "\(actual.actions) \(actual.rows) selected \(actual.selected) AX \(actual.directions.map { $0.rawValue })"
      )
      try! JSONEncoder().encode(report).write(to: URL(fileURLWithPath: "report.json"))
      precondition(actual == expected, "Unexpected table \(actual), expected \(expected)")
      _ = try! host.captureSnapshotPNG(to: URL(fileURLWithPath: "sort-\(sorts).png"))
      if sorts == 1 {
        func refuses(_ seed: (inout Page) -> Void) {
          var page = actual
          seed(&page)
          precondition(page != expected)
        }
        refuses { $0.headings[0] = "Title" }
        refuses { $0.ids[2] = Data("Times Read".utf8) }
        refuses { $0.rows.insert(headings, at: 0) }
        refuses { $0.rows[0][1] = fern[1] }
        refuses { $0.rows.reverse() }
        refuses { $0.selected = 1 }
        refuses { $0.word = fern[0] }
        refuses { $0.detail = fern[1] }
        refuses { $0.actions = "0/1" }
        refuses { $0.actions = "2/1" }
        refuses { $0.actions = "1/2" }
        refuses { $0.directions[2] = .descending }
        refuses { $0.arrows[2] = reference(columns[2], .unknown) }
      }
    }
    table.selectRowIndexes(IndexSet(integer: 1), byExtendingSelection: false)
    settle()
    check(1, 0)
    click(2)
    check(0, 1, 2)
    click(1)
    check(0, 1, 2)
    click(2)
    check(2, 2, 2, false)
    click(3)
    check(2, 3, 3)
    click(3)
    check(0, 4, 3, false)

    func id(_ name: String) -> UInt32 { host.testIds.first { $0.value == name }!.key }
    // The final count records how many presses had reached the app at edit time.
    func edits(_ expected: String) {
      let value = host.snapshot!.text(id("edits"))
      report.append(
        "Edits \(value), expected \(expected), clicked \(table.clickedRow), selected \(table.selectedRow)"
      )
      try! JSONEncoder().encode(report).write(to: URL(fileURLWithPath: "report.json"))
      precondition(value == expected)
    }
    func doubleClick(_ row: Int) {
      let rect = table.rect(ofRow: row)
      click(table, rect)
      click(table, rect, count: 2)
    }
    edits("0/")
    // The second mouse-down ends editing. The edit must see both change and blur.
    let draft = host.views[id("draft")] as! SceneTextField
    precondition(window.makeFirstResponder(draft))
    draft.activeEditor!.insertText("new", replacementRange: NSRange(location: 0, length: 0))
    precondition(draft.draftText == "new" && draft.lastAuthoredValue.isEmpty)
    click(table, table.rect(ofRow: 0), count: 2)
    edits("1/rook/new/true/1")
    // A double action without a clicked row must ignore the current selection.
    precondition(table.clickedRow == -1 && table.selectedRow == 0)
    precondition(table.sendAction(table.doubleAction, to: table.target))
    let rookID = id("word-rook")
    host.activateWorkspaceRow(rookID, generation: host.snapshot!.node(rookID)!.generation &+ 1)
    settle()
    edits("1/rook/new/true/1")
    func key(_ text: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
      window.sendEvent(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: flags,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false,
          keyCode: code)!)
      settle()
    }
    key("\u{f701}", 125, [.function, .numericPad])
    precondition(workspace.text("word") == "fern")
    edits("1/rook/new/true/1")
    doubleClick(0)
    edits("2/rook/new/true/3")
    let empty = NSRect(
      x: 10, y: table.rect(ofRow: table.numberOfRows - 1).maxY + 5, width: 1, height: 1)
    click(table, empty, count: 2)
    edits("2/rook/new/true/3")
    precondition(host.performAccessiblePress(id("lock")))
    settle()
    doubleClick(0)
    edits("2/rook/new/true/3")

    table.moveColumn(1, toColumn: 0)
    click(3)
    func checkReading(_ expected: String) {
      let first = table.tableColumns[0]
      let reading = table.delegate!.tableView!(table, typeSelectStringFor: first, row: 0)
      let cells = columns.map {
        table.dataSource!.tableView!(table, objectValueFor: $0, row: 0) as! String
      }
      let label = host.snapshot!.name(id("word-今日"))
      report.append(
        "First \(first.title), reading \(reading ?? "-"), label \(label), cells \(cells)")
      try! JSONEncoder().encode(report).write(to: URL(fileURLWithPath: "report.json"))
      precondition(first === columns[1] && reading == expected && cells == today && label == "今日")
    }
    checkReading("kyou")
    func typeReading(_ second: String, _ code: UInt16) {
      precondition(window.makeFirstResponder(table))
      key("k", 40)
      key(second, code)
      precondition(table.selectedRow == 0 && workspace.text("word") == "今日")
      precondition(workspace.text("meaning") == "today")
      report.append("Table k\(second) selected 今日, detail today")
    }
    typeReading("y", 16)

    table.selectRowIndexes(IndexSet(integer: 1), byExtendingSelection: false)
    settle()
    precondition(host.focusMacNodeById(id("search"), notifyEngine: true))
    settle()
    let search = window.toolbar!.items.compactMap { $0 as? NSSearchToolbarItem }.first!.searchField
    precondition(search.currentEditor() != nil)
    key("k", 40)
    key("y", 16)
    precondition(search.stringValue == "ky" && host.snapshot!.text(id("query")) == "Query ky")
    precondition(table.selectedRow == 1 && workspace.text("word") == "fern")
    report.append("Search ky left fern selected")
    checkReading("kyou")
    host.rebuildKeyViewLoopIfNeeded()
    let before = workspace.tableWork
    precondition(host.performAccessiblePress(id("reading")))
    settle()
    checkReading("kon")
    precondition(!host.keyViewLoopDirty)
    precondition(
      workspace.tableWork.reloads == before.reloads && workspace.tableWork.patches == before.patches
    )

    typeReading("o", 31)
    precondition(host.performAccessiblePress(id("reading")))
    settle()
    checkReading("today")
    let hints: ExactSceneKeyboardHints? = host.snapshot!.row(id("word-今日"), .keyboardhints)
    precondition(hints == nil)
    edits("2/rook/new/true/3")
    doubleClick(0)
    edits("3/今日/new/true/6")

    workspace.toggleTable()
    settle()
    let button = host.views[id("word-fern")] as! SceneControlView
    click(button, button.bounds)
    precondition(workspace.text("word") == "fern")
    edits("3/今日/new/true/6")
    click(button, button.bounds, count: 2)
    edits("4/fern/new/true/8")
  }
}
