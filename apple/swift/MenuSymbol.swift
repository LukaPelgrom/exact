import UIKit

struct MenuSymbol: Equatable {
  let source: String
  let style: ExactSceneImageStyle?

  static func == (lhs: Self, rhs: Self) -> Bool {
    guard lhs.source == rhs.source else { return false }
    guard let a = lhs.style, let b = rhs.style else { return lhs.style == nil && rhs.style == nil }
    return withUnsafeBytes(of: a) { bytes in withUnsafeBytes(of: b) { bytes.elementsEqual($0) } }
  }
}

@MainActor
func menuSymbol(_ host: SessionView, _ scene: Snapshot, _ id: UInt32, render: Bool)
  -> (key: MenuSymbol?, image: UIImage?)
{
  var ids = [id] + scene.children(id)
  guard let (node, source, style) = host.buttonSymbolEntry(scene, &ids),
    ((scene.row(node, .authored) as ExactSceneAuthored?)?.state ?? 0) & SceneState.displayNone == 0
  else { return (nil, nil) }
  return (
    MenuSymbol(source: source, style: style), render ? host.styledButtonSymbol(source, style) : nil
  )
}
