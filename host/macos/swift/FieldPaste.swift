import AppKit

/// A single-line field that hears `paste` brings its own editor. The others share the window's.
final class MacPasteCell: SceneTextFieldCell {
  private lazy var editor: MacPasteEditor = {
    let editor = MacPasteEditor()
    editor.isFieldEditor = true
    return editor
  }()

  override func fieldEditor(for view: NSView) -> NSTextView? {
    MacPastes.hears(view as? SceneTextField) ? editor : nil
  }
}

typealias MacLineCell = MacPasteCell

private final class MacPasteEditor: NSTextView {
  private let pastes = MacPastes()
  private var field: SceneTextField? { (delegate as AnyObject?) as? SceneTextField }

  override func paste(_ sender: Any?) {
    if !pastes.deliver(self, to: field) { super.paste(sender) }
  }

  override func pasteAsPlainText(_ sender: Any?) {
    if !pastes.deliver(self, to: field, plain: true) { super.pasteAsPlainText(sender) }
  }

  override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
    MacPastes.offers(item, self, to: field) || super.validateUserInterfaceItem(item)
  }
}

final class MacAreaView: MacPasteBase {
  private let pastes = MacPastes()

  override func paste(_ sender: Any?) {
    if !pastes.deliver(self, to: self) { super.paste(sender) }
  }

  override func pasteAsPlainText(_ sender: Any?) {
    if !pastes.deliver(self, to: self, plain: true) { super.pasteAsPlainText(sender) }
  }

  override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
    MacPastes.offers(item, self, to: self) || super.validateUserInterfaceItem(item)
  }
}

/// Reports one editor's pastes to its field in the order the reader made them.
@MainActor private final class MacPastes {
  enum Source: Sendable {
    case file(URL)
    case bitmap(Data)
  }

  private let queue = DispatchQueue(label: "exact.paste", qos: .userInitiated)
  private var waiting = 0

  static func hears(_ field: (any MacTextDraft)?) -> Bool {
    guard let field,
      let row: ExactSceneKeyboardHints = field.host?.snapshot?.row(field.nodeId, .keyboardhints)
    else { return false }
    return row.flags & 16 != 0
  }

  /// AppKit offers Paste only for the types its editor reads, and a plain editor reads no image.
  static func offers(
    _ item: any NSValidatedUserInterfaceItem, _ editor: NSTextView, to field: (any MacTextDraft)?
  ) -> Bool {
    (item.action == #selector(NSTextView.pasteAsPlainText(_:))
      || item.action == #selector(NSText.paste(_:))) && accepts(editor, field)
      && NSPasteboard.general.availableType(from: [.fileURL, .png, .tiff]) != nil
  }

  /// Returns whether the handler took files, which leaves AppKit nothing to insert.
  func deliver(_ editor: NSTextView, to field: (any MacTextDraft)?, plain: Bool = false) -> Bool {
    guard Self.accepts(editor, field), let field, let host = field.host,
      let node = host.snapshot?.node(field.nodeId)
    else { return false }
    let (text, sources) = Self.contents(.general, editor, plain: plain)
    guard !sources.isEmpty else {
      if text.isEmpty { return false }
      if waiting == 0 {
        host.post(paste: text, files: [], to: node)
        return false
      }
      waiting += 1
      queue.async { [weak self, weak host] in
        DispatchQueue.main.async {
          self?.waiting -= 1
          host?.post(paste: text, files: [], to: node)
        }
      }
      return false
    }
    waiting += 1
    queue.async { [weak self, weak host] in
      let copied = Result { try Self.copy(sources) }
      DispatchQueue.main.async {
        self?.waiting -= 1
        guard let copied = try? copied.get() else { return NSSound.beep() }
        if host?.post(paste: text, files: copied.paths, to: node) != true {
          try? FileManager.default.removeItem(at: copied.directory)
        }
      }
    }
    return true
  }

  private static func accepts(_ editor: NSTextView, _ field: (any MacTextDraft)?) -> Bool {
    editor.isEditable && !editor.hasMarkedText() && hears(field)
  }

  private static func contents(
    _ board: NSPasteboard, _ editor: NSTextView, plain: Bool
  ) -> (text: String, sources: [Source]) {
    let text =
      board.string(forType: .string) ?? (plain ? nil : macMarkdownText(editor, board)) ?? ""
    let urls = board.readObjects(
      forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
    // A file that is gone still counts, so its copy fails and nothing arrives.
    let files = (urls as? [URL] ?? []).filter {
      (try? $0.resourceValues(forKeys: [.isRegularFileKey]))?.isRegularFile ?? true
    }
    if !files.isEmpty { return (text, files.map(Source.file)) }
    // Office apps add a picture of the text they copy. A browser adds an image's address as text.
    func matchesAddress() -> Bool {
      guard let address = NSURL(from: board) as URL?, let readable = URL(string: text) else {
        return false
      }
      func normalized(_ url: URL) -> String {
        url.absoluteString.replacing(#/%[0-9a-fA-F]{2}/#) { $0.output.uppercased() }
      }
      return normalized(address) == normalized(readable)
    }
    guard let type = board.availableType(from: [.png, .tiff]),
      text.isEmpty || matchesAddress(),
      let data = board.data(forType: type)
    else { return (text, []) }
    return (text, [.bitmap(data)])
  }

  // The app reads these where an `app:/tmp/` path resolves on a Mac.
  nonisolated private static func copy(
    _ sources: [Source]
  ) throws -> (directory: URL, paths: [String]) {
    let key = UUID().uuidString
    let directory = FileManager.default.temporaryDirectory
      .appendingPathComponent(Bundle.main.bundleIdentifier ?? "")
      .appendingPathComponent("picked").appendingPathComponent(key)
    do {
      let paths = try sources.enumerated().map { index, source in
        let folder = directory.appendingPathComponent(String(index))
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let name: String
        switch source {
        case .file(let url):
          // An app path holds no escape, separator or line break.
          name = url.lastPathComponent
            .components(separatedBy: CharacterSet(charactersIn: "%\\").union(.newlines))
            .joined(separator: "_")
          try FileManager.default.copyItem(at: url, to: folder.appendingPathComponent(name))
        case .bitmap(let data):
          name = "image.png"
          guard let png = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:])
          else { throw CocoaError(.fileReadCorruptFile) }
          try png.write(to: folder.appendingPathComponent(name))
        }
        return "app:/tmp/picked/\(key)/\(index)/\(name)"
      }
      return (directory, paths)
    } catch {
      try? FileManager.default.removeItem(at: directory)
      throw error
    }
  }
}

extension SessionView {
  @discardableResult
  fileprivate func post(paste text: String, files: [String], to field: ExactSceneNode) -> Bool {
    guard !retired, let session, let snapshot, let node = snapshot.node(field.node),
      node.generation == field.generation, acceptsMacEditor(node, snapshot),
      postAppNativeEventWithRequest(
        session,
        ExactSceneTarget(
          revision: snapshot.header.revision, node: node.node, generation: node.generation),
        SceneNativeEvent.paste.rawValue, 0, files.joined(separator: "\n") + "\0" + text, snapshot,
        requireRun: true)
    else { return false }
    take()
    return true
  }
}
