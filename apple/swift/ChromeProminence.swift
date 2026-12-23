@MainActor
func applyBarProminence(_ item: UIBarButtonItem, _ scene: Snapshot, _ id: UInt32) {
  guard #available(iOS 26, *), item.customView == nil else { return }
  let prominent = sceneButtonFace(scene, id)?.style == ButtonFaceOverride.borderedProminent
  let style: UIBarButtonItem.Style = prominent ? .prominent : .plain
  if item.style != style { item.style = style }
}
