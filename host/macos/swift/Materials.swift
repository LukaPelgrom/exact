// The app supplies content and actions. The effect is a backdrop and never owns a hit.
private enum MacMaterial {
  case blur(NSVisualEffectView.Material)
  case glass(clear: Bool, prominent: Bool)
}

// AppKit can clear the whole visible rect behind a glass effect during
// cacheDisplay. Bound just its decoration while copying the window.
@MainActor struct MacMaterialCapture {
  private var changed: [NSView] = []

  mutating func prepare(_ view: NSView) {
    guard view is MacMaterialView, !view.clipsToBounds else { return }
    changed.append(view)
    view.clipsToBounds = true
  }

  func restore() {
    for view in changed { view.clipsToBounds = false }
  }
}

private final class MacMaterialView: NSView {
  override var isFlipped: Bool { true }
  var behindField = false
  fileprivate private(set) var corners: MacBorderLayers?
  fileprivate private(set) var effect: NSView?
  private var tint: (UInt32, UInt32)?
  private var accent = false
  private var tintSynced = false
  private var capsule = false

  override func hitTest(_ point: NSPoint) -> NSView? { nil }

  private func use<T: NSView>(_ type: T.Type, make: () -> T) -> T {
    if let current = effect as? T { return current }
    effect?.removeFromSuperview()
    tintSynced = false
    let next = make()
    next.autoresizingMask = [.width, .height]
    next.setAccessibilityElement(false)
    addSubview(next)
    effect = next
    return next
  }

  // Only the decoration follows this mask. Children can overhang the box.
  func shape(_ paint: ExactScenePaint?) -> CGFloat {
    guard let border = paint.map({ MacBoxBorder(p: $0, dark: false) }), !border.sameRadius else {
      corners?.clear()
      corners = nil
      return CGFloat(paint?.top_left_x ?? 0)
    }
    if corners == nil {
      wantsLayer = true
      corners = MacBorderLayers(border)
    }
    corners?.layout(self, applying: border, maskOnly: true)
    return 0
  }

  func configure(_ material: MacMaterial, row: ExactSceneMaterial, radius: CGFloat, active: Bool) {
    configure(
      material, tinted: row.tinted != 0, tintLight: row.tint_light, tintDark: row.tint_dark,
      interactive: row.interactive, radius: radius, active: active)
  }

  func configure(
    _ material: MacMaterial, tinted: Bool, tintLight: UInt32, tintDark: UInt32,
    interactive: UInt32, radius: CGFloat, capsule: Bool = false, active: Bool
  ) {
    self.capsule = capsule
    let resolvedRadius = capsule ? min(bounds.width, bounds.height) * 0.5 : radius
    switch material {
    case .glass(let clear, let prominent):
      if #available(macOS 26.0, *) {
        let glass = use(NSGlassEffectView.self) { NSGlassEffectView(frame: bounds) }
        let style: NSGlassEffectView.Style = clear ? .clear : .regular
        if glass.style != style { glass.style = style }
        if glass.cornerRadius != resolvedRadius { glass.cornerRadius = resolvedRadius }
        let nextTint: (UInt32, UInt32)? = tinted ? (tintLight, tintDark) : nil
        let tintChanged =
          !tintSynced || accent != prominent || (tint?.0 != nextTint?.0) || (tint?.1 != nextTint?.1)
        tint = nextTint
        accent = prominent
        #if compiler(>=6.4)
          if #available(macOS 27.0, *) {
            let isInteractive = interactive == 2 || (interactive == 0 && active)
            if glass.effectIsInteractive != isInteractive {
              glass.effectIsInteractive = isInteractive
            }
          }
        #endif
        if tintChanged { updateTint() }
      } else {
        blur(clear ? .underWindowBackground : .popover, resolvedRadius)
      }
    case .blur(let style):
      blur(style, resolvedRadius)
    }
  }

  override func layout() {
    super.layout()
    corners?.layout(self, maskOnly: true)
    guard capsule else { return }
    let r = min(bounds.width, bounds.height) * 0.5
    if #available(macOS 26.0, *), let glass = effect as? NSGlassEffectView {
      if glass.cornerRadius != r { glass.cornerRadius = r }
    } else if let layer = effect?.layer, layer.cornerRadius != r {
      layer.cornerRadius = r
      layer.masksToBounds = r > 0
    }
  }

  private func blur(_ style: NSVisualEffectView.Material, _ radius: CGFloat) {
    let blur = use(NSVisualEffectView.self) {
      let view = NSVisualEffectView(frame: bounds)
      view.blendingMode = .withinWindow
      view.state = .followsWindowActiveState
      view.wantsLayer = true
      view.layer?.cornerCurve = .continuous
      return view
    }
    if blur.material != style { blur.material = style }
    if let layer = blur.layer, layer.cornerRadius != radius {
      layer.cornerRadius = radius
      layer.masksToBounds = radius > 0
    }
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    updateTint()
  }

  func updateTint() {
    if #available(macOS 26.0, *), let glass = effect as? NSGlassEffectView {
      tintSynced = true
      let color =
        tint.map { packedNSColor(macViewIsDark(self) ? $0.1 : $0.0) }
        ?? (accent ? NSColor.controlAccentColor : nil)
      if glass.tintColor != color { glass.tintColor = color }
    }
  }
}

