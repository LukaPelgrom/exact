extension NSPasteboard {
  static let fixture = NSPasteboard.withUniqueName()
  @objc class var fixtureBoard: NSPasteboard { fixture }
}

private final class PromisedFile: NSObject, NSPasteboardItemDataProvider {
  let url: URL
  var read = false

  init(_ url: URL) { self.url = url }

  func pasteboard(
    _ pasteboard: NSPasteboard?, item: NSPasteboardItem,
    provideDataForType type: NSPasteboard.PasteboardType
  ) {
    read = true
    item.setString(url.absoluteString, forType: type)
  }
}

extension FileManager {
  @MainActor static var copied = 0
  @objc func fixtureCopy(at source: URL, to target: URL) throws {
    if Thread.isMainThread { fatalError("copied a paste on the main thread") }
    try fixtureCopy(at: source, to: target)
    DispatchQueue.main.async { Self.copied += 1 }
  }
}

extension ExactMacAppDelegate {
  @MainActor func exerciseWindow() {
    // AppKit and the host both read the general board. Give this process its own.
    let general = class_getClassMethod(NSPasteboard.self, #selector(getter: NSPasteboard.general))!
    let own = class_getClassMethod(NSPasteboard.self, #selector(getter: NSPasteboard.fixtureBoard))!
    method_setImplementation(general, method_getImplementation(own))
    let board = NSPasteboard.general
    guard board.name == NSPasteboard.fixture.name else { fatalError("shared clipboard in use") }
    defer { board.releaseGlobally() }
    method_exchangeImplementations(
      class_getInstanceMethod(
        FileManager.self,
        #selector(FileManager.copyItem(at:to:) as (FileManager) -> (URL, URL) throws -> Void))!,
      class_getInstanceMethod(FileManager.self, #selector(FileManager.fixtureCopy(at:to:)))!)

    applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
    guard let window, let host = sessionView, macCoreOffMain == expectsWorker
    else { fatalError("missing window or wrong owner") }
    func find(_ name: String) -> UInt32? { host.testIds.first { $0.value == name }?.key }
    func text(_ name: String) -> String { find(name).flatMap { host.snapshot?.text($0) } ?? "" }
    func settle(_ label: String, _ ready: () -> Bool) {
      let deadline = Date().addingTimeInterval(10)
      while !ready() {
        if Date() > deadline { fatalError("\(label), log \(text("log"))") }
        RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
      }
    }
    settle("missing editors") { find("other") != nil }
    guard let area = (host.views[find("note")!] as? SceneTextAreaScroll)?.textArea,
      let line = host.views[find("line")!] as? SceneTextField,
      let counted = host.views[find("counted")!] as? SceneTextField,
      let failed = host.views[find("failed")!] as? SceneTextField,
      let other = host.views[find("other")!] as? SceneTextField
    else { fatalError("missing editors") }
    window.makeKeyAndOrderFront(nil)

    let picture = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: 7, pixelsHigh: 5, bitsPerSample: 8, samplesPerPixel: 4,
      hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try! FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let report = folder.appendingPathComponent("été 50%.txt")
    let chart = folder.appendingPathComponent("chart.png")
    try! Data("report".utf8).write(to: report)
    try! picture.representation(using: .png, properties: [:])!.write(to: chart)

    var log = ""
    var seen: Set<String> = []
    func perform(_ editor: NSTextView, _ action: Selector) {
      let item = NSMenuItem(title: "Paste", action: action, keyEquivalent: "")
      guard window.firstResponder === editor, editor.validateUserInterfaceItem(item) else {
        fatalError("Paste is disabled for \(board.types ?? [])")
      }
      precondition(NSApp.sendAction(action, to: editor, from: item))
    }
    func bound() -> String { text("noteState") + text("lineState") }
    /// Pastes the board and returns the files that reached the handler, which sees the old value.
    func paste(
      _ editor: NSTextView, _ carried: String, files: Int,
      with action: Selector = #selector(NSText.paste(_:))
    ) -> [URL] {
      log += "[\(carried)|\(files)|\(bound())]"
      perform(editor, action)
      settle("expected \(log)") { text("log") == log }
      let shown = Set(host.testIds.values.filter { $0.hasPrefix("file ") }.map { $0.dropFirst(5) })
      let added = shown.map(String.init).filter { seen.insert($0).inserted }.sorted()
      let root = FileManager.default.temporaryDirectory
        .appendingPathComponent(Bundle.main.bundleIdentifier!)
      return added.map { path in
        guard path.hasPrefix("app:/tmp/picked/") else { fatalError("path \(path)") }
        return root.appendingPathComponent(String(path.dropFirst("app:/tmp/".count)))
      }
    }
    func put(_ write: () -> Void) {
      board.clearContents()
      write()
    }

    for (label, target) in [("note", area as NSView), ("line", line)] {
      guard window.makeFirstResponder(target), let editor = window.firstResponder as? NSTextView
      else { fatalError("focus \(label)") }
      var typed = ""

      let promise = PromisedFile(chart)
      let file = NSPasteboardItem()
      precondition(file.setDataProvider(promise, forTypes: [.fileURL]))
      put { precondition(board.writeObjects([file])) }
      let command = NSMenuItem(
        title: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "")
      guard editor.validateUserInterfaceItem(command), !promise.read else {
        fatalError("validating Paste requested the file")
      }
      guard paste(editor, "", files: 1).count == 1, promise.read else {
        fatalError("Paste did not read the promised file")
      }

      put { board.setData(picture.tiffRepresentation!, forType: .tiff) }
      _ = paste(editor, "", files: 1, with: #selector(NSTextView.pasteAsPlainText(_:)))
      let shot = paste(editor, "", files: 1)
      guard shot.count == 1, shot[0].lastPathComponent == "image.png",
        let copy = NSBitmapImageRep(data: try! Data(contentsOf: shot[0])),
        copy.pixelsWide == 7, copy.pixelsHigh == 5,
        try! Data(contentsOf: shot[0]).starts(with: [0x89, 0x50, 0x4e, 0x47])
      else { fatalError("\(label) screenshot \(shot)") }

      put {
        board.writeObjects([report as NSURL, chart as NSURL])
        board.setString("chart.png", forType: .string)
      }
      let carried = board.string(forType: .string)!
      let files = paste(editor, carried, files: 2)
      guard files.map(\.lastPathComponent) == ["été 50_.txt", "chart.png"],
        try! Data(contentsOf: files[0]) == Data("report".utf8)
      else { fatalError("\(label) files \(files)") }

      for name in ["cat", "café", "caf%c3%a9"] {
        let url = URL(string: "https://example.test/\(name).png")!
        let address = url.absoluteString.removingPercentEncoding!
        put {
          board.writeObjects([url as NSURL])
          board.setString(address, forType: .string)
          board.setData(try! Data(contentsOf: chart), forType: .png)
        }
        guard paste(editor, address, files: 1).count == 1 else {
          fatalError("\(label) browser image \(address)")
        }
      }
      guard editor.string == typed, text("\(label)State") == typed else {
        fatalError("\(label) typed \(editor.string) for a file")
      }

      put { board.setString("plain", forType: .string) }
      _ = paste(editor, "plain", files: 0)
      typed += "plain"
      settle("\(label) text") { editor.string == typed && text("\(label)State") == typed }

      // A spreadsheet adds a picture of the cells it copied.
      put {
        board.setString(" cells", forType: .string)
        board.setData(picture.tiffRepresentation!, forType: .tiff)
      }
      _ = paste(editor, " cells", files: 0, with: #selector(NSTextView.pasteAsPlainText(_:)))
      typed += " cells"
      settle("\(label) cells") { editor.string == typed && text("\(label)State") == typed }

      // The files are still copying when the text goes in. The handler hears the files first.
      put { board.writeObjects([chart as NSURL]) }
      let name = board.string(forType: .string) ?? ""
      perform(editor, #selector(NSText.paste(_:)))
      put { board.setString(" next", forType: .string) }
      perform(editor, #selector(NSText.paste(_:)))
      typed += " next"
      settle("\(label) next") { editor.string == typed && text("\(label)State") == typed }
      log += "[\(name)|1|\(bound())][ next|0|\(bound())]"
      settle("\(label) order") { text("log") == log }

      // One file is gone, so neither arrives. The text pasted next still does.
      let gone = folder.appendingPathComponent("gone.txt")
      try! Data("gone".utf8).write(to: gone)
      put { board.writeObjects([gone as NSURL, chart as NSURL]) }
      try! FileManager.default.removeItem(at: gone)
      perform(editor, #selector(NSText.paste(_:)))
      put { board.setString(" after", forType: .string) }
      perform(editor, #selector(NSText.paste(_:)))
      typed += " after"
      settle("\(label) after") { editor.string == typed && text("\(label)State") == typed }
      log += "[ after|0|\(bound())]"
      settle("\(label) missing file") { text("log") == log }

      if macEditsMarkdown(editor) {
        let styled = NSAttributedString(string: "Styled")
        let rtf = styled.rtf(
          from: NSRange(location: 0, length: styled.length), documentAttributes: [:])!
        let html = Data("<h2>Heading</h2>".utf8)
        // AppKit derives a plain string from RTF only. Without one, the handler hears the Markdown.
        let markdown = NSPasteboard.PasteboardType("net.daringfireball.markdown")
        let boards: [(added: String, heard: String, [(NSPasteboard.PasteboardType, Data)])] = [
          ("Styled", "Styled", [(.rtf, rtf), (.tiff, picture.tiffRepresentation!)]),
          ("## Heading", "Styled", [(.html, html), (.rtf, rtf)]),
          ("## Heading", "## Heading", [(.html, html)]),
          ("**bold**", "**bold**", [(markdown, Data("**bold**".utf8))]),
        ]
        for (added, heard, contents) in boards {
          put { for (type, data) in contents { board.setData(data, forType: type) } }
          _ = paste(editor, heard, files: 0)
          typed += added
          settle("\(label) \(added)") { editor.string == typed && text("\(label)State") == typed }
        }
        // Paste and Match Style inserts nothing without a plain string, so it reports nothing.
        put { board.setData(html, forType: .html) }
        editor.pasteAsPlainText(nil)
        // HTML beside a picture names the picture.
        put {
          board.setData(Data("<img src='cat.png'>".utf8), forType: .html)
          board.setData(picture.tiffRepresentation!, forType: .tiff)
        }
        guard paste(editor, "", files: 1).count == 1, editor.string == typed else {
          fatalError("\(label) picture with HTML")
        }
      }

      precondition(editor.tryToPerform(Selector(("undo:")), with: nil))
      settle("\(label) undo") { editor.string != typed }
      if label == "note" {
        settle("undo state") { text("noteState") == editor.string }
      }
    }

    let listener = window.firstResponder as! NSTextView
    put { board.writeObjects([chart as NSURL]) }
    precondition(window.makeFirstResponder(counted))
    perform(window.firstResponder as! NSTextView, #selector(NSText.paste(_:)))
    settle("a handler without a parameter") { text("count") == "1" }

    // A direct session knows at once that the handler failed, and drops the copies.
    let picked = FileManager.default.temporaryDirectory
      .appendingPathComponent(Bundle.main.bundleIdentifier!).appendingPathComponent("picked")
    func copies() -> Int {
      try! FileManager.default.contentsOfDirectory(atPath: picked.path).count
    }
    if !expectsWorker {
      let before = (listed: copies(), copied: FileManager.copied)
      precondition(window.makeFirstResponder(failed))
      perform(window.firstResponder as! NSTextView, #selector(NSText.paste(_:)))
      settle("the failed copy") { FileManager.copied > before.copied }
      settle("the failed copies") { copies() == before.listed }
    }

    // A field without a handler keeps the shared editor and AppKit's paste.
    precondition(window.makeFirstResponder(other))
    guard let shared = window.firstResponder as? NSTextView, shared !== listener,
      shared === window.fieldEditor(true, for: nil),
      (shared.textLayoutManager == nil) == (listener.textLayoutManager == nil)
    else { fatalError("the fields share an editor or lay text out differently") }
    put { board.setData(picture.tiffRepresentation!, forType: .tiff) }
    let item = NSMenuItem(title: "", action: #selector(NSText.paste(_:)), keyEquivalent: "")
    guard !shared.validateUserInterfaceItem(item) else { fatalError("Paste offers a picture") }
    guard text("log") == log else { fatalError("the other field reported a paste") }

    // The copy ends while the window closes, before the session lets its engine go.
    if !expectsWorker {
      put { board.writeObjects([chart as NSURL]) }
      precondition(window.makeFirstResponder(line))
      let before = copies()
      perform(window.firstResponder as! NSTextView, #selector(NSText.paste(_:)))
      while copies() == before { Thread.sleep(forTimeInterval: 0.01) }
      Thread.sleep(forTimeInterval: 0.2)
      host.retireWindow()
      settle("the copies of a closed window") { copies() == before }
    }
  }
}
