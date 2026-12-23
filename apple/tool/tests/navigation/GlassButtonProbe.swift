import Foundation
import UIKit

typealias SceneButtonBase = UIButton

enum SceneTable: UInt32 {
  case material = 1
  case effect = 2
  case slop = 3
  case textcolour = 4
}

enum SceneFlag {
  static let pressable: UInt32 = 1 << 0
  static let disabled: UInt32 = 1 << 1
  static let editable: UInt32 = 1 << 2
  static let layoutRtl: UInt32 = 1 << 6
}

struct ExactSceneNode {
  var node: UInt32
  var generation: UInt32 = 1
  var flags: UInt32 = 0
}

struct ExactSceneMaterial {
  var node: UInt32
  var material: UInt32 = 0
  var group: UInt32 = 0
  var interactive: UInt32 = 0
  var tinted: UInt32 = 0
  var tint_light: UInt32 = 0
  var tint_dark: UInt32 = 0
  var group_spacing: Float = 0
  var blur_radius: Float = 0
}

struct ExactSceneEffect {
  var node: UInt32
  var opacity: Float = 1
  var interactive: UInt32 = 1
  var disabled_styled: UInt32 = 0
}

struct ExactSceneSlop {
  var top: Float = 0
  var right: Float = 0
  var bottom: Float = 0
  var left: Float = 0
}

struct ExactSceneTextColour {
  var light: UInt32
  var dark: UInt32
}

typealias SceneControl = UIControl
final class SceneBox: UIView { weak var host: SessionView? }
final class SceneScroll: UIScrollView { weak var host: SessionView? }

func suppressLayerActions(_ layer: CALayer) {}

func sceneButtonFace(_ s: Snapshot, _ id: UInt32) -> ButtonFaceOverride? {
  s.faces[id]
}

final class Snapshot {
  var nodes: [UInt32: ExactSceneNode] = [:]
  var materials: [UInt32: ExactSceneMaterial] = [:]
  var faces: [UInt32: ButtonFaceOverride] = [:]
  var effects: [UInt32: ExactSceneEffect] = [:]
  var slops: [UInt32: ExactSceneSlop] = [:]
  var inks: [UInt32: (light: UInt32, dark: UInt32)] = [:]
  var subtrees: [UInt32: [UInt32]] = [:]
  var captions: [UInt32: (first: UInt32?, title: String)] = [:]
  var fonts: [UInt32: Float] = [:]
  var effectReads = 0

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func children(_ id: UInt32) -> [UInt32] { [] }
  func subtree(_ roots: [UInt32]) -> [UInt32] { roots.flatMap { subtrees[$0] ?? [$0] } }
  func buttonCaption(_ ids: [UInt32]) -> (first: UInt32?, title: String) {
    ids.first.flatMap { captions[$0] } ?? (nil, "")
  }
  func buttonTitleInk(_ caption: UInt32?, button: UInt32) -> (light: UInt32, dark: UInt32)? {
    caption.flatMap { inks[$0] } ?? inks[button]
  }
  func font(_ id: UInt32) -> Float? { fonts[id] }
  func inert(_ id: UInt32) -> Bool { false }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { true }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .material: return materials[id] as? T
    case .effect:
      effectReads += 1
      return effects[id] as? T
    case .slop: return slops[id] as? T
    case .textcolour: return nil
    }
  }
}

final class SessionView: UIView {
  var snapshot: Snapshot?
  var views: [UInt32: UIView] = [:]
  var layers: [UInt32: CALayer] = [:]
  var platformFonts: [UInt32: UIFont] = [:]

