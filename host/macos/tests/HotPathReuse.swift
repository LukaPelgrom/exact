func macButtonFaceSpec(_ snapshot: Snapshot, _ id: UInt32) -> MacButtonFaceSpec? {
  id == snapshot.accentButton ? MacButtonFaceSpec(style: .max) : nil
}

func macButtonBezel(_ style: UInt32) -> MacButtonFaceSpec.Bezel {
  style == .max ? .accent : .push
}

@MainActor func macApplyButtonAccent(_ face: MacButtonFace, _ accent: Bool, _ disabled: Bool) {
  face.applyAccent(accent, disabled: disabled)
}

struct MacFades {
  func compact(floor: Int) {}
  func retire(_ h: SessionView, _ s: Snapshot, _ r: [UInt32], _ w: Bool, _ c: (UInt32) -> Bool) {}
  func apply(_ h: SessionView, _ s: Snapshot, _ u: [UInt32]) {}
}

func syncMacSubtitles(_ host: SessionView, _ snapshot: Snapshot) {}
func trimMacDialogCaches(_ host: SessionView) {}
func trimMacWorkspaceCaches(_ host: SessionView) {}
func trimMacFontCaches(_ host: SessionView) {}
func trimMacImageCaches(_ host: SessionView) {}
func trimMacMaterialCaches(_ host: SessionView) {}

struct MacFieldMaterials {
  func compact(floor: Int) {}
  subscript(_ id: UInt32) -> NSView? { nil }
  func place(_ v: NSView, _ n: ExactSceneNode, _ s: Snapshot) {}
  func remove(_ id: UInt32) {}
}

