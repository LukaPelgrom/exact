extension SceneTextAreaView {
  // Layout already owns the frame. TextKit owns the document and scrolls
  // inside it when the author limits the available height.
  func applyGrowingEditor(_ style: ExactSceneTextStyle?) {
    // AppKit initially caps the document at the clip height, even when
    // vertically resizable. Let TextKit scroll through the full document.
    if let container = textContainer, maxSize.height < container.size.height {
      maxSize.height = container.size.height
    }
    guard !hasMarkedText(), formatting == nil else { return }
    defer { selectionWatch.refresh() }
    let height = style.flatMap { $0.line_height_set == 0 ? nil : CGFloat($0.line_height) } ?? 0
    let paragraph = NSMutableParagraphStyle()
    paragraph.minimumLineHeight = height
    paragraph.maximumLineHeight = height
    paragraph.alignment = alignment
    if defaultParagraphStyle != paragraph {
      defaultParagraphStyle = paragraph
    }
    if let storage = textStorage, storage.length > 0,
      storage.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle
        != paragraph
    {
      storage.addAttribute(
        .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: storage.length))
    }
    if typingAttributes[.paragraphStyle] as? NSParagraphStyle != paragraph {
      typingAttributes[.paragraphStyle] = paragraph
    }
    if let clip = enclosingScrollView?.contentView,
      bounds.height <= clip.bounds.height, clip.bounds.origin != .zero
    {
      clip.scroll(to: .zero)
    }
    if let prompt = placeholderField, prompt.superview != nil, !prompt.isHidden {
      let label = NSMutableAttributedString(attributedString: prompt.attributedStringValue)
      label.addAttribute(
        .paragraphStyle, value: paragraph, range: NSRange(location: 0, length: label.length))
      if prompt.attributedStringValue != label { prompt.attributedStringValue = label }
    }
  }
}
