private func macMarkdownURL(_ href: String) -> URL? {
  guard let url = URL(string: href), let scheme = url.scheme?.lowercased(),
    ["$schemes"].contains(scheme)
  else { return nil }
  return url
}

private struct MacMarkdownStyle: Sendable {
  let paragraphs: [[Int]]
  let spans: [(NSRange, Int, String)]
  let hidden: [[Int]]
  let rules: [NSRange]

  init?(_ source: String, _ selection: NSRange?) {
    guard let result = runMarkdown(source, selection),
      let paragraphs = result["p"] as? [[Int]], let spans = result["s"] as? [[Any]],
      let hidden = result["h"] as? [[Int]], let replaced = result["r"] as? [[Any]]
    else { return nil }
    self.paragraphs = paragraphs
    self.hidden = hidden
    self.rules = replaced.compactMap { row in
      guard row.count == 4, row[2] as? Int == 3,
        let start = row[0] as? Int, let end = row[1] as? Int, start < end
      else { return nil }
      return NSRange(start..<end)
    }
    self.spans = spans.compactMap { row in
      guard row.count == 4, let start = row[0] as? Int, let end = row[1] as? Int,
        let flags = row[2] as? Int, let href = row[3] as? String
      else { return nil }
      return (NSRange(location: start, length: end - start), flags, href)
    }
  }
}

func macMarkdownCommand(_ key: String) -> String? {
  switch key {
  case "b": return "bold"
  case "i": return "italic"
  case "k": return "link"
  default: return nil
  }
}

func macEditsMarkdown(_ editor: NSTextView?) -> Bool {
  guard let area = editor as? SceneTextAreaView else { return false }
  return area.isEditable && area.formatting != nil
}

@MainActor final class MacMarkdownEditor: NSObject, SceneAreaFormatting {
  private weak var area: SceneTextAreaView?
  private var paragraphs = false
  private var pending = false
  private var generation = 0
  private var paragraph: NSRange?
  private var presented: (String, MacMarkdownStyle)?

  static func configure(
    _ area: SceneTextAreaView, _ font: NSFont, _ color: NSColor, enabled: Bool,
    paragraphs: Bool = false
  ) {
    // A binding can change the editor mode without moving the first responder.
    defer {
      if area.window?.firstResponder === area, let window = area.host?.window as? ExactWindow {
        syncAppEditorKeys(window)
      }
    }
    let current = area.formatting as? MacMarkdownEditor
    if enabled, let current {
      current.paragraphs = paragraphs
      if area.authoredStyle?.font != font || area.authoredStyle?.color != color {
        area.authoredStyle = (font, color)
        // Appearance changes must repaint the same frame, even before the parser runs again.
        if !area.hasMarkedText(), let (source, style) = current.presented,
          source.utf8.elementsEqual(area.string.utf8)
        {
          current.paint(style)
        } else {
          current.refresh()
        }
      }
      return
    }
    if current != nil {
      (area as? MacMarkdownArea)?.expandImages()
      area.delegate = nil
      area.formatting = nil
      let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
      if let storage = area.textStorage {
        storage.setAttributes(base, range: NSRange(location: 0, length: storage.length))
      }
      area.typingAttributes = base
    }
    area.applyPlainStyle(font, color)
    if enabled {
      let editor = MacMarkdownEditor()
      editor.area = area
      editor.paragraphs = paragraphs
      area.formatting = editor
      (area as? MacMarkdownArea)?.collapseImages()
      area.delegate = editor
      editor.refresh()
    }
  }

  private func selection(_ area: SceneTextAreaView) -> NSRange? {
    area.isEditable && area.window?.firstResponder === area ? area.selectedRange() : nil
  }

  func textViewDidChangeSelection(_ notification: Notification) {
    guard let area, !area.hasMarkedText(), !area.writingValue else { return }
    let next = selection(area).map { (area.string as NSString).paragraphRange(for: $0) }
    if next != paragraph { refresh() }
  }

  // Coalesce typing and selection notifications. Keep only one parser job in flight.
  func refresh() {
    generation &+= 1
    guard !pending else { return }
    pending = true
    Task { @MainActor [weak self] in
      guard let self else { return }
      defer { self.pending = false }
      while let area = self.area, area.formatting === self, !area.hasMarkedText() {
        let version = self.generation
        let source = area.string
        let selection = self.selection(area)
        self.paragraph = selection.map { (source as NSString).paragraphRange(for: $0) }
        let result = await Task.detached(priority: .userInitiated) {
          MacMarkdownStyle(source, selection)
        }.value
        guard area.formatting === self, !area.hasMarkedText(), let style = result else { return }
        if version != self.generation || !source.utf8.elementsEqual(area.string.utf8) { continue }
        if self.presented?.1.rules != style.rules { area.needsDisplay = true }
        self.presented = (source, style)
        self.paint(style)
        return
      }
    }
  }

  func renderedSelection(_ range: NSRange) -> NSAttributedString? {
    guard let storage = area?.textStorage,
      let style = MacMarkdownStyle(storage.string, nil)
    else { return nil }
    let copy = NSMutableAttributedString(attributedString: storage)
    paint(style, copy: copy)
    return copy.attributedSubstring(from: range)
  }

  private static let hiddenAttributes: [NSAttributedString.Key: Any] = [
    .font: NSFont.systemFont(ofSize: 0.01), .foregroundColor: NSColor.clear,
  ]