@MainActor
private func checkLiveRecycleAndRetiredSubtreeLeaves() {
  let win = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 320, height: 240),
    styleMask: [.titled], backing: .buffered, defer: false)
  win.appearance = NSAppearance(named: .aqua)
  let host = SessionView(frame: NSRect(x: 0, y: 0, width: 320, height: 240))
  host.wantsLayer = true
  win.contentView = host
  win.orderBack(nil)
  host.session = Unmanaged.passUnretained(host).toOpaque()

  let rowPaint = ExactScenePaint(
    background_light: 0xFFFF_FFFF, background_dark: 0x1E29_3BFF,
    bottom: 1, bottom_light: 0xE2E8_F0FF, bottom_dark: 0x3341_55FF)
  let cardPaint = ExactScenePaint(
    background_light: 0xE0F2_FEFF, background_dark: 0x0C4A_6EFF,
    top: 1, right: 1, bottom: 1, left: 1,
    top_light: 0x7DD3_FCFF, right_light: 0x7DD3_FCFF, bottom_light: 0x7DD3_FCFF,
    left_light: 0x7DD3_FCFF,
    top_dark: 0x0284_C7FF, right_dark: 0x0284_C7FF, bottom_dark: 0x0284_C7FF,
    left_dark: 0x0284_C7FF,
    top_left_x: 6, top_left_y: 6, top_right_x: 6, top_right_y: 6,
    bottom_right_x: 6, bottom_right_y: 6, bottom_left_x: 6, bottom_left_y: 6)

  let box = SceneBoxView(nodeId: 10, frame: NSRect(x: 0, y: 0, width: 120, height: 40))
  box.paint = rowPaint
  box.needsDisplay = true
  host.addSubview(box)
  let beforeSame = captureRGBA(box)
  let borderLayerBefore = box.layer?.sublayers?.first
  precondition(borderLayerBefore != nil)
  box.setAccessibilityIdentifier("old-row")
  box.isDisabled = true
  box.listensHover = true
  box.resetForRecycle(newId: 11)
  precondition(box.nodeId == 11 && !box.isDisabled && !box.listensHover && box.axIdentifier.isEmpty)
  box.paint = rowPaint
  box.needsDisplay = true
  let afterSame = captureRGBA(box)
  precondition(beforeSame == afterSame, "live recycle changed pixels for identical paint")
  precondition(
    box.layer?.sublayers?.first === borderLayerBefore, "live recycle rebuilt unchanged border")
  box.resetForRecycle(newId: 12)
  box.paint = cardPaint
  box.needsDisplay = true
  let afterChanged = captureRGBA(box)
  precondition(afterChanged != beforeSame, "live recycle failed to repaint changed paint")
  let snap = Snapshot()
  snap.shadows.insert(12)
  snap.wire = layeredWire
  let face = box.fillLayer!
  let child = CALayer()
  box.layer!.addSublayer(child)
  host.shadows.sync(box, 12, snap, host)
  let layers = box.layer!.sublayers!
  precondition(layers.count == 4 && layers.first === face && layers.last === child)
  precondition(layers[1].shadowOffset.width == -3 && layers[2].shadowOffset.width == 1)
  let carrier = host.shadows.outerCarriers(for: 12)[0]
  carrier.removeFromSuperview()
  host.shadows.sync(box, 12, snap, host)
  precondition(carrier.superview === host, "a detached sibling must be reattached")
  snap.wire = shadowWire
  host.shadows.sync(box, 12, snap, host)
  precondition(box.layer!.sublayers!.elementsEqual([face, child], by: ===))
  host.shadows.retire(12)
  precondition(carrier.superview == nil)
  box.removeFromSuperview()

  let ctrl = SceneControlView(nodeId: 20, frame: NSRect(x: 0, y: 0, width: 80, height: 30))
  ctrl.paint = cardPaint
  host.addSubview(ctrl)
  _ = captureRGBA(ctrl)
  ctrl.setPressed(true)
  ctrl.onPress = { _ in }
  ctrl.setAccessibilitySelected(true)
  ctrl.resetForRecycle(newId: 21)
  precondition(
    ctrl.nodeId == 21 && ctrl.onPress == nil && !ctrl.choiceSelected && ctrl.isPressable
      && ctrl.isFocusableNode)
  precondition(!ctrl.isAccessibilitySelected())
  ctrl.removeFromSuperview()

  var revNum: UInt64 = 0
  // Keep the style row when a visible child takes over from the native caption.
  // Contract refuses an explicit button style with an arbitrary child box.
  host.snapshot = Snapshot()
  host.snapshot?.accentButton = 1
  for boxed in [false, true, false] {
    try! host.apply(
      makeRevision(&revNum, whole: true, roots: [1]) { rev, add in
        add(1, .button, SceneFlag.disabled, 0, 0, 120, 40, [2])
        add(2, .box, 0, 0, 0, boxed ? 20 : 0, boxed ? 20 : 0, [])
        rev.paints[2] = rowPaint
      })
    let button = host.views[1] as! SceneControlView
    let cell = button.subviews.compactMap { $0 as? MacButtonFace }.first?.cell
    precondition(boxed ? cell == nil : cell?.isEnabled == false)
    precondition(button.alphaValue == (boxed ? 0.45 : 1), "Dim a disabled button exactly once")
  }
  host.snapshot?.accentButton = nil

  func mountDrawer(
    open: Bool, gen: UInt32, whole: Bool, labelWidth: Float = 100, collapsed: Bool = false
  ) {
    let base: UInt32 = 500 + gen * 20
    try! host.apply(
      makeRevision(&revNum, whole: whole, roots: [1]) { rev, add in
        add(1, .box, 0, 0, 0, 320, 240, open ? [2] : [])
        if open {
          add(2, .box, 0, 10, 12, 300, 200, [3])
          add(3, .box, 0, 8, 6, 280, 180, [4])
          add(4, .box, 0, 4, 2, 260, 160, [base, base + 1, base + 2])
          rev.paints[4] = cardPaint
          add(base, .box, 0, 0, 0, 100, 24, [])
          rev.paints[base] = rowPaint
          if collapsed { rev.transforms = [.init(node: base + 1, scale: 0)] }
          if labelWidth == 0 {
            add(base + 1, .text, 0, 0, 0, 0, 0, [])
          } else {
            add(base + 1, .text, 0, 0, 30, labelWidth, 20, [])
          }
          add(base + 2, .box, SceneFlag.focusable, 0, 60, 100, 24, [])
          rev.paints[base + 2] = rowPaint
        } else {
          let prevBase: UInt32 = 500 + (gen - 1) * 20
          for id in [2, 3, 4, prevBase, prevBase + 1, prevBase + 2] {
            rev.removals.append(ExactSceneRemoval(table: SceneTable.node.rawValue, key: UInt64(id)))
          }
        }
      })
  }
  mountDrawer(open: true, gen: 1, whole: true)
  // The two layout-only ancestors contribute (10, 12) and (8, 6).
  let drawerView = host.views[4]!
  precondition(drawerView.frame.origin == CGPoint(x: 22, y: 20), "recursive cachedPlacement drift")
  let leafBox = host.views[520]!
  let leafText = host.views[521]!
  let oldFrame = leafText.frame
  let focusableLeaf = host.views[522]!
  mountDrawer(open: false, gen: 2, whole: false)
  precondition(!host.retiredViews.isEmpty, "clean nested drawer leaves must enter retiredViews")
  precondition(
    leafText.superview == nil && !oldFrame.isEmpty && leafText.frame == oldFrame,
    "a detached label took an intermediate frame")
  mountDrawer(open: true, gen: 2, whole: false, labelWidth: 120)
  let reopenedBoxes = [host.views[4], host.views[540], host.views[542]]
  precondition(
    reopenedBoxes.contains { $0 === leafBox },
    "clean retired leaf box must be reused on drawer reopen")
  precondition(
    host.views[541] === leafText, "clean retired leaf text must be reused on drawer reopen")
  precondition(leafText.frame.size == CGSize(width: 120, height: 20))
  precondition(
    !reopenedBoxes.contains { $0 === focusableLeaf }, "focusable leaf must never be pooled")
  mountDrawer(open: false, gen: 3, whole: false)
  mountDrawer(open: true, gen: 3, whole: false, collapsed: true)
  precondition(host.views[561] === leafText && leafText.isHidden)
  precondition(leafText.frame == .zero, "singular placement inherited the old frame")
  mountDrawer(open: false, gen: 4, whole: false)
  mountDrawer(open: true, gen: 4, whole: false)
  precondition(host.views[581] === leafText && !leafText.isHidden && leafText.frame.width == 100)
  mountDrawer(open: false, gen: 5, whole: false)
  mountDrawer(open: true, gen: 5, whole: false, labelWidth: 0)
  precondition(host.views[601] === leafText && leafText.frame == .zero && leafText.bounds == .zero)
}