  func controlFace(_ id: UInt32) { buttonFace(id) }
  func platformFont(_ id: UInt32) -> UIFont {
    platformFonts[id] ?? .preferredFont(forTextStyle: .body, compatibleWith: traitCollection)
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor {
    UIColor { traits in
      let packed = traits.userInterfaceStyle == .dark ? dark : light
      return UIColor(
        red: CGFloat((packed >> 24) & 0xFF) / 255,
        green: CGFloat((packed >> 16) & 0xFF) / 255,
        blue: CGFloat((packed >> 8) & 0xFF) / 255,
        alpha: CGFloat(packed & 0xFF) / 255)
    }
  }
  func isNonInteractiveTextView(_ view: UIView) -> Bool { false }
  func clip(_ id: UInt32, _ view: UIView) {}
  func paintChildren(_ id: UInt32, in snapshot: Snapshot) -> [UInt32] { snapshot.children(id) }
  func mount(
    _ id: UInt32, ordering: Bool, tail: Bool, framing: Bool,
    lastView: inout [ObjectIdentifier: UIView], lastLayer: inout [ObjectIdentifier: CALayer]
  ) {}
}

func refreshGradient(_ view: UIView) {}
func nativeSearchField(_ view: UIView) -> Bool { false }
func applyTextAreaGate(_ host: SessionView, _ view: UIView, enabled: Bool, node: ExactSceneNode) {}

@MainActor
private func check(_ cond: Bool, _ msg: String) {
  if !cond {
    fputs("FAIL: \(msg)\n", stderr)
    exit(1)
  }
}

private func rgba(_ color: UIColor?, _ traits: UITraitCollection) -> (
  CGFloat, CGFloat, CGFloat, CGFloat
) {
  guard let color else { return (-1, -1, -1, -1) }
  let resolved = color.resolvedColor(with: traits)
  var r: CGFloat = 0
  var g: CGFloat = 0
  var b: CGFloat = 0
  var a: CGFloat = 0
  if resolved.getRed(&r, green: &g, blue: &b, alpha: &a) { return (r, g, b, a) }
  var w: CGFloat = 0
  if resolved.getWhite(&w, alpha: &a) { return (w, w, w, a) }
  return (-1, -1, -1, -1)
}

@MainActor
private func samplePixels(_ view: UIView) -> (dark: Int, bright: Int) {
  let width = max(1, Int(ceil(view.bounds.width)))
  let height = max(1, Int(ceil(view.bounds.height)))
  let cs = CGColorSpaceCreateDeviceRGB()
  let info = CGImageAlphaInfo.premultipliedLast.rawValue
  guard
    let ctx = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
      space: cs, bitmapInfo: info),
    let raw = ctx.data
  else {
    fputs("FAIL: failed to allocate CGContext for pixel probe\n", stderr)
    exit(1)
  }
  ctx.clear(CGRect(x: 0, y: 0, width: width, height: height))
  view.layer.render(in: ctx)
  let bytesPerRow = ctx.bytesPerRow
  return withExtendedLifetime(ctx) {
    let bytes = raw.assumingMemoryBound(to: UInt8.self)
    var dark = 0
    var bright = 0
    for y in 0..<height {
      let row = y * bytesPerRow
      for x in 0..<width {
        let i = row + x * 4
        let a = bytes[i + 3]
        if a > 200 {
          if bytes[i] < 64 && bytes[i + 1] < 64 && bytes[i + 2] < 64 { dark += 1 }
          if bytes[i] > 192 && bytes[i + 1] > 192 && bytes[i + 2] > 192 { bright += 1 }
        }
      }
    }
    return (dark, bright)
  }
}

@MainActor
private func refreshButton(_ button: UIButton) {
  button.setNeedsUpdateConfiguration()
  button.layoutIfNeeded()
}

@main
@MainActor
struct GlassButtonProbeMain {
  static func main() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    window.isHidden = false

    let snap = Snapshot()
    host.snapshot = snap
    let btn = SceneButton(type: .system)
    btn.frame = CGRect(x: 20, y: 80, width: 200, height: 48)
    btn.host = host
    host.addSubview(btn)
    host.views[1] = btn

