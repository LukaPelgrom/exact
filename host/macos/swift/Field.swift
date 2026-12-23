import AppKit

@MainActor func addMacPlainPaste(to menu: NSMenu) {
  let paste = menu.addItem(
    withTitle: macMenuTitle("Paste and Match Style"),
    action: #selector(NSTextView.pasteAsPlainText(_:)),
    keyEquivalent: "V")
  paste.keyEquivalentModifierMask = [.command, .option]
}

// A refresh owns only the settings the app changed. A newly attached shared
// editor takes all five from its field, independent of its previous owner.
struct MacWritingSettings: Equatable {
  let quotes: Bool
  let dashes: Bool
  let replacements: Bool
  let correction: Bool
  let spelling: Bool

  init(_ hints: MacFieldHints?) {
    let enabled = (hints?.correctionOff ?? 0) == 0
    let disabled = hints?.substitutionsOff ?? 0
    quotes = enabled && disabled & 1 == 0
    dashes = enabled && disabled & 2 == 0
    replacements = enabled && disabled & 4 == 0
    spelling = (hints?.spellingOff ?? 0) == 0
    correction = enabled && spelling
  }

  @MainActor func apply(to editor: @autoclosure () -> NSTextView?, replacing old: Self? = nil) {
    guard self != old, let view = editor() else { return }
    func set(_ kp: ReferenceWritableKeyPath<NSTextView, Bool>, _ cur: Bool, _ prev: Bool?) {
      if prev != cur && view[keyPath: kp] != cur { view[keyPath: kp] = cur }
    }
    set(\.isAutomaticQuoteSubstitutionEnabled, quotes, old?.quotes)
    set(\.isAutomaticDashSubstitutionEnabled, dashes, old?.dashes)
    set(\.isAutomaticTextReplacementEnabled, replacements, old?.replacements)
    set(\.isAutomaticSpellingCorrectionEnabled, correction, old?.correction)
    set(\.isContinuousSpellCheckingEnabled, spelling, old?.spelling)
  }
}

@MainActor func applyMacFieldBox(
  _ view: MacBorderSurface, _ node: ExactSceneNode, _ snapshot: Snapshot, _ dark: Bool,
  growing: Bool = false
) {
  let bare = growing || node.flags & SceneFlag.fieldBare != 0
  let edges = macFieldInsets(snapshot, node.node)
  let restoreNative: Bool
  if let field = view as? NSTextField {
    restoreNative = !bare && !field.isBezeled
    if field.isBezeled == bare {
      field.isBezeled = !bare
      if bare { field.isBordered = false }
      field.drawsBackground = !bare
    }
    if let cell = field.cell as? MacInsetCell, !NSEdgeInsetsEqual(cell.edges, edges) {
      cell.edges = edges
      field.needsDisplay = true
      field.needsLayout = true
    }
  } else if let scroll = view as? SceneTextAreaScroll {
    restoreNative = !bare && scroll.borderType == .noBorder
    let border: NSBorderType = bare ? .noBorder : .bezelBorder
    if scroll.borderType != border {
      scroll.borderType = border
      scroll.drawsBackground = !bare
    }
    scroll.textArea.applyContentBox(edges, in: scroll)
  } else {
    return
  }
  guard bare || restoreNative else { return }
  if bare { view.wantsLayer = true }
  let paint: ExactScenePaint? = bare ? snapshot.row(node.node, .paint) : nil
  view.applySurfacePaint(paint, dark: dark)
}

private let macBareLight = NSColor(srgbRed: 0.45, green: 0.47, blue: 0.52, alpha: 0.78)
private let macBareDark = NSColor(srgbRed: 0.62, green: 0.65, blue: 0.71, alpha: 0.78)
private let macAreaLight = NSColor(srgbRed: 0.45, green: 0.47, blue: 0.52, alpha: 0.85)
private let macAreaDark = NSColor(srgbRed: 0.62, green: 0.65, blue: 0.71, alpha: 0.85)

struct MacPlaceholderCache: Equatable {
  let alignment: NSTextAlignment, lineBreakMode: NSLineBreakMode
  let color: NSColor, font: NSFont
  let text: MacLabelText
}

extension NSTextField {
  func installLineCell(_ cell: NSTextFieldCell) {
    self.cell = cell
    isEditable = true
    isSelectable = true
    isBezeled = true
    bezelStyle = .roundedBezel
    drawsBackground = true
    usesSingleLineMode = true
  }