final class ScaledWindow: NSWindow {
  var forcedScale: CGFloat = 2.0
  override var backingScaleFactor: CGFloat { forcedScale }
}

final class ReferenceDrawShadowView: NSView {
  let color: CGColor
  let offset: CGSize
  let blur, corner: CGFloat
  let rect: CGRect
  init(
    frame: NSRect, color: CGColor, offset: CGSize, blur: CGFloat, rect: CGRect, corner: CGFloat
  ) {
    self.color = color
    self.offset = offset
    self.blur = blur
    self.rect = rect
    self.corner = corner
    super.init(frame: frame)
    wantsLayer = true
    layer?.masksToBounds = false
  }
  required init?(coder: NSCoder) { fatalError() }
  override var isFlipped: Bool { true }
  override func draw(_ dirtyRect: NSRect) {
    guard let ctx = NSGraphicsContext.current?.cgContext else { return }
    ctx.saveGState()
    ctx.setShadow(
      offset: CGSize(width: offset.width + bounds.width, height: -offset.height),
      blur: blur, color: color)
    let path = CGPath(roundedRect: rect, cornerWidth: corner, cornerHeight: corner, transform: nil)
    ctx.addRect(bounds)
    ctx.addPath(path)
    ctx.clip(using: .evenOdd)
    ctx.translateBy(x: -bounds.width, y: 0)
    ctx.addPath(path)
    ctx.setFillColor(CGColor(gray: 0, alpha: 1))
    ctx.fillPath()
    ctx.restoreGState()
  }
}