  private func paint(_ style: MacMarkdownStyle, copy: NSMutableAttributedString? = nil) {
    guard let area, let (font, color) = area.authoredStyle,
      let storage = copy ?? area.textStorage
    else { return }
    let base: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
    let mono = NSFont.monospacedSystemFont(ofSize: font.pointSize, weight: .regular)
    let secondary = NSColor.secondaryLabelColor
    let fm = NSFontManager.shared
    var headings: [Int: NSFont] = [:]
    struct Variant: Hashable {
      let face: ObjectIdentifier
      let mask: Int
    }
    var converted: [Variant: NSFont] = [:]
    func derive(_ face: NSFont, _ mask: Int) -> NSFont {
      let key = Variant(face: ObjectIdentifier(face), mask: mask)
      if let hit = converted[key] { return hit }
      var out = face
      if mask & 1 != 0 { out = fm.convert(out, toHaveTrait: .boldFontMask) }
      if mask & 2 != 0 { out = fm.convert(out, toHaveTrait: .italicFontMask) }
      converted[key] = out
      return out
    }
    storage.beginEditing()
    // Clear the attributes we own without disturbing attachments or input services.
    let whole = NSRange(location: 0, length: storage.length)
    storage.removeAttribute(.link, range: whole)
    storage.removeAttribute(.strikethroughStyle, range: whole)
    storage.removeAttribute(.markdownRule, range: whole)
    storage.addAttributes(base, range: whole)
    for p in style.paragraphs where p.count == 6 && p[1] > p[0] {
      let range = NSRange(location: p[0], length: p[1] - p[0])
      if p[5] > 0 { storage.addAttribute(.foregroundColor, value: secondary, range: range) }
      switch p[2] {
      case 1:
        let size = font.pointSize * max(1, 1.7 - CGFloat(p[3]) * 0.15)
        let heading = headings[p[3]] ?? NSFont.boldSystemFont(ofSize: size)
        headings[p[3]] = heading
        storage.addAttribute(.font, value: heading, range: range)
      case 4 where p[3] == 1:
        storage.addAttribute(
          .strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
      case 6, 7, 9:
        storage.addAttribute(.font, value: mono, range: range)
      default: break
      }
    }
    for (range, bits, href) in style.spans where range.length > 0 {
      if bits & 7 != 0 {
        let start =
          bits & 4 != 0
          ? mono
          : (storage.attribute(.font, at: range.location, effectiveRange: nil) as? NSFont ?? font)
        let mask = bits & 3
        storage.addAttribute(.font, value: mask == 0 ? start : derive(start, mask), range: range)
      }
      if bits & 8 != 0 {
        storage.addAttribute(
          .strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
      }
      if bits & 16 != 0, let url = macMarkdownURL(href) {
        storage.addAttribute(.link, value: url, range: range)
      }
      if bits & 64 != 0 { storage.addAttribute(.foregroundColor, value: secondary, range: range) }
    }
    for pair in style.hidden where pair.count == 2 {
      storage.addAttributes(
        Self.hiddenAttributes, range: NSRange(location: pair[0], length: pair[1] - pair[0]))
    }
    for range in style.rules {
      storage.addAttributes([.foregroundColor: NSColor.clear, .markdownRule: true], range: range)
    }
    storage.endEditing()
    if copy == nil { area.typingAttributes = base }
  }

  func handle(_ event: NSEvent) -> Bool {
    guard !event.modifierFlags.contains(.shift), let key = event.charactersIgnoringModifiers,
      let command = macMarkdownCommand(key.lowercased())
    else { return false }
    return edit(command)
  }

  func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
    let key = (textView as? MacMarkdownArea)?.editingKey
    guard selector == #selector(NSResponder.insertNewline(_:)), key?.marked != true else {
      return false
    }
    return edit(paragraphs && key?.shifted != true ? "paragraph" : "newline")
  }

  func textView(_ view: NSTextView, menu: NSMenu, for event: NSEvent, at index: Int) -> NSMenu? {
    guard view.isEditable, !view.hasMarkedText() else { return menu }
    let formats = NSMenu(title: "Format")
    for (title, command) in [
      ("Bold", "bold"), ("Italic", "italic"), ("Toggle Link", "link"), ("Strikethrough", "strike"),
      ("Inline Code", "code"),
      ("Heading", "heading"), ("Bulleted List", "bullet"), ("Numbered List", "ordered"),
      ("Checklist", "task"), ("Toggle Task", "toggleTask"), ("Quote", "quote"),
      ("Code Block", "codeblock"), ("Indent", "indent"), ("Outdent", "outdent"),
    ] {
      let item = formats.addItem(
        withTitle: title, action: #selector(formatText(_:)), keyEquivalent: "")
      item.target = self
      item.representedObject = command
    }
    menu.addItem(.separator())
    menu.addItem(withTitle: formats.title, action: nil, keyEquivalent: "").submenu = formats
    return menu
  }

  @objc private func formatText(_ item: NSMenuItem) {
    if let name = item.representedObject as? String { _ = edit(name) }
  }

  // Apply even a multi-line list renumbering as one native edit and one undo step.
  private func edit(_ command: String) -> Bool {
    guard let area, area.isEditable, !area.hasMarkedText(), !area.writingValue,
      area.window?.firstResponder === area, area.selectedRanges.count == 1,
      let storage = area.textStorage,
      let edit = markdownEdit(storage, area.selectedRange(), command)
    else { return false }
    area.breakUndoCoalescing()
    area.insertText(edit.text, replacementRange: edit.span)
    area.setSelectedRange(edit.selection)
    area.breakUndoCoalescing()
    return true
  }
}