  func applyPlaceholder(_ text: String, colour: NSColor?, dark: Bool = false) {
    let insetCell = cell as? MacInsetCell
    // AppKit draws plain placeholders at nearly full contrast in a bare field.
    let bare = !isBezeled && !isBordered
    let resolved = colour ?? (bare ? (dark ? macBareDark : macBareLight) : nil)
    guard !text.isEmpty, let resolved else {
      insetCell?.placeholderCache = nil
      if placeholderAttributedString != nil { placeholderAttributedString = nil }
      if !macSameUTF8(placeholderString ?? "", text) { placeholderString = text }
      return
    }
    let resolvedFont = font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize)
    let align = currentEditor()?.alignment ?? alignment
    let key = MacPlaceholderCache(
      alignment: align, lineBreakMode: lineBreakMode, color: resolved, font: resolvedFont,
      text: MacLabelText(value: text))
    if insetCell?.placeholderCache == key { return }
    var attrs: [NSAttributedString.Key: Any] = [.foregroundColor: resolved, .font: resolvedFont]
    if align != .natural {
      let paragraph = NSMutableParagraphStyle()
      paragraph.alignment = align
      paragraph.lineBreakMode = lineBreakMode
      attrs[.paragraphStyle] = paragraph
    }
    let next = NSAttributedString(string: text, attributes: attrs)
    if placeholderAttributedString != next { placeholderAttributedString = next }
    insetCell?.placeholderCache = key
  }

  func applyMacAlignment(_ align: NSTextAlignment) {
    // Setting alignment on a field or its cell ends the edit and can drop a draft.
    if let editor = currentEditor() {
      if editor.alignment != align { editor.alignment = align }
      (cell as? MacInsetCell)?.pendingAlignment = align
    } else if alignment != align {
      alignment = align
    }
  }

  func alignMacEditor() {
    // AppKit retains the clip installed at selection time across padding
    // changes. Resize it in place so marked text and selection stay intact.
    guard let cell = cell as? MacInsetCell,
      let clip = currentEditor()?.superview as? NSClipView, clip.superview === self
    else { return }
    let rect = cell.drawingRect(forBounds: bounds)
    if clip.frame != rect { clip.frame = rect }
  }
}

@MainActor protocol MacInsetCell: NSTextFieldCell {
  var edges: NSEdgeInsets { get set }
  var pendingAlignment: NSTextAlignment? { get set }
  var placeholderCache: MacPlaceholderCache? { get set }
}

extension MacInsetCell {
  func setAccessibleText(_ value: Any?, using write: (Any?) -> Void) {
    guard isEnabled, isEditable, let text = value as? String,
      let field = controlView as? NSTextField & MacTextDraft,
      !macSameUTF8(text, field.draftText)
    else { return }
    // AppKit notifies the delegate only when the shared field editor owns the edit.
    let editing = field.currentEditor() != nil
    write(text)
    if !editing, let host = field.host { _ = field.commitDraft(to: host, id: field.nodeId) }
  }

  // The next edit can start in the same turn. Apply the last request as soon
  // as AppKit detaches the editor, before another field can reuse it.
  func finishAlignment() {
    guard let pendingAlignment else { return }
    self.pendingAlignment = nil
    if alignment != pendingAlignment { alignment = pendingAlignment }
  }

  // Bordered cells ask for drawingRect when installing the shared editor.
  // A bare cell uses the supplied frame directly, including for the first click.
  func editorFrame(_ rect: NSRect) -> NSRect {
    isBezeled || isBordered ? rect : contentRect(rect)
  }

  func contentRect(_ rect: NSRect) -> NSRect {
    let box = NSRect(
      x: rect.minX + edges.left, y: rect.minY + edges.top,
      width: max(0, rect.width - edges.left - edges.right),
      height: max(0, rect.height - edges.top - edges.bottom))
    if isBezeled || isBordered { return box }
    let scale = controlView.map { macRasterScale($0, $0.window?.backingScaleFactor ?? 2.0) } ?? 2.0
    let height = cellSize(forBounds: NSRect(x: 0, y: 0, width: max(1, box.width), height: 1000))
      .height
    let y = ((box.midY - height / 2) * scale).rounded() / scale
    return NSRect(
      x: box.minX, y: max(box.minY, y), width: box.width, height: min(height, box.height))
  }
}

final class SceneTextField: NSTextField, NSTextFieldDelegate, MacBorderSurface, MacSingleLine {
  var edgeLayers: MacBorderLayers?

  override func layout() {
    super.layout()
    edgeLayers?.layout(self)
    alignMacEditor()
  }

  let nodeId: UInt32
  let selectionWatch = MacFieldSelection()
  weak var host: SessionView?
  var writingValue = false
  var leavingFocus = false
  var pendingValue: String?
  var lastAuthoredValue = ""
  fileprivate var interruptedSelection: NSRange?