@MainActor private func checkOuterShadows() {
  func pixels(_ x: CGFloat, _ y: CGFloat) -> Data {
    let image = MacOuterShadowView.Raster(
      color: 20, offset: CGSize(width: x, height: y), blur: 2, corner: 6, inset: 12,
      size: CGSize(width: 64, height: 48), scale: 2
    ).draw()!
    return image.dataProvider!.data! as Data
  }
  let expected = pixels(-2, 1.5)
  precondition(
    expected.contains { $0 != 0 } && pixels(-1.75, 1.25) == expected,
    "shadow shifted at a half pixel")

  let parsed = ShadowWire.decode(shadowWire)!
  let outerSpec = parsed.first(where: { !$0.inset })!
  let sizes: [(String, CGSize, CGFloat, Bool)] = [
    ("row", CGSize(width: 480, height: 68), 0, false),
    ("drawer", CGSize(width: 240, height: 340), 8, true),
    ("small", CGSize(width: 60, height: 40), 6, false),
  ]
  let shadowHost = MacBoxShadowHost()
  for scale: CGFloat in [1, 2] {
    for flip in [true, false] {
      for (name, sz, cr, dark) in sizes {
        let pad = ceil(
          CGFloat(outerSpec.blur) * 2 + max(0, CGFloat(outerSpec.spread))
            + max(abs(CGFloat(outerSpec.offsetX)), abs(CGFloat(outerSpec.offsetY))) + 4)
        let win = ScaledWindow(
          contentRect: NSRect(
            x: 0, y: 0, width: sz.width + 2 * pad + 40, height: sz.height + 2 * pad + 40),
          styleMask: [.titled], backing: .buffered, defer: false)
        win.forcedScale = scale
        let host = SessionView(frame: win.contentView!.bounds)
        host.wantsLayer = true
        host.isDarkAppearance = dark
        host.flip = flip
        win.contentView = host
        let snap = Snapshot()
        let paint = ExactScenePaint(
          top_left_x: Float(cr), top_left_y: Float(cr), top_right_x: Float(cr),
          top_right_y: Float(cr), bottom_right_x: Float(cr), bottom_right_y: Float(cr),
          bottom_left_x: Float(cr), bottom_left_y: Float(cr))
        snap.paints[1] = paint
        snap.shadows.insert(1)
        let target = NSView(
          frame: NSRect(x: pad + 10, y: pad + 10, width: sz.width, height: sz.height))
        target.wantsLayer = true
        host.addSubview(target)
        shadowHost.sync(target, 1, snap, host)
        let carrier = shadowHost.outerCarriers(for: 1)[0]
        let got = captureRGBA(host)

        let bitmap = carrier.layer!.contents as! CGImage
        let rgba = dark ? outerSpec.darkRgba : outerSpec.lightRgba
        let bytes = bitmap.dataProvider!.data! as Data
        var peak: UInt8 = 0
        for y in 0..<bitmap.height {
          let row = y * bitmap.bytesPerRow
          for x in 0..<bitmap.width {
            peak = max(peak, bytes[row + 4 * x + 3])
          }
        }
        precondition(peak <= UInt8(rgba & 255), "shadow alpha \(peak) exceeded \(rgba & 255)")
        if name != "small" {
          precondition(bitmap.width < Int(carrier.bounds.width * scale), "full-width shadow image")
        }
        target.setFrameOrigin(NSPoint(x: target.frame.minX + 6, y: target.frame.minY + 4))
        shadowHost.sync(target, 1, snap, host)
        precondition(
          carrier.frame.origin == NSPoint(x: 16, y: 14), "origin-only shadow shift mismatch")
        precondition(
          (carrier.layer?.contents as AnyObject?) === bitmap, "origin-only shift redrew shadow")
        target.isHidden = true
        shadowHost.sync(target, 1, snap, host)
        precondition(shadowHost.outerCarriers(for: 1).isEmpty && carrier.superview == nil)
        target.isHidden = false
        shadowHost.sync(target, 1, snap, host)
        let restored = shadowHost.outerCarriers(for: 1)[0]
        restored.updateLayer()
        precondition(restored.layer?.contents as AnyObject? === bitmap, "lost cached shadow")
        shadowHost.retire(1)
        target.removeFromSuperview()

        let sRect = CGRect(x: pad, y: pad, width: sz.width, height: sz.height).insetBy(
          dx: -CGFloat(outerSpec.spread), dy: -CGFloat(outerSpec.spread))
        let clampedCr =
          cr <= 0
          ? 0 : min(max(0, cr + CGFloat(outerSpec.spread)), min(sRect.width, sRect.height) * 0.5)
        let refView = ReferenceDrawShadowView(
          frame: NSRect(x: 10, y: 10, width: sz.width + 2 * pad, height: sz.height + 2 * pad),
          color: packedCGColor(rgba),
          offset: CGSize(width: CGFloat(outerSpec.offsetX), height: CGFloat(outerSpec.offsetY)),
          blur: CGFloat(outerSpec.blur), rect: sRect, corner: clampedCr)
        host.addSubview(refView)
        let ref = captureRGBA(host)
        precondition(
          ref.contains { $0 != 0 } && got == ref, "shadow \(name), \(scale)x, flipped \(flip)")
      }
    }
  }
}