// AppKit merges only descendants of the container's contentView. Keep the
// same flipped coordinates as the scene, including when a toolbar wraps.
private final class MacGlassContent: NSView {
  weak var owner: SceneBoxView?
  override var isFlipped: Bool { true }
}

func macGlassContent(_ view: NSView) -> NSView? {
  if #available(macOS 26.0, *), view is SceneBoxView,
    let group = view.subviews.first as? NSGlassEffectContainerView
  {
    return group.contentView
  }
  return nil
}

func macGlassOwner(_ view: NSView) -> UInt32? {
  (view as? MacGlassContent)?.owner?.nodeId
}

func isAppBackdropSubview(_ view: NSView) -> Bool {
  if #available(macOS 26.0, *), view is NSGlassEffectContainerView { return true }
  return (view as? MacMaterialView)?.behindField == false
}

// The corner radius of a backdrop that does not take it from the box's border.
func macBackdropRadius(_ box: SceneBoxView) -> CGFloat? {
  guard let backdrop = box.subviews.first as? MacMaterialView, backdrop.corners == nil,
    !backdrop.behindField
  else { return nil }
  var radius = backdrop.effect?.layer?.cornerRadius
  if #available(macOS 26.0, *), let glass = backdrop.effect as? NSGlassEffectView {
    radius = glass.cornerRadius
  }
  return radius == box.paint.map { CGFloat($0.top_left_x) } ? nil : radius
}

// Reopening a panel usually creates new scene IDs. Keep only the two
// decorative glass styles. Group containers own content and cannot be reused.
struct MacGlassBackdrops {
  fileprivate var regular: MacMaterialView?
  fileprivate var clear: MacMaterialView?
  fileprivate weak var deferredDialog: SceneBoxView?

  fileprivate mutating func take(_ material: MacMaterial) -> MacMaterialView? {
    guard case .glass(let transparent, _) = material else { return nil }
    if transparent {
      defer { clear = nil }
      return clear
    }
    defer { regular = nil }
    return regular
  }
}

extension SessionView {
  // A show command can arrive before the window goes idle, without a new scene.
  func prepareDialogGlass(_ opening: UInt32? = nil) {
    guard let box = glassBackdrops.deferredDialog, opening == nil || opening == box.nodeId else {
      return
    }
    glassBackdrops.deferredDialog = nil
    let id = box.nodeId
    guard views[id] === box, let snapshot, opening != nil || isClosedAppDialog(self, id, snapshot)
    else { return }
    applyAppMaterialOnBox(box, id, snapshot, self, closed: false)
  }
}

@MainActor func removeAppMaterialFromBox(_ box: SceneBoxView, savingFor host: SessionView? = nil) {
  guard let backdrop = box.subviews.first, isAppBackdropSubview(backdrop) else { return }
  backdrop.removeFromSuperview()
  guard #available(macOS 26.0, *), let host, let background = backdrop as? MacMaterialView,
    let glass = background.effect as? NSGlassEffectView
  else { return }
  if glass.style == .clear {
    host.glassBackdrops.clear = background
  } else {
    host.glassBackdrops.regular = background
  }
}