  // AppKit can detach the shared editor when a field is disabled or its page is hidden.
  override var isEnabled: Bool {
    willSet {
      if !newValue && isEnabled { saveInterruptedEdit() }
    }
  }

  func saveInterruptedEdit() {
    guard let editor = activeEditor, !editor.hasMarkedText() else { return }
    let range = editor.selectedRange()
    validateEditing()
    interruptedSelection = range
  }

  var changeOnly = false
  var fieldHints: MacFieldHints? {
    didSet {
      MacWritingSettings(fieldHints).apply(
        to: activeEditor, replacing: MacWritingSettings(oldValue))
    }
  }

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    installLineCell(MacLineCell(textCell: ""))
    lineBreakMode = .byTruncatingTail
    focusRingType = .default
    delegate = self
  }

  required init?(coder: NSCoder) { preconditionFailure("create SceneTextField programmatically") }

  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    if window?.keyViewSelectionDirection == .directSelection {
      activeEditor?.restoreSavedRange(interruptedSelection)
    }
    interruptedSelection = nil
    lineFocused()
    return true
  }

  func controlTextDidBeginEditing(_ obj: Notification) {
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
  }
  func controlTextDidChange(_ obj: Notification) { lineChanged() }
  func controlTextDidEndEditing(_ obj: Notification) { lineEnded() }
  func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
    handleLineCommand(sel, in: textView)
  }
}

@MainActor protocol MacSingleLine: MacTextDraft where Self: NSTextField {
  var leavingFocus: Bool { get set }
}

extension MacSingleLine {
  func lineFocused() {
    selectionWatch.focus(host, nodeId, self, activeEditor)
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
  }

  var draftText: String { activeEditor?.string ?? stringValue }

  var activeEditor: NSTextView? {
    leavingFocus ? nil : (currentEditor() as? NSTextView)
  }

  var isComposing: Bool {
    activeEditor?.hasMarkedText() == true
  }

  func applyControlledValue(_ value: String) {
    guard acceptValue(value, isComposing: isComposing) else { return }
    (self as? SceneTextField)?.interruptedSelection = nil
    guard !macSameUTF8(draftText, value) else { return }
    selectionWatch.reset()
    writingValue = true
    if let editor = activeEditor {
      let selection = editor.selectedRange()
      editor.string = value
      editor.restoreSelection(selection)
    } else {
      stringValue = value
    }
    writingValue = false
  }

  func lineChanged() {
    guard !writingValue, !isComposing else { return }
    // A committed edit supersedes any app value deferred during composition.
    pendingValue = nil
    publishDraftChange()
  }

  func lineEnded() {
    if let editor = currentEditor() as? NSTextView, editor.hasMarkedText() {
      writingValue = true
      editor.finishMacComposition()
      writingValue = false
    }
    leavingFocus = true
    let finalText = stringValue
    leavingFocus = false
    finishDraft(finalText)
  }
}

@MainActor final class MacFieldViews {
  var scroll: SceneTextAreaScroll?
  var recipients: AnyObject?
}

extension SessionView {
  var fieldViews: MacFieldViews {
    if let views = fieldStorage as? MacFieldViews { return views }
    let views = MacFieldViews()
    fieldStorage = views
    return views
  }
}

/// Multiline `textarea` backed by `NSScrollView` + `NSTextView` on TextKit 2 (never overrides
/// `draw(_:)`) with its own per-editor `UndoManager` and explicit `undo:`/`redo:` (`Exact2 Trap 14`).
class SceneTextAreaView: NSTextView {
  func sourceForSelection(_ selection: inout NSRange) -> String { string }
  func editorRange(forSourceRange range: NSRange) -> NSRange? { range }

  func sourceForInsertion(at index: Int) -> (String, Int) {
    var caret = NSRange(location: index, length: 0)
    return (sourceForSelection(&caret), caret.location)
  }

  var editSource: String {
    get { string }
    set { string = newValue }
  }

  let nodeId: UInt32
  let selectionWatch = MacFieldSelection()
  weak var host: SessionView?
  let editorUndo = UndoManager()
  var formatting: (any SceneAreaFormatting)?
  // NSTextView can report the font and color of a hidden Markdown delimiter.
  var authoredStyle: (font: NSFont, color: NSColor)?
  var writingValue = false
  var pendingValue: String?
  var lastAuthoredValue: String = ""
  var changeOnly = false
  var placeholderField: NSTextField?
  private var placeholderCache: MacPlaceholderCache?
  private var contentEdges: NSEdgeInsets?