@MainActor private func checkIdleTrim() {
  let host = SessionView(frame: NSMakeRect(0, 0, 320, 240))
  host.session = Unmanaged.passUnretained(host).toOpaque()
  var revision: UInt64 = 0
  let ids = Array(UInt32(2)..<258)
  func apply(_ mounted: [UInt32]) {
    try! host.apply(
      makeRevision(&revision, whole: true, roots: [1]) { _, add in
        add(1, .box, 0, 0, 0, 320, 240, mounted)
        for id in mounted { add(id, .button, 0, 0, 0, 40, 20, []) }
      })
  }
  apply(ids)
  let peak = host.views.capacity
  precondition(host.views[2] is SceneControlView)
  apply([])
  precondition(host.views.capacity < peak && host.retiredViews.isEmpty)
  host.scrollReports.textImages = MacRowImages()
  let trim = host.idleTrim!
  let before = Date()
  trim.fireDate = .distantPast
  apply([])
  precondition(host.idleTrim === trim && trim.fireDate > before, "a commit lost the pending trim")

  let list = SceneScrollView(nodeId: 3, frame: host.bounds)
  host.views[3] = list
  list.host = host
  list.isLiveScrolling = true
  trim.fire()
  precondition(host.scrollReports.textImages != nil, "trim ran during a live gesture")
  list.isLiveScrolling = false
  host.idleTrim!.fire()
  precondition(host.scrollReports.textImages == nil && host.idleTrim == nil)
  apply([])
  precondition(host.idleTrim == nil, "an ordinary commit armed an idle timer")

  list.updateExtent(CGSize(width: 320, height: 2000))
  autoreleasepool {
    for _ in 0..<20 {
      let label = SceneIdentifiedView(frame: NSMakeRect(0, 1500, 80, 20))
      list.flippedDoc.addSubview(label)
      precondition(deferMacScrollText(label))
      label.removeFromSuperview()
    }
  }
  precondition(list.deferredDisplays != nil && list.deferredDisplays!.allObjects.isEmpty)
  list.flushDeferredDisplays()
  precondition(list.deferredDisplays == nil, "dead weak entries kept the display table alive")

  var dict = Dictionary(uniqueKeysWithValues: (0..<2000).map { ($0, $0) })
  var set = Set(dict.keys)
  var array = Array(0..<2000)
  let keep = Array(0..<50)
  for i in 50..<2000 {
    dict.removeValue(forKey: i)
    set.remove(i)
  }
  array.removeLast(1950)
  compactMacDict(&dict, floor: 64)
  compactMacSet(&set, floor: 64)
  compactMacArray(&array, floor: 64)
  precondition(dict.capacity < 200 && dict.count == 50 && keep.allSatisfy { dict[$0] == $0 })
  precondition(set.capacity < 200 && set == Set(keep))
  precondition(array.capacity < 200 && array == keep)
  dict.removeAll(keepingCapacity: true)
  compactMacDict(&dict, floor: 0)
  precondition(dict.capacity == 0)
}