func macHasMaterial(_ snapshot: Snapshot, _ id: UInt32) -> Bool {
  (snapshot.row(id, .material) as ExactSceneMaterial?) != nil
    || (snapshot.row(id, .buttonface) as ExactSceneButtonFace?).flatMap(macButtonBackdrop) != nil
}

@MainActor func applyAppMaterialOnBox(
  _ box: SceneBoxView, _ id: UInt32, _ snapshot: Snapshot, _ host: SessionView, closed: Bool
) {
  let row: ExactSceneMaterial? = snapshot.row(id, .material)
  let face: ExactSceneButtonFace? = row == nil ? snapshot.row(id, .buttonface) : nil
  if row == nil && face == nil {
    removeAppMaterialFromBox(box, savingFor: host)
    return
  }
  // Keep AppKit from fitting the scene box to the effect's intrinsic size.
  if !box.translatesAutoresizingMaskIntoConstraints {
    box.translatesAutoresizingMaskIntoConstraints = true
  }
  if #available(macOS 26.0, *), let row, row.group != 0 {
    let group: NSGlassEffectContainerView
    if let mounted = box.subviews.first as? NSGlassEffectContainerView {
      group = mounted
    } else {
      removeAppMaterialFromBox(box)
      group = NSGlassEffectContainerView(frame: box.bounds)
      group.autoresizingMask = [.width, .height]
      let content = MacGlassContent(frame: box.bounds)
      content.owner = box
      content.autoresizingMask = [.width, .height]
      group.contentView = content
      box.addSubview(group, positioned: .below, relativeTo: box.subviews.first)
    }
    let spacing = CGFloat(row.group_spacing)
    if group.spacing != spacing { group.spacing = spacing }
    return
  }
  guard let material = row.flatMap(macBackdrop) ?? face.flatMap(macButtonBackdrop) else {
    removeAppMaterialFromBox(box, savingFor: host)
    return
  }
  // Only the first closed glass dialog can use the editor's existing idle turn.
  if #available(macOS 26.0, *), closed, AppEditorIdle.enabled, case .glass = material {
    if host.firstFrameTime == nil && host.glassBackdrops.deferredDialog == nil {
      host.glassBackdrops.deferredDialog = box
    }
    if host.glassBackdrops.deferredDialog === box,
      box.subviews.first.map(isAppBackdropSubview) != true
    {
      return
    }
  }
  let background: MacMaterialView
  if let mounted = box.subviews.first as? MacMaterialView, !mounted.behindField {
    background = mounted
  } else {
    removeAppMaterialFromBox(box)
    if let reused = host.glassBackdrops.take(material) {
      background = reused
      if background.frame != box.bounds { background.frame = box.bounds }
    } else {
      background = MacMaterialView(frame: box.bounds)
      background.autoresizingMask = [.width, .height]
    }
    box.addSubview(background, positioned: .below, relativeTo: box.subviews.first)
  }
  let active = box.isPressable && !box.isDisabled
  let paintRadius = background.shape(box.paint)
  if let row {
    background.configure(
      material, row: row, radius: paintRadius, active: active)
  } else if let face {
    let fixed = (face.flags & (1 << 5)) != 0
    let radius =
      fixed
      ? CGFloat(face.corner_radius)
      : paintRadius > 0 ? paintRadius : CGFloat([2: 4, 3: 8, 4: 12][face.corner_style] ?? 8)
    background.configure(
      material, tinted: (face.flags & (1 << 6)) != 0, tintLight: face.tint_light,
      tintDark: face.tint_dark, interactive: 0, radius: background.corners == nil ? radius : 0,
      capsule: background.corners == nil && !fixed && face.corner_style == 5, active: active)
  }
}

func refreshAppMaterialAppearance(_ box: SceneBoxView, _ ap: NSAppearance?) {
  if let background = box.subviews.first as? MacMaterialView, !background.behindField {
    background.updateTint()
  }
}

@MainActor func trimMacMaterialCaches(_ host: SessionView) {
  host.glassBackdrops.regular = nil
  host.glassBackdrops.clear = nil
}