  func applyPlainStyle(_ face: NSFont, _ ink: NSColor) {
    if let authoredStyle, authoredStyle == (face, ink) { return }
    if authoredStyle?.font != face { font = face }
    if authoredStyle?.color != ink { textColor = ink }
    authoredStyle = (face, ink)
  }

  override var textContainerOrigin: NSPoint {
    guard let edges = contentEdges else { return super.textContainerOrigin }
    return NSPoint(x: edges.left, y: edges.top)
  }

  func applyContentBox(_ padding: NSEdgeInsets, in scroll: SceneTextAreaScroll) {
    let custom = scroll.borderType == .noBorder || !NSEdgeInsetsEqual(padding, NSEdgeInsets())
    var edges = padding
    creditEditorPadding(self, scroll.contentView.contentInsets, &edges)
    if contentEdges.map({ custom && NSEdgeInsetsEqual($0, edges) }) ?? !custom { return }
    contentEdges = custom ? edges : nil
    // TextKit tracks the available size with two equal insets. Use the
    // real left and top in textContainerOrigin for asymmetric padding.
    textContainer?.lineFragmentPadding = custom ? 0 : 5
    textContainerInset =
      custom
      ? NSSize(width: (edges.left + edges.right) / 2, height: (edges.top + edges.bottom) / 2)
      : NSSize(width: 6, height: 6)
    invalidateTextContainerOrigin()
    needsDisplay = true
    syncPlaceholderVisibility()
  }

  /// Construct on macOS 14+ TextKit 2 (`NSTextLayoutManager` + `NSTextContentStorage`, NEVER
  /// touching `.layoutManager` or overriding `draw(_:)`; `Exact2 Trap 12`).
  init(nodeId: UInt32, frame: NSRect) {
    self.nodeId = nodeId
    let textLayoutManager = NSTextLayoutManager()
    let textContentStorage = NSTextContentStorage()
    textContentStorage.addTextLayoutManager(textLayoutManager)
    let container = NSTextContainer(size: NSSize(width: max(1, frame.width), height: 10_000_000))
    container.widthTracksTextView = true
    textLayoutManager.textContainer = container
    super.init(frame: frame, textContainer: container)
    isRichText = false
    allowsUndo = true
    isEditable = true
    isSelectable = true
    drawsBackground = false
    textContainerInset = NSSize(width: 6, height: 6)
    isVerticallyResizable = true
    // AppKit otherwise caps the document at the clip height, hiding later lines.
    maxSize.height = container.size.height
    isHorizontallyResizable = false
    autoresizingMask = [.width]
  }

  func applyPlaceholder(_ text: String, colour: NSColor?) {
    guard !text.isEmpty else {
      if let placeholderField, placeholderCache != nil {
        placeholderCache = nil
        placeholderField.removeFromSuperview()
        placeholderField.stringValue = ""
      }
      return
    }
    let placeholderField = self.placeholderField ?? NSTextField(labelWithString: "")
    if self.placeholderField == nil {
      placeholderField.setAccessibilityElement(false)
      placeholderField.isHidden = true
      placeholderField.lineBreakMode = .byWordWrapping
      placeholderField.maximumNumberOfLines = 0
      self.placeholderField = placeholderField
    }
    let resolved =
      colour
      ?? ((superview != nil ? macViewIsDark(self) : (host?.isDarkAppearance ?? macViewIsDark(self)))
        ? macAreaDark : macAreaLight)
    let targetFont = authoredStyle?.font ?? font ?? .systemFont(ofSize: NSFont.systemFontSize)
    let key = MacPlaceholderCache(
      alignment: alignment, lineBreakMode: .byWordWrapping, color: resolved, font: targetFont,
      text: MacLabelText(value: text))
    if placeholderCache != key {
      if !macSameUTF8(placeholderField.stringValue, text) {
        placeholderField.stringValue = text
      }
      if placeholderField.textColor != resolved { placeholderField.textColor = resolved }
      if placeholderField.alignment != alignment { placeholderField.alignment = alignment }
      if placeholderField.font != targetFont { placeholderField.font = targetFont }
      placeholderCache = key
    }
    syncPlaceholderVisibility()
  }

