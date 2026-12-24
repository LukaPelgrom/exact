import UIKit

final class VisibilityWork { var steps = 0, samples = 0 }
// A painted layer can cover the candidate centre even when it owns no view and takes no input.
private func covers(_ layer: CALayer, _ point: CGPoint, _ window: UIWindow, _ work: VisibilityWork?)
  -> Bool
{
  work?.steps += 1
  guard !layer.isHidden, layer.opacity > 0.01 else { return false }
  let p = window.layer.convert(point, to: layer)
  if layer.masksToBounds && !layer.bounds.contains(p) { return false }
  work?.samples += 1
  var pixel = [UInt8](repeating: 0, count: 4)
  let alpha = pixel.withUnsafeMutableBytes { bytes -> UInt8 in
    guard
      let context = CGContext(
        data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { fatalError("allocate the visibility sample") }
    context.translateBy(x: -p.x, y: -p.y)
    layer.render(in: context)
    return bytes[3]
  }
  return CGFloat(alpha) * CGFloat(layer.opacity) > 250
}
private func inBoundsClipCutout<T: CALayer>(_: T, _: CGPoint) -> Bool { false }
// Native clipping and the window's hit test share one visible centre for reads and input.
func visibleCentre(_ view: UIView, work: VisibilityWork? = nil) -> CGPoint? {
  guard let window = view.window else { return nil }
  var region = view.convert(view.bounds, to: window).intersection(window.bounds)
  let ancestors = sequence(first: view, next: \.superview)
  var alpha: CGFloat = 1
  for v in ancestors {
    work?.steps += 1
    guard !v.isHidden else { return nil }
    alpha *= v.alpha
    if v.clipsToBounds { region = region.intersection(v.convert(v.bounds, to: window)) }
    if let mask = v.layer.mask { region = region.intersection(v.convert(mask.frame, to: window)) }
  }
  guard alpha > 0.01, !region.isNull, !region.isEmpty else { return nil }
  let centre = CGPoint(x: region.midX, y: region.midY)
  for v in ancestors {
    work?.steps += 1
    let layer = v.layer
    if let mask = layer.mask as? CAShapeLayer, let path = mask.path {
      let p = window.layer.convert(centre, to: mask)
      if !path.contains(p, using: mask.fillRule == .evenOdd ? .evenOdd : .winding) { return nil }
    } else if inBoundsClipCutout(layer, window.convert(centre, to: v)) {
      return nil
    }
  }
  for layer in sequence(first: view.layer, next: \.superlayer) {
    var later = false
    for sibling in layer.superlayer?.sublayers ?? [] {
      work?.steps += 1
      if sibling === layer {
        later = true
      } else if sibling.zPosition > layer.zPosition
        || (later && sibling.zPosition == layer.zPosition),
        covers(sibling, centre, window, work)
      {
        return nil
      }
    }
  }
  return centre
}
#if FIELD
  typealias ObservedEditor = TextInputView
#else
  typealias ObservedEditor = UITextField
  extension UITextField {
    var textInputIsSecure: Bool { isSecureTextEntry }
    var textInputText: String { text ?? "" }
  }
#endif
extension SessionView {
  func observedEditorText(_ field: ObservedEditor) -> String {
    hidesCapturedText(field) ? "•••" : field.textInputText
  }
  func hidesCapturedText(_ field: ObservedEditor) -> Bool {
    argument("--host-seed") != "unmasks-captured-field" && capturesPrivately(field)
  }
  func capturesPrivately(_ field: ObservedEditor) -> Bool {
    #if FIELD && DEVELOPMENT
      let id = UInt32(clamping: field.tag)
      if views[id] === field && privateFieldCaptures.contains(id) { return true }
    #endif
    return field.textInputIsSecure
  }
}
func platformTexts(_ root: UIView, _ host: SessionView, work: VisibilityWork? = nil) -> [String] {
  work?.steps += 1
  #if VECTORS
    if root is SceneVectorView {
      return root.isAccessibilityElement && visibleCentre(root, work: work) != nil
        ? [root.accessibilityLabel ?? ""].filter { !$0.isEmpty } : []
    }
  #endif
  if root is UILabel {
    var at = root.superview
    while let parent = at, parent !== host {
      work?.steps += 1
      if parent is UIButton || parent is ObservedEditor {
        return platformTexts(parent, host, work: work)
      }
      at = parent.superview
    }
  }
  if let field = root as? ObservedEditor {
    return visibleCentre(field, work: work) == nil ? [] : [host.observedEditorText(field)]
  }
  if let button = root as? UIButton {
    return visibleCentre(button, work: work) == nil
      ? [] : [button.configuration?.title ?? button.currentTitle ?? ""].filter { !$0.isEmpty }
  }
  if let label = root as? UILabel {
    return visibleCentre(label, work: work) == nil ? [] : [label.text ?? ""].filter { !$0.isEmpty }
  }
  return root.subviews.flatMap { platformTexts($0, host, work: work) }
}
extension SessionView {
  func observedTexts(_ node: UInt32, _ name: String? = nil, work: VisibilityWork? = nil) throws
    -> [String]
  {
    let target = name.map { "target `\($0)`" } ?? "node \(node)"
    guard let snapshot = snapshot, snapshot.node(node) != nil else {
      throw NSError(domain: "\(target) is absent; query a node in the current scene", code: 1)
    }
    var projected: [UInt32: UIView] = [:]
    #if NAVIGATION
      for entry in snapshot.entries {
        work?.steps += 1
        if entry.node != 0, projected[entry.node] == nil {
          projected[entry.node] = controllers[entry.visit]?.view
        }
      }
    #endif
    var pending = [node]
    var roots: [UIView] = []
    while let id = pending.popLast() {
      work?.steps += 1
      var view = views[id]
      #if NAVIGATION
        view = view ?? navigation[id]?.view ?? projected[id]
      #endif
      if let view = view {
        roots.append(view)
      } else {
        let children = snapshot.children(id)
        work?.steps += children.count
        pending.append(contentsOf: children.reversed())
      }
    }
    let texts = roots.flatMap { platformTexts($0, self, work: work) }
    guard !texts.isEmpty || roots.contains(where: { visibleCentre($0, work: work) != nil }) else {
      throw NSError(
        domain:
          "\(target) is not visible or has no visible text; uncover it, select its tab or scroll it into view",
        code: 1)
    }
    return texts
  }
}