    // Self-check scoped pixel reader on known black, white, and transparent views.
    let swatch = UIView(frame: CGRect(x: 0, y: 0, width: 12, height: 12))
    swatch.backgroundColor = .black
    let blackSwatch = samplePixels(swatch)
    check(blackSwatch.dark == 144 && blackSwatch.bright == 0, "black swatch count wrong")
    swatch.backgroundColor = .white
    let whiteSwatch = samplePixels(swatch)
    check(whiteSwatch.bright == 144 && whiteSwatch.dark == 0, "white swatch count wrong")
    swatch.backgroundColor = .clear
    let clearSwatch = samplePixels(swatch)
    check(clearSwatch.dark == 0 && clearSwatch.bright == 0, "clear swatch count wrong")

    // 1. Live config replacement keeps configuration non-nil, invokes handler, and responds to tintColorDidChange.
    //    Also verify enabled .filled() performs zero effect table reads (B3).
    snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable)
    snap.faces[1] = ButtonFaceOverride(style: 4)
    snap.captions[1] = (first: 2, title: "First")
    snap.fonts[2] = 22
    host.platformFonts[2] = .systemFont(ofSize: 22, weight: .bold)
    snap.effectReads = 0
    host.buttonFace(1)
    check(snap.effectReads == 0, "enabled filled button must not read effect table")
    btn.layoutIfNeeded()

    #if !VISUAL_STYLE
      // Without VISUAL_STYLE, even a disabled filled button must not read effect rows (B3).
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.disabled)
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
      snap.captions[1] = (first: 2, title: "Disabled")
      snap.effectReads = 0
      host.buttonFace(1)
      check(
        btn.configuration?.title == "Disabled",
        "without VISUAL_STYLE buttonFace must apply updated title")
      check(
        snap.effectReads == 0, "without VISUAL_STYLE buttonFace must not read effect table")
      host.detachMaterialHost()
      print("GLASS_BUTTON_NO_VISUAL_STYLE_PASSED")
      exit(0)
    #else

      var sawNilConfig = false
      var handlerCalls = 0
      btn.configurationUpdateHandler = { button in
        handlerCalls += 1
        if button.configuration == nil { sawNilConfig = true }
      }
      refreshButton(btn)
      handlerCalls = 0
      // A transformer-only font change must keep configuration non-nil and re-run the handler.
      snap.fonts[2] = 20
      host.platformFonts[2] = .systemFont(ofSize: 20, weight: .semibold)
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(!sawNilConfig, "configurationUpdateHandler saw nil configuration")
      check(handlerCalls > 0, "handler did not re-run on live configuration update")
      // Re-sync with identical properties must leave the live configuration alone.
      btn.configuration?.imagePlacement = .top
      btn.layoutIfNeeded()
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(!sawNilConfig, "configurationUpdateHandler saw nil configuration")
      check(
        handlerCalls == 0 && btn.configuration?.imagePlacement == .top,
        "unchanged buttonFace replaced live configuration")
      handlerCalls = 0
      snap.captions[1] = (first: 2, title: "Second")
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(!sawNilConfig, "configurationUpdateHandler saw nil configuration")
      check(handlerCalls > 0, "handler did not re-run on title update")
      if #available(iOS 17.0, *) {
        handlerCalls = 0
        host.traitOverrides.preferredContentSizeCategory = .accessibilityLarge
        host.layoutIfNeeded()
        host.buttonFace(1)
        btn.layoutIfNeeded()
        check(handlerCalls > 0, "handler did not re-run on content size category change")
        handlerCalls = 0
        host.buttonFace(1)
        btn.layoutIfNeeded()
        check(handlerCalls == 0, "repeat buttonFace after trait change was not idempotent")
        host.traitOverrides.preferredContentSizeCategory = .unspecified
        host.layoutIfNeeded()
        host.buttonFace(1)
        btn.layoutIfNeeded()

        handlerCalls = 0
        host.traitOverrides.legibilityWeight = .bold
        host.layoutIfNeeded()
        host.buttonFace(1)
        btn.layoutIfNeeded()
        check(handlerCalls > 0, "handler did not re-run on legibilityWeight change")
        handlerCalls = 0
        host.buttonFace(1)
        btn.layoutIfNeeded()
        check(
          handlerCalls == 0,
          "repeat buttonFace after legibilityWeight change was not idempotent")
        host.traitOverrides.legibilityWeight = .regular
        host.layoutIfNeeded()
        host.buttonFace(1)
        btn.layoutIfNeeded()
      }
      // Isolated direct image, tint, and titleInk invalidations.
      let probeStar = UIImage(systemName: "star.fill")!.withRenderingMode(.alwaysTemplate)
      btn.setImage(probeStar, for: .normal)
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(handlerCalls > 0 && btn.configuration?.image === probeStar, "direct image swap missed")
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(handlerCalls == 0, "unchanged direct image was not idempotent")
      btn.setImage(nil, for: .normal)
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(handlerCalls > 0 && btn.configuration?.image == nil, "direct image clear missed")

      snap.faces[1] = ButtonFaceOverride(
        style: 4, flags: 1 << 6, tintLight: 0x00AA_FFFF, tintDark: 0x0088_DDFF)
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(handlerCalls > 0, "tint change did not invalidate button face signature")
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(handlerCalls == 0, "repeat buttonFace after tint change was not idempotent")
      snap.faces[1] = ButtonFaceOverride(style: 4)
      host.buttonFace(1)
      btn.layoutIfNeeded()

      snap.inks[2] = (light: 0xFF00_00FF, dark: 0xFF44_44FF)
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(handlerCalls > 0, "titleInk change did not invalidate button face signature")
      handlerCalls = 0
      host.buttonFace(1)
      btn.layoutIfNeeded()
      check(handlerCalls == 0, "repeat buttonFace after titleInk change was not idempotent")
      snap.inks.removeValue(forKey: 2)
      host.buttonFace(1)
      btn.layoutIfNeeded()

      handlerCalls = 0
      host.tintAdjustmentMode = .dimmed
      btn.layoutIfNeeded()
      check(handlerCalls > 0, "tintColorDidChange did not schedule configuration update")
      host.tintAdjustmentMode = .automatic
      btn.layoutIfNeeded()
      btn.configurationUpdateHandler = nil

      // 2. Removing caption and explicit font must not leave stale titleLabel.font in configuration.
      snap.captions.removeValue(forKey: 1)
      snap.fonts.removeValue(forKey: 2)
      host.buttonFace(1)
      btn.layoutIfNeeded()
      let transformed = btn.configuration?.titleTextAttributesTransformer?.transform(
        AttributeContainer())
      check(
        transformed?.uiKit.font == nil,
        "removing caption carried stale titleLabel.font into configuration")

      // 3. Hit slop updates alongside unified configuration.
      snap.captions[1] = (first: 2, title: "Configured")
      snap.slops[1] = ExactSceneSlop(top: 5, right: 6, bottom: 5, left: 6)
      host.buttonFace(1)
      refreshButton(btn)
      check(
        btn.configuration?.title == "Configured" && btn.titleLabel?.text == "Configured",
        "configured button missed title")
      check(
        btn.slop == UIEdgeInsets(top: -5, left: -6, bottom: -5, right: -6),
        "configured buttons must update hit slop")

      // 4. Disabled .filled() and .borderedProminent() with disabled_styled == 1 preserve fill,
      //    contrasting foreground (both explicit and implicit textcolour), and template symbol tint.
      let star = UIImage(systemName: "star.fill")!.withRenderingMode(.alwaysTemplate)
      for style in [UInt32(4), UInt32(8)] {
        btn.setImage(star, for: .normal)
        btn.tintColor = .black
        btn.isEnabled = true
        snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.disabled)
        snap.faces[1] = ButtonFaceOverride(style: style)
        snap.effects[1] = ExactSceneEffect(
          node: 1, opacity: 0.5, interactive: 1, disabled_styled: 1)
        snap.captions[1] = (first: 2, title: "Dark")
        snap.inks.removeValue(forKey: 1)
        snap.inks.removeValue(forKey: 2)
        host.buttonFace(1)
        refreshButton(btn)
        let enabledFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        check(
          enabledFg.0 > 0.9 && enabledFg.1 > 0.9 && enabledFg.2 > 0.9,
          "enabled phase lost white foreground on black fill")
        btn.isEnabled = false
        refreshButton(btn)
        let darkBg = rgba(btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
        let darkFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        let darkImg = rgba(btn.imageView?.tintColor, btn.traitCollection)
        check(
          darkBg.0 < 0.1 && darkBg.1 < 0.1 && darkBg.2 < 0.1 && darkBg.3 > 0.9,
          "disabled filled button lost fill")
        check(
          darkFg.0 > 0.9 && darkFg.1 > 0.9 && darkFg.2 > 0.9 && darkFg.3 > 0.9,
          "disabled filled button lost contrasting foreground")
        check(
          darkImg.0 > 0.9 && darkImg.1 > 0.9 && darkImg.2 > 0.9 && darkImg.3 > 0.9,
          "disabled styled symbol washed out")

        // 4b. Implicit textcolour on explicit white fill -> solid white fill, black text & symbol.
        snap.faces[1] = ButtonFaceOverride(
          style: style, flags: 1 << 6, tintLight: 0xFFFF_FFFF, tintDark: 0xFFFF_FFFF)
        host.buttonFace(1)
        refreshButton(btn)
        let lightBg = rgba(
          btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
        let lightFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        check(
          lightBg.0 > 0.9 && lightBg.1 > 0.9 && lightBg.2 > 0.9 && lightBg.3 > 0.9,
          "disabled filled button lost explicit white fill")
        check(
          lightFg.0 < 0.1 && lightFg.1 < 0.1 && lightFg.2 < 0.1 && lightFg.3 > 0.9,
          "disabled filled button lost dark foreground on white fill")

        // 4b2. Midtone gray #666666 selects white foreground via linear sRGB luminance.
        snap.faces[1] = ButtonFaceOverride(
          style: style, flags: 1 << 6, tintLight: 0x6666_66FF, tintDark: 0x6666_66FF)
        host.buttonFace(1)
        refreshButton(btn)
        let midFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        let midImg = rgba(btn.imageView?.tintColor, btn.traitCollection)
        check(
          midFg.0 > 0.9 && midFg.1 > 0.9 && midFg.2 > 0.9 && midImg.0 > 0.9 && midImg.1 > 0.9
            && midImg.2 > 0.9,
          "midtone #666666 must select white foreground via linear sRGB luminance")

        // 4c. Dynamic ancestor tint resolving to #00FF00 in light mode and black in dark mode (B1).
        btn.tintColor = nil
        host.tintColor = UIColor { traits in
          traits.userInterfaceStyle == .dark
            ? .black : UIColor(red: 0, green: 1, blue: 0, alpha: 1)
        }
        snap.faces[1] = ButtonFaceOverride(style: style)
        snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
        snap.captions[1] = (first: 2, title: "Green")
        host.buttonFace(1)
        for (step, scheme, expectBlack): (String, UIUserInterfaceStyle, Bool) in [
          ("initial light green", .light, true),
          ("dark black", .dark, false),
          ("restored light green", .light, true),
        ] {
          window.overrideUserInterfaceStyle = scheme
          window.layoutIfNeeded()
          refreshButton(btn)
          let bg = rgba(btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
          let fg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
          let img = rgba(btn.imageView?.tintColor, btn.traitCollection)
          let titlePx = btn.titleLabel.map(samplePixels) ?? (dark: 0, bright: 0)
          let starPx = btn.imageView.map(samplePixels) ?? (dark: 0, bright: 0)
          if expectBlack {
            check(
              bg.0 < 0.1 && bg.1 > 0.9 && bg.2 < 0.1 && bg.3 > 0.9,
              "\(step) lost green fill (style=\(style))")
            check(
              fg.0 < 0.1 && fg.1 < 0.1 && fg.2 < 0.1 && img.0 < 0.1 && img.1 < 0.1 && img.2 < 0.1,
              "\(step) chose non-black foreground on bright green (style=\(style))")
            check(
              titlePx.dark > 40 && titlePx.bright == 0 && starPx.dark > 40 && starPx.bright == 0,
              "\(step) rendered wrong foreground pixels on bright green (title=\(titlePx), star=\(starPx))"
            )
          } else {
            check(
              bg.0 < 0.1 && bg.1 < 0.1 && bg.2 < 0.1 && bg.3 > 0.9,
              "\(step) lost black fill (style=\(style))")
            check(
              fg.0 > 0.9 && fg.1 > 0.9 && fg.2 > 0.9 && img.0 > 0.9 && img.1 > 0.9 && img.2 > 0.9,
              "\(step) chose non-white foreground on black fill (style=\(style))")
            check(
              titlePx.bright > 40 && titlePx.dark == 0 && starPx.bright > 40 && starPx.dark == 0,
              "\(step) rendered wrong foreground pixels on black fill (title=\(titlePx), star=\(starPx))"
            )
          }
        }
        window.overrideUserInterfaceStyle = .unspecified
        host.tintColor = nil

        // 4d. Explicit authored textcolour (red) -> red text & symbol on explicit blue fill.
        snap.faces[1] = ButtonFaceOverride(
          style: style, flags: 1 << 6, tintLight: 0x0000_FFFF, tintDark: 0x0000_FFFF)
        snap.inks[2] = (light: 0xFF00_00FF, dark: 0xFF00_00FF)
        host.buttonFace(1)
        refreshButton(btn)
        let explicitFg = rgba(btn.titleLabel?.textColor, btn.traitCollection)
        let explicitImg = rgba(btn.imageView?.tintColor, btn.traitCollection)
        check(
          explicitFg.0 > 0.9 && explicitFg.1 < 0.1 && explicitFg.2 < 0.1,
          "disabled styled button lost authored foreground")
        check(
          explicitImg.0 > 0.9 && explicitImg.1 < 0.1 && explicitImg.2 < 0.1,
          "disabled styled symbol washed out")
      }

      // 5. disabled_styled == 0 lets UIKit apply its default disabled wash-out.
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 0)
      snap.inks.removeValue(forKey: 2)
      snap.faces[1] = ButtonFaceOverride(
        style: 4, flags: 1 << 6, tintLight: 0x0000_FFFF, tintDark: 0x0000_FFFF)
      host.buttonFace(1)
      refreshButton(btn)
      let washedBg = rgba(btn.configuration?.resolvedBackgroundColor(for: btn), btn.traitCollection)
      check(washedBg.3 < 0.5, "disabled_styled == 0 must keep UIKit disabled wash-out")

      // 6. Legacy-to-configured transition clears stale legacy title so UIKit keeps config title on highlight.
      host.resetRecycledButton(btn)
      btn.isEnabled = true
      btn.setTitle("Old Plain Title", for: .normal)
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable)
      snap.faces[1] = ButtonFaceOverride(style: 4)
      snap.captions[1] = (first: 2, title: "New Configured Title")
      host.buttonFace(1)
      refreshButton(btn)
      check(
        btn.configuration?.title == "New Configured Title"
          && btn.titleLabel?.text == "New Configured Title",
        "plain-to-configured transition kept stale legacy title")
      btn.isHighlighted = true
      refreshButton(btn)
      btn.isHighlighted = false
      refreshButton(btn)
      check(
        btn.configuration?.title == "New Configured Title"
          && btn.titleLabel?.text == "New Configured Title",
        "plain-to-configured transition kept stale legacy title")

      // 7. Inherited ancestor tintColor flip redraws disabled .filled() text & symbol pixels
      //    without re-running buttonFace.
      btn.tintColor = nil
      host.tintColor = .black
      btn.setImage(star, for: .normal)
      btn.isEnabled = false
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.disabled)
      snap.faces[1] = ButtonFaceOverride(style: 4)
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
      snap.captions[1] = (first: 2, title: "Tinting")
      snap.inks.removeValue(forKey: 1)
      snap.inks.removeValue(forKey: 2)
      host.buttonFace(1)
      refreshButton(btn)
      let beforeLabel = btn.titleLabel.map(samplePixels) ?? (dark: 0, bright: 0)
      let beforeImage = btn.imageView.map(samplePixels) ?? (dark: 0, bright: 0)
      check(
        beforeLabel.bright > 50 && beforeLabel.dark == 0 && beforeImage.bright > 50
          && beforeImage.dark == 0,
        "initial black ancestor tint must render bright foreground (label=\(beforeLabel), image=\(beforeImage))"
      )
      host.tintColor = .white
      btn.layoutIfNeeded()
      let afterLabel = btn.titleLabel.map(samplePixels) ?? (dark: 0, bright: 0)
      let afterImage = btn.imageView.map(samplePixels) ?? (dark: 0, bright: 0)
      check(
        afterLabel.dark > 50 && afterLabel.bright == 0 && afterImage.dark > 50
          && afterImage.bright == 0,
        "ancestor tint flip left disabled filled button foreground undrawn (label=\(afterLabel), image=\(afterImage))"
      )

      // 8. Platform-automatic ButtonFaceOverride surgical overrides:
      //    sizes 1..=4, RTL contentInsets, imagePlacement/imagePadding, cornerStyle/cornerRadius,
      //    textAlign, lineBreak, and glass vs non-glass monochrome symbol tinting.
      host.tintColor = nil
      btn.isEnabled = true
      snap.effects.removeValue(forKey: 1)
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable)
      var defaultGray = UIButton.Configuration.gray()
      defaultGray.buttonSize = .small
      // Partial top+left inset in LTR keeps UIKit's default bottom/trailing insets.
      snap.faces[1] = ButtonFaceOverride(
        style: 2, controlSize: 2, imagePlacement: 3, flags: 1 | 8 | (1 << 4), imagePadding: 6,
        insetTop: 10, insetLeft: 14, cornerStyle: 5, textAlign: 3, lineBreak: 1)
      host.buttonFace(1)
      refreshButton(btn)
      let ltrCfg = btn.configuration!
      check(ltrCfg.buttonSize == .small, "controlSize 2 must select .small")
      check(ltrCfg.imagePlacement == .top, "imagePlacement 3 must select .top")
      check(ltrCfg.imagePadding == 6, "authored imagePadding must override default")
      check(
        ltrCfg.contentInsets.top == 10 && ltrCfg.contentInsets.leading == 14
          && ltrCfg.contentInsets.bottom == defaultGray.contentInsets.bottom,
        "partial LTR contentInsets must preserve unauthored UIKit edges")
      check(ltrCfg.cornerStyle == .capsule, "cornerStyle 5 must select .capsule")
      check(
        btn.contentHorizontalAlignment == .left && ltrCfg.titleAlignment == .leading,
        "LTR physical left align mismatch")
      check(ltrCfg.titleLineBreakMode == .byTruncatingTail, "lineBreak 1 must truncate tail")

      // Flip layoutRtl: physical left (14) maps to trailing, physical right (unauthored) keeps default leading!
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.layoutRtl)
      host.buttonFace(1)
      refreshButton(btn)
      let rtlCfg = btn.configuration!
      check(
        rtlCfg.contentInsets.trailing == 14
          && rtlCfg.contentInsets.leading == defaultGray.contentInsets.leading,
        "RTL physical left inset must map to trailing")
      check(
        btn.contentHorizontalAlignment == .left && rtlCfg.titleAlignment == .trailing,
        "RTL physical left align must set titleAlignment .trailing")

      // Fixed border-radius overrides cornerStyle, and size 1 selects .mini.
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable)
      snap.faces[1] = ButtonFaceOverride(
        style: 2, controlSize: 1, flags: 1 << 5, cornerStyle: 6, cornerRadius: 12, lineBreak: 2)
      host.buttonFace(1)
      refreshButton(btn)
      check(
        btn.configuration?.buttonSize == .mini && btn.configuration?.cornerStyle == .fixed
          && btn.configuration?.background.cornerRadius == 12
          && btn.configuration?.titleLineBreakMode == .byWordWrapping,
        "mini size, fixed cornerRadius, or word wrapping mismatch")

      // Glass vs non-glass monochrome symbolTint handling.
      btn.symbolTint = .systemOrange
      snap.faces[1] = ButtonFaceOverride(style: 2)
      host.buttonFace(1)
      check(
        btn.configuration?.image?.renderingMode == .alwaysTemplate
          && btn.configuration?.imageColorTransformer != nil,
        "non-glass monochrome symbolTint must use template imageColorTransformer")
      snap.faces[1] = ButtonFaceOverride(style: 9)
      host.buttonFace(1)
      check(
        btn.configuration?.image?.renderingMode == .alwaysOriginal
          && btn.configuration?.imageColorTransformer == nil,
        "glass monochrome symbolTint must use alwaysOriginal tinted image")
      // First transition from configuration == nil must clear any legacy state image so UIKit
      // does not migrate the template image over the tinted .alwaysOriginal glass configuration.
      btn.resetSceneConfiguration()
      btn.faceSignature = nil
      btn.setImage(star, for: .normal)
      btn.symbolTint = .systemRed
      host.buttonFace(1)
      refreshButton(btn)
      check(
        btn.configuration?.image?.renderingMode == .alwaysOriginal
          && btn.configuration?.imageColorTransformer == nil,
        "first glass configuration transition kept stale legacy image")
      btn.symbolTint = nil

      // Uncolored non-filled disabled_styled button preserves active tint foreground without double-dimming.
      btn.tintColor = .systemBlue
      btn.isEnabled = false
      snap.nodes[1] = ExactSceneNode(node: 1, flags: SceneFlag.pressable | SceneFlag.disabled)
      snap.faces[1] = ButtonFaceOverride(style: 6)
      snap.effects[1] = ExactSceneEffect(node: 1, opacity: 1, interactive: 1, disabled_styled: 1)
      snap.captions[1] = (first: 2, title: "Bordered")
      snap.inks.removeValue(forKey: 1)
      snap.inks.removeValue(forKey: 2)
      host.buttonFace(1)
      refreshButton(btn)
      check(
        btn.configuration?.titleTextAttributesTransformer != nil
          && btn.configuration?.imageColorTransformer != nil,
        "uncolored disabled_styled bordered button must preserve active tint foreground")
      let borderedAttr = btn.configuration?.titleTextAttributesTransformer?.transform(
        AttributeContainer())
      check(
        borderedAttr?.foregroundColor == UIColor.systemBlue,
        "uncolored disabled_styled bordered button must resolve active tintColor")
      btn.isEnabled = true
      snap.effects.removeValue(forKey: 1)

      host.detachMaterialHost()
      print("GLASS_BUTTON_PROBE_PASSED")
      exit(0)
    #endif
  }
}

extension UIButton.Configuration {
  @MainActor
  fileprivate func resolvedBackgroundColor(for button: UIButton) -> UIColor? {
    let updated = self.updated(for: button)
    return updated.background.resolvedBackgroundColor(for: button.tintColor)
  }
}