  func syncPlaceholderVisibility() {
    guard let placeholderField, placeholderCache != nil else { return }
    let show = utf16TextLength == 0
    if show && placeholderField.superview == nil { addSubview(placeholderField) }
    if placeholderField.isHidden != !show { placeholderField.isHidden = !show }
    guard show else { return }
    let padX = textContainerOrigin.x + (textContainer?.lineFragmentPadding ?? 5)
    let padY = textContainerOrigin.y
    // Use enclosing clip view width when `NSTextView` itself hasn't grown yet so placeholder
    // text never collapses to 20pt wide during first-frame or empty-state transitions (`Wave 2 B4`).
    let hostSize = enclosingScrollView?.contentView.bounds.size ?? bounds.size
    let availW = max(0, max(bounds.width, hostSize.width) - padX - (contentEdges?.right ?? padX))
    let availH = max(
      0, max(bounds.height, hostSize.height) - padY - (contentEdges?.bottom ?? padY))
    let targetFrame = NSRect(x: padX, y: padY, width: availW, height: availH)
    if placeholderField.frame != targetFrame { placeholderField.frame = targetFrame }
  }

  override func layout() {
    super.layout()
    syncPlaceholderVisibility()
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneTextAreaView programmatically")
  }

  override var undoManager: UndoManager? { editorUndo }

  private var acceptsHistory: Bool { isEditable && !hasMarkedText() && !writingValue }

  // Use the same responder action as Paste and Match Style. A window can
  // ask every child about an equivalent, including editors in other panes.
  private func ownsShortcut(_ event: NSEvent) -> Bool {
    guard let window, window.firstResponder === self else { return false }
    return (NSApp.keyWindow == nil || NSApp.keyWindow === window)
      && (event.window == nil || event.window === window) && acceptsHistory
  }

  private func plainPaste(_ event: NSEvent, _ modifiers: NSEvent.ModifierFlags) -> Bool {
    guard modifiers == [.command, .shift],
      let key = event.charactersIgnoringModifiers, key == "v" || key == "V", ownsShortcut(event)
    else { return false }
    pasteAsPlainText(nil)
    return true
  }

  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    let modifiers = event.modifierFlags.intersection([.command, .shift, .option, .control])
    guard modifiers == .command || modifiers == [.command, .shift] else {
      return super.performKeyEquivalent(with: event)
    }
    if plainPaste(event, modifiers) { return true }
    let key = event.charactersIgnoringModifiers
    let history = key == "z" || key == "Z"
    if !history && formatting == nil { return super.performKeyEquivalent(with: event) }
    guard ownsShortcut(event) else { return false }
    if history { return applyHistory(redo: modifiers.contains(.shift)) }
    return formatting?.handle(event) == true || super.performKeyEquivalent(with: event)
  }

  override func keyDown(with event: NSEvent) {
    let modifiers = event.modifierFlags.intersection([.command, .shift, .option, .control])
    if plainPaste(event, modifiers) { return }
    if event.keyCode == 48 && (modifiers == .control || modifiers == [.control, .shift]) {
      modifiers.contains(.shift)
        ? window?.selectKeyView(preceding: self) : window?.selectKeyView(following: self)
      return
    }
    super.keyDown(with: event)
  }

  @discardableResult
  private func applyHistory(redo: Bool) -> Bool {
    guard acceptsHistory, redo ? editorUndo.canRedo : editorUndo.canUndo else { return false }
    // TextKit can mutate the storage without calling didChangeText. Publish once either way.
    writingValue = true
    if redo { editorUndo.redo() } else { editorUndo.undo() }
    writingValue = false
    syncPlaceholderVisibility()
    publishEdit()
    selectionWatch.selectionChanged()
    return true
  }

  @objc func undo(_ sender: Any?) { applyHistory(redo: false) }
  @objc func redo(_ sender: Any?) { applyHistory(redo: true) }

  override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
    if item.action == #selector(undo(_:)) { return acceptsHistory && editorUndo.canUndo }
    if item.action == #selector(redo(_:)) { return acceptsHistory && editorUndo.canRedo }
    return super.validateUserInterfaceItem(item)
  }

  func applyControlledValue(_ value: String) {
    guard acceptValue(value, isComposing: hasMarkedText()) else { return }
    if macSameUTF8(editSource, value) { return syncPlaceholderVisibility() }
    let prev = selectedRange()
    // A reused editor can now represent a different note. A normal edit echo returned above.
    breakUndoCoalescing()
    editorUndo.removeAllActions()
    writingValue = true
    editSource = value
    selectionWatch.reset()
    restoreSelection(prev)
    writingValue = false
    syncPlaceholderVisibility()
    formatting?.refresh()
  }

  override func didChangeText() {
    super.didChangeText()
    syncPlaceholderVisibility()
    guard !writingValue, !hasMarkedText() else { return }
    publishEdit()
  }

  private func publishEdit() {
    formatting?.refresh()
    pendingValue = nil
    publishDraftChange()
  }

  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    formatting?.refresh()
    selectionWatch.focus(host, nodeId, enclosingScrollView ?? self, self)
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
    return true
  }

  override func resignFirstResponder() -> Bool {
    // Unmarking can call didChangeText inside the responder transition. Deliver
    // the final value once, after AppKit accepts the blur.
    let composing = hasMarkedText()
    if composing {
      writingValue = true
      finishMacComposition()
      writingValue = false
    }
    guard super.resignFirstResponder() else { return false }
    formatting?.refresh()
    finishDraft(changeOnly || composing ? editSource : nil)
    return true
  }
}

