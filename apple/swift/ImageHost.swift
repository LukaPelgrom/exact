import UIKit

extension SessionView {
  #if CANVAS
    func currentImageSource(_ snapshot: Snapshot, _ id: UInt32) -> String {
      stringBytes {
        exact_snapshot_side_text(snapshot.raw, SceneTable.imagesource.rawValue, UInt64(id), $0)
      }
    }

    func flushCanvasImageSizes() {
      if !pendingImageSizes.isEmpty { reportImageSizes() }
    }
  #else
    func currentImageSource(_ snapshot: Snapshot, _ id: UInt32) -> String {
      stringBytes { exact_images_snapshot_source(snapshot.raw, id, $0) }
    }
  #endif

  func refreshImages() {
    imageLoader.landing = nil
    for id in views.keys { imageFace(id) }
  }

  func currentImage(
    _ id: UInt32, _ generation: UInt32, _ source: String, _ kind: UInt32?
  ) -> Snapshot? {
    guard let snapshot, snapshot.node(id)?.generation == generation,
      currentImageSource(snapshot, id) == source
    else { return nil }
    let row: ExactSceneImageSource? = snapshot.row(id, .imagesource)
    return row?.kind == kind ? snapshot : nil
  }

  func queueImageSize(
    _ session: UInt64, _ revision: UInt64, _ id: UInt32, _ generation: UInt32,
    _ source: String, _ size: CGSize?, buttonFace: Bool = false
  ) {
    let record = ExactSceneNaturalImageSize(
      session: session, revision: revision, node: id, generation: generation,
      width: Float(size?.width ?? 0), height: Float(size?.height ?? 0), source_offset: 0,
      source_count: 0)
    pendingImageSizes[id] = (record, source)
    // Skip re-arming synchronous flush mid-flush; DispatchQueue.main.async still delivers it
    if buttonFace && !flushingButtonFaceSizes { buttonFaceSizePending = true }
    guard !imageSizePosted else { return }
    imageSizePosted = true
    DispatchQueue.main.async { [weak self] in self?.reportImageSizes() }
  }

  func reportButtonFaceSize(_ node: UInt32, _ gen: UInt32, _ source: String, _ size: CGSize?) {
    guard let snapshot else { return }
    let h = snapshot.header
    if let size {
      return queueImageSize(h.session, h.revision, node, gen, source, size, buttonFace: true)
    }
    guard snapshot.node(node)?.generation == gen else { return }
    let current = currentImageSource(snapshot, node)
    let isSymbol = (snapshot.row(node, .imagesource) as ExactSceneImageSource?)?.kind == 2
    if current.isEmpty || isSymbol {
      queueImageSize(h.session, h.revision, node, gen, current, .zero, buttonFace: true)
    }
  }

  func flushButtonFaceSizes() -> Bool {
    // Leave a nested flush to the posted report, which still delivers it
    guard buttonFaceSizePending, !flushingButtonFaceSizes, !pendingImageSizes.isEmpty else {
      buttonFaceSizePending = false
      return false
    }
    buttonFaceSizePending = false
    flushingButtonFaceSizes = true
    defer { flushingButtonFaceSizes = false }
    reportImageSizes()
    return true
  }