@MainActor protocol SceneAreaFormatting: NSTextViewDelegate {
  func refresh()
  func handle(_ event: NSEvent) -> Bool
}

extension NSTextView {
  fileprivate var utf16TextLength: Int {
    (textContentStorage?.textStorage ?? textStorage)?.length ?? string.utf16.count
  }

  func restoreSavedRange(_ range: NSRange?) {
    guard let range, !hasMarkedText(), NSMaxRange(range) <= utf16TextLength else { return }
    setSelectedRange(range)
  }

  func restoreSelection(_ range: NSRange) {
    let length = utf16TextLength
    setSelectedRange(NSRange(min(range.location, length)..<min(NSMaxRange(range), length)))
  }

  func finishMacComposition() {
    // Release the input method's candidate before confirming the editor's
    // marked range. The input context can finish the edit itself.
    inputContext?.discardMarkedText()
    if hasMarkedText() { unmarkText() }
  }
}

private func creditEditorPadding(_: some NSTextView, _: NSEdgeInsets, _: inout NSEdgeInsets) {}

final class SceneTextAreaScroll: NSScrollView, MacBorderSurface {
  var edgeLayers: MacBorderLayers?
  // Mounted scroll views always have a document. AppKit can still ask
  // about layout and accessibility while the empty shell is parked.
  var textArea: SceneTextAreaView { documentView as! SceneTextAreaView }
  private var sparePlaceholder: NSTextField?

  override func isAccessibilityElement() -> Bool {
    documentView?.isAccessibilityElement() == true && super.isAccessibilityElement()
  }

  override func accessibilityChildren() -> [Any]? {
    documentView?.isAccessibilityElement() == true ? super.accessibilityChildren() : []
  }

  var writingSettings: MacWritingSettings? {
    didSet { writingSettings?.apply(to: textArea, replacing: oldValue) }
  }

  static func mount(_ id: UInt32, in host: SessionView) -> (NSView, Bool) {
    let views = host.fieldViews
    let parked = views.scroll
    views.scroll = nil
    parked?.prepareForReuse()
    let scroll = parked ?? SceneTextAreaScroll(frame: .zero)
    let editor = MacAreaView(nodeId: id, frame: .zero)
    editor.host = host
    editor.placeholderField = scroll.sparePlaceholder
    scroll.sparePlaceholder = nil
    scroll.documentView = editor
    scroll.contentView.scroll(to: .zero)
    scroll.needsLayout = true
    return (scroll, parked != nil)
  }

  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    drawsBackground = true
    backgroundColor = .textBackgroundColor
    borderType = .bezelBorder
    hasVerticalScroller = true
    autohidesScrollers = true
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneTextAreaScroll programmatically")
  }

  // TextKit reflows the document on resize, but can leave the insertion
  // point outside the clip. Follow it only if the reader could see it.
  override func setFrameSize(_ newSize: NSSize) {
    guard newSize.width != frame.width || newSize.height < frame.height,
      let window, let editor = documentView as? SceneTextAreaView,
      window.firstResponder === editor, editor.selectedRange().length == 0
    else { return super.setFrameSize(newSize) }
    let caret = editor.selectedRange()
    let rect = editor.firstRect(forCharacterRange: caret, actualRange: nil)
    let local = editor.convert(window.convertFromScreen(rect), from: nil)
    let visible = documentVisibleRect
    super.setFrameSize(newSize)
    if rect.height > 0, local.minY >= visible.minY, local.maxY <= visible.maxY,
      editor.selectedRange() == caret
    {
      editor.scrollRangeToVisible(caret)
    }
  }

  // A pending spelling check can outlive the editor. A temporary
  // detachment during reparenting keeps the same mounted field.
  override func viewDidMoveToSuperview() {
    super.viewDidMoveToSuperview()
    guard superview == nil, let editor = documentView as? SceneTextAreaView,
      let host = editor.host, host.views[editor.nodeId] !== self
    else { return }
    if editor.isContinuousSpellCheckingEnabled { editor.isContinuousSpellCheckingEnabled = false }
    editor.host = nil
    sparePlaceholder = editor.placeholderField
    editor.placeholderField = nil
    sparePlaceholder?.removeFromSuperview()
    sparePlaceholder?.stringValue = ""
    documentView = nil
    writingSettings = nil
    nextKeyView = nil
    appearance = nil
    setAccessibilityIdentifier("")
    if host.session != nil { host.fieldViews.scroll = self }
  }

  override func layout() {
    // AppKit can grow the bottom inset without moving a reader already at the end.
    let clip = contentView
    let prior = clip.contentInsets
    let visible = clip.bounds
    super.layout()
    edgeLayers?.layout(self)
    guard let textArea = documentView as? SceneTextAreaView else { return }
    if !NSEdgeInsetsEqual(clip.contentInsets, prior), let snapshot = textArea.host?.snapshot {
      textArea.applyContentBox(macFieldInsets(snapshot, textArea.nodeId), in: self)
    }
    if clip.contentInsets.bottom > prior.bottom, visible.minY > -prior.top,
      abs(visible.maxY - prior.bottom - clip.documentRect.maxY)
        < clip.convertFromBacking(NSSize(width: 1, height: 1)).height
    {
      textArea.scroll(NSPoint(x: clip.bounds.minX, y: clip.documentRect.maxY))
    }
    var size = clip.bounds.size
    size.height -= clip.contentInsets.top + clip.contentInsets.bottom
    if size.width > 0 {
      let minimum = NSSize(width: 0, height: size.height)
      if size.height > 0, textArea.minSize != minimum { textArea.minSize = minimum }
      let target = NSSize(width: size.width, height: max(size.height, textArea.frame.height))
      if textArea.frame.size != target { textArea.setFrameSize(target) }
    }
    textArea.syncPlaceholderVisibility()
  }
}

final class SceneSecureTextField: NSSecureTextField, NSTextFieldDelegate, MacBorderSurface,
  MacSingleLine
{
  var edgeLayers: MacBorderLayers?

  override func layout() {
    super.layout()
    edgeLayers?.layout(self)
    alignMacEditor()
  }

  let nodeId: UInt32
  let selectionWatch = MacFieldSelection()
  weak var host: SessionView?
  var writingValue = false
  var leavingFocus = false
  var pendingValue: String?
  var lastAuthoredValue: String = ""
  var changeOnly = false

  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame)
    installLineCell(SceneSecureTextFieldCell(textCell: ""))
    delegate = self
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create SceneSecureTextField programmatically")
  }

  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    lineFocused()
    return true
  }

  func controlTextDidBeginEditing(_ obj: Notification) {
    host?.deliverFieldFocus(nodeId: nodeId, focused: true)
  }
  func controlTextDidChange(_ obj: Notification) { lineChanged() }
  func controlTextDidEndEditing(_ obj: Notification) { lineEnded() }
  func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
    handleLineCommand(sel, in: textView)
  }
}

@MainActor protocol MacDraftEditor: AnyObject {
  var nodeId: UInt32 { get }
  var changeOnly: Bool { get set }
  func applyControlledValue(_ value: String)
  func commitDraft(to host: SessionView, id: UInt32) -> Bool
}

@MainActor protocol MacTextDraft: MacDraftEditor {
  var writingValue: Bool { get set }
  var pendingValue: String? { get set }
  var selectionWatch: MacFieldSelection { get }
  var lastAuthoredValue: String { get set }
  var draftText: String { get }
  var host: SessionView? { get }
}

extension MacTextDraft {
  func acceptValue(_ value: String, isComposing: Bool) -> Bool {
    let changed = !macSameUTF8(value, lastAuthoredValue)
    pendingValue = isComposing && changed ? value : nil
    if isComposing || !changed { return false }
    lastAuthoredValue = value
    return true
  }

  func finishDraft(_ text: @autoclosure () -> String?) {
    if let pending = pendingValue {
      applyControlledValue(pending)
    } else if let text = text(), let host {
      _ = commitDraft(text, to: host, id: nodeId)
    }
    selectionWatch.refresh()
    host?.noteFieldBlur(nodeId)
  }

  func commitDraft(to host: SessionView, id: UInt32) -> Bool {
    commitDraft(draftText, to: host, id: id)
  }

  private func commitDraft(_ value: String, to host: SessionView, id: UInt32) -> Bool {
    let previous = lastAuthoredValue
    guard host.readsField(id), !macSameUTF8(value, previous) else { return true }
    lastAuthoredValue = value
    if host.deliverFieldText(nodeId: id, value: value) { return true }
    lastAuthoredValue = previous
    return false
  }

  func handleLineCommand(_ sel: Selector, in editor: NSTextView) -> Bool {
    host?.prepareFieldTraversal(sel, editor: editor)
    if sel != #selector(NSResponder.insertNewline(_:)) || editor.hasMarkedText() { return false }
    host?.deliverFieldSubmit(nodeId: nodeId)
    return true
  }