  func scheduleImagePriorityRebalance() {
    guard !imageLoader.priorityRebalancePending else { return }
    var hasDeferred: Bool {
      views.values.contains { ($0 as? SceneImageView)?.hasDeferredLazyLoad == true }
    }
    guard !imageLoader.flights.isEmpty || hasDeferred else { return }
    imageLoader.priorityRebalancePending = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.imageLoader.priorityRebalancePending = false
      let port = self.contentRect
      for case let view as SceneImageView in self.views.values
      where view.hasActiveImageInterest || view.hasDeferredLazyLoad {
        let frame = view.window != nil ? view.convert(view.bounds, to: self) : view.frame
        view.setImagePriority(
          classifyImagePriority(frame: frame, contentRect: port, inWindow: view.window != nil))
      }
    }
  }

  func resetRecycledImage(_ id: UInt32, _ view: UIView) {
    pendingImageSizes.removeValue(forKey: id)
    resetImageLoadHook(self, id)
    (view as? SceneImageView)?.resetRecycledImage()
  }

  func buttonSymbolEntry(
    _ snapshot: Snapshot, _ ids: inout [UInt32]
  ) -> (UInt32, String, ExactSceneImageStyle?)? {
    for index in ids.indices.dropFirst() {
      let id = ids[index]
      guard (snapshot.row(id, .imagesource) as ExactSceneImageSource?)?.kind == 2 else { continue }
      // An unavailable symbol still owns its font. Keep it out of the title.
      ids.remove(at: index)
      return (id, currentImageSource(snapshot, id), snapshot.row(id, .imagestyle))
    }
    return nil
  }

  /// Returns the base symbol image and an optional monochrome tint color kept separate so
  /// configured buttons can apply `imageColorTransformer` on non-glass styles and preserve
  /// template vibrancy when untinted (`LLP 1069.011.001`).
  func styledButtonSymbolParts(
    _ source: String, _ style: ExactSceneImageStyle?
  ) -> (image: UIImage, tint: UIColor?)? {
    guard let symbol = symbolImage(source) else { return nil }
    let tint = imageTint(style)
    if let paint = symbolPaint(style, tint),
      let configured = symbol.applyingSymbolConfiguration(paint)
    {
      return (configured, nil)
    }
    return (symbol, tint)
  }

  func styledButtonSymbol(_ source: String, _ style: ExactSceneImageStyle?) -> UIImage? {
    guard let (symbol, tint) = styledButtonSymbolParts(source, style) else { return nil }
    return tint.map { symbol.withTintColor($0, renderingMode: .alwaysOriginal) } ?? symbol
  }

  func buttonSymbol(_ snapshot: Snapshot, _ ids: inout [UInt32]) -> (UInt32, UIImage)? {
    guard let (id, source, style) = buttonSymbolEntry(snapshot, &ids) else { return nil }
    return styledButtonSymbol(source, style).map { (id, $0) }
  }

  private func imageTint(_ style: ExactSceneImageStyle?) -> UIColor? {
    if let ink = symbolForeground(style) { return ink }
    guard let style, style.tint == 1 else { return nil }
    #if COLOUR_SCOPES
      return packedControlColour(style.light, style.dark)
    #else
      let n = traitCollection.userInterfaceStyle == .dark ? style.dark : style.light
      return UIColor(
        red: CGFloat(n >> 24 & 255) / 255, green: CGFloat(n >> 16 & 255) / 255,
        blue: CGFloat(n >> 8 & 255) / 255, alpha: CGFloat(n & 255) / 255)
    #endif
  }

  private func symbolFont(_ id: UInt32, _ snapshot: Snapshot) -> UIFont? {
    if snapshot.font(id) == nil {
      let style: ExactSceneTextStyle? = snapshot.row(id, .textstyle)
      if (style?.weight ?? 0) == 0 { return nil }
    }
    return platformFont(id)
  }

  func imageFace(_ id: UInt32) {
    guard let snapshot = snapshot, let n = snapshot.node(id),
      let view = views[id] as? SceneImageView
    else { return }
    let row: ExactSceneImageSource? = snapshot.row(id, .imagesource)
    #if DEVELOPMENT
      configuredImages.append(id)
    #endif
    configureImageMountProbe(view)
    let source = row == nil ? "" : currentImageSource(snapshot, id)
    let style: ExactSceneImageStyle? = snapshot.row(id, .imagestyle)
    let tint = imageTint(style)
    #if !CANVAS
      let revision = snapshot.header.revision
    #endif
    let frame = row?.kind == 0 ? snapshot.pixelRect(n.frame, in: snapshot.parent(id)) : n.frame
    let initialSize =
      (view.superview == nil || view.recycledImage || (n.frame.width > 0 && n.frame.height > 0))
      ? frame.size : nil
    let lazy = n.flags & SceneFlag.imageLazy != 0
    var projected: CGRect?
    // A jump can mount a row before its recycled view moves to its new parent.
    if !lazy && row?.kind == 0 && (view.window == nil || view.recycledImage),
      let landing = imageLoader.landing, landing.window != nil, !landing.bounds.isEmpty,
      view.transform.isIdentity, landing.bounds == imageLoader.landingBounds
    {
      var offset = n.frame
      var next = snapshot.parent(id)
      while let key = UInt32(exactly: next), let ancestor = snapshot.node(key) {
        let container = views[key]
        if container === landing {
          projected = landing.convert(offset, to: self)
          break
        }
        if container is UIScrollView || container?.transform.isIdentity == false { break }
        offset = offset.offsetBy(dx: CGFloat(ancestor.x), dy: CGFloat(ancestor.y))
        next = snapshot.parent(key)
      }
    }
    view.recycledImage = false
    let rect = projected ?? (view.window != nil ? view.convert(view.bounds, to: self) : n.frame)
    let rank = classifyImagePriority(frame: rect, contentRect: contentRect, inWindow: true)
    view.setImagePriority(lazy || rank == .visible ? rank : .lookahead)
    syncImageLoadSourceHook(self, id, n.generation, row?.kind ?? 0, source)
    let paint = row?.kind == 2 ? symbolPaint(style, tint) : nil
    if row?.kind == 2, let list = listSymbolConfiguration(snapshot, id) {
      view.listSymbol = true
      view.preferredSymbolConfiguration = paint.map { list.applying($0) } ?? list
    } else {
      view.listSymbol = false
      view.preferredSymbolConfiguration = paint
    }
    view.imageEdges = style?.extend ?? 0
    #if VECTORS
      view.templateCatalogue = vectorCatalogue
    #endif
    view.configure(
      source: source, kind: row?.kind ?? 0, fit: style?.fit ?? 0, tint: tint,
      label: snapshot.name(id), loader: imageLoader, initialSize: initialSize, lazy: lazy,
      symbolFont: row?.kind == 2 ? symbolFont(id, snapshot) : nil
    ) { [weak self, weak view] size in
      guard let self = self, let view = view, self.views[id] === view else { return }
      // Clearing a source can reset intrinsic size. A nonempty source
      // that failed to decode has no size to publish.
      if size == nil && !source.isEmpty {
        notifyImageFailedHook(self, id, n.generation, view.loadedKind, source, view)
        return
      }
      #if CANVAS
        guard let applied = self.currentImage(id, n.generation, source, row?.kind) else { return }
        let (session, revision) = (applied.header.session, applied.header.revision)
      #else
        let session = snapshot.header.session
      #endif
      self.queueImageSize(session, revision, id, n.generation, source, size)
      if let size, size.width > 0, size.height > 0 {
        refreshChromeImage(self, id, n.generation)
        notifyImageLoadedHook(self, id, n.generation, view.loadedKind, source, view)
      }
    }
  }
  #if RESIDENT
    func releaseHeldImageReport() -> String? {
      guard let (held, source) = heldImageReport else { return nil }
      heldImageReport = nil
      var record = held
      record.session = 0
      pendingImageSizes[record.node] = (record, source)
      var refusal: String?
      reportImageSizes { refusal = $0 }
      return refusal
    }
  #endif
  private func reportImageSizes(onRefusal: (String) -> Void = { _ in }) {
    imageSizePosted = false
    buttonFaceSizePending = false
    #if CANVAS
      guard acknowledgement == nil, let snapshot else { return }
    #endif
    let pending = pendingImageSizes
    pendingImageSizes.removeAll()
    guard let session = session, !pending.isEmpty else { return }
    var arena: [UInt8] = []
    var records: [ExactSceneNaturalImageSize] = []
    for (record, source) in pending.values {
      var r = record
      r.source_offset = UInt32(arena.count)
      r.source_count = UInt32(source.utf8.count)
      arena.append(contentsOf: source.utf8)
      records.append(r)
    }
    let accepted = records.withUnsafeBufferPointer { rows in
      arena.withUnsafeBufferPointer { bytes in
        #if CANVAS
          exact_canvas_image_sizes(
            session, snapshot.raw, rows.baseAddress, rows.count, bytes.baseAddress, bytes.count)
        #else
          exact_images_sizes(session, rows.baseAddress, rows.count, bytes.baseAddress, bytes.count)
        #endif
      }
    }
    if !accepted {
      let error = sessionError()
      refuse(error)
      onRefusal(error)
    }
    take()
  }
}

@MainActor func syncImageLoadSourceHook(
  _: some UIView, _: UInt32, _: UInt32, _: UInt32, _: String
) {}
@MainActor func notifyImageLoadedHook(
  _: some UIView, _: UInt32, _: UInt32, _: UInt32, _: String, _: UIView?
) {}
@MainActor func notifyImageFailedHook(
  _: some UIView, _: UInt32, _: UInt32, _: UInt32, _: String, _: UIView?
) {}
@MainActor private func refreshChromeImage(_: some UIView, _: UInt32, _: UInt32) {}
@MainActor private func resetImageLoadHook(_: some UIView, _: UInt32) {}

private func symbolPaint<T>(_ style: T?, _ tint: UIColor?) -> UIImage
  .SymbolConfiguration?
{ nil }
private func symbolForeground<T>(_ style: T?) -> UIColor? { nil }