  func publishDraftChange() {
    // A style refresh needs the last committed value to recognize an unchanged binding.
    guard !changeOnly else { return }
    let value = draftText
    lastAuthoredValue = value
    host?.deliverFieldText(nodeId: nodeId, value: value)
  }
}

extension SceneTextAreaView: MacTextDraft {
  var draftText: String { editSource }
}

extension SessionView {
  // AppKit tests nextValidKeyView before it asks the window to move focus.
  func prepareFieldTraversal(_ command: Selector, editor: NSTextView) {
    guard
      command == #selector(NSResponder.insertTab(_:))
        || command == #selector(NSResponder.insertBacktab(_:)), !editor.hasMarkedText()
    else { return }
    rebuildKeyViewLoopIfNeeded()
  }

  func deliverFieldFocus(nodeId: UInt32, focused: Bool) {
    if focused {
      syncAppCaret(self, field: nodeId)
      flushPendingFocusOut()
    }
    deliverMacNodeFocus(nodeId, focused: focused)
  }

  // An edit no handler reads stays a native draft. Recording it as authored would let the
  // next style refresh write the scene's unchanged value over it.
  func readsField(_ id: UInt32) -> Bool {
    snapshot?.node(id).map { macFieldHasReader($0.flags) } ?? true
  }

  @discardableResult
  func deliverFieldText(nodeId: UInt32, value: String) -> Bool {
    flushPendingFocusOut()
    guard let session, let snapshot, let node = snapshot.node(nodeId),
      acceptsMacEditor(node, snapshot)
    else { return false }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: nodeId, generation: node.generation)
    guard postAppText(session, target, value, snapshot) else { return false }
    take()
    return true
  }

  // AppKit can still own a draft when a command, submit or workspace close arrives.
  func commitActiveFieldDraft(for target: UInt32? = nil) -> Bool {
    guard !macWorkspaceComposing(self) else { return false }
    guard let id = activeFocusedMacNodeId(), target == nil || target == id,
      let view = appSearchField(self, id) ?? views[id],
      let editor = ((view as? SceneTextAreaScroll)?.textArea ?? view) as? MacDraftEditor,
      editor.changeOnly
    else { return true }
    return editor.commitDraft(to: self, id: id)
  }

  @discardableResult func deliverFieldSubmit(nodeId: UInt32) -> Bool {
    flushPendingFocusOut()
    // Committing can replace the field. Only submit to the original generation. An installed
    // receiver can accept a post to a target it later drops, so check what it reads first.
    guard let generation = snapshot?.node(nodeId)?.generation,
      commitActiveFieldDraft(for: nodeId),
      let session, let snapshot, let node = snapshot.node(nodeId), node.generation == generation,
      node.flags & SceneFlag.fieldSubmit != 0, acceptsMacEditor(node, snapshot),
      snapshot.acceptsTarget(nodeId, generation: generation)
    else { return false }
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: nodeId, generation: node.generation)
    guard postAppFieldSubmit(session, target, snapshot) else { return false }
    activateNativeModules(self)
    take()
    return true
  }

  func noteFieldBlur(_ nodeId: UInt32) {
    guard fieldFocus?.node == nodeId, fieldFocus?.ending == false else { return }
    fieldFocus?.ending = true
    // AppKit can end editing inside a responder change. A subsequent input
    // flushes this first. Without another input, blur still needs a turn.
    DispatchQueue.main.async { [weak self] in self?.flushPendingFocusOut() }
  }
}

@MainActor func prepareAppFieldPress(_ host: SessionView, _ valid: () -> Bool) -> Bool {
  guard macInputWindow(host)?.firstResponder is NSTextView else { return true }
  if finishAppFieldComposition(host), !valid() { return false }
  return host.commitActiveFieldDraft() && valid()
}

@MainActor func finishAppFieldComposition(_ host: SessionView) -> Bool {
  guard let editor = macInputWindow(host)?.firstResponder as? NSTextView,
    editor.hasMarkedText(), let id = host.activeFocusedMacNodeId(),
    let view = appSearchField(host, id) ?? host.views[id], macFieldNodeId(view) == id
  else { return false }
  editor.finishMacComposition()
  return true
}

/// AppKit installs one shared NSTextView while editing single-line fields. The first
/// responder covers both that editor and a multiline field without scanning any views.
func macWorkspaceComposing(_ host: SessionView) -> Bool {
  (macInputWindow(host)?.firstResponder as? NSTextView)?.hasMarkedText() == true
}
