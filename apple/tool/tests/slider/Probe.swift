import UIKit

func linksSliderText() -> Bool { true }

final class Snapshot {
  var item = ExactSceneNode()
  var form = ExactSceneFormControl(node: 7, flags: 4, value: 4, min: 2, max: 9, step: 2)
  var valueText = ""
  var blocked = false
  var revision: UInt64 = 1
  func node(_ id: UInt32) -> ExactSceneNode? { id == 7 ? item : nil }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    id == 7 && table == .formcontrol ? form as? T : nil
  }
  func name(_ id: UInt32) -> String { "Level" }
  func text(_ id: UInt32) -> String { id == 7 ? valueText : "" }
  func inert(_ id: UInt32) -> Bool { blocked }
  func nativeTarget(_ id: UInt32) -> ExactSceneTarget? {
    ExactSceneTarget(revision: revision, node: id, generation: item.generation)
  }
}

final class SessionView: UIView {
  var views: [UInt32: UIView] = [:]
  var snapshot: Snapshot?
  var events: [SceneNativeEvent] = []
  var values: [Float] = []
  var revisions: [UInt64] = []
  @discardableResult func nativeInput(
    _ target: ExactSceneTarget, _ kind: SceneNativeEvent, value: String
  ) -> Bool {
    precondition(target.node == 7 && target.generation == snapshot?.item.generation)
    events.append(kind)
    values.append(Float(value)!)
    revisions.append(target.revision)
    return true
  }
}

@main
struct Probe {
  @MainActor static func main() {
    let host = SessionView()
    let snap = Snapshot()
    snap.item.node = 7
    snap.item.generation = 1
    let type: UIView.Type = SceneSlider.self
    let slider = type.init() as! SceneSlider
    slider.tag = 7
    // A standalone probe has no UIApplication to route sendActions.
    func fire(_ event: UIControl.Event) {
      let actions = slider.actions(forTarget: slider, forControlEvent: event) ?? []
      precondition(actions.count == 1)
      _ = slider.perform(Selector(actions[0]))
    }
    host.views[7] = slider
    host.snapshot = snap
    host.syncSliderFace(7)
    slider.tintColor = .red
    precondition(slider.minimumTrackTintColor == .red)
    precondition(slider.minimumValue == 2 && slider.maximumValue == 9 && slider.value == 4)
    precondition(slider.accessibilityLabel == "Level" && Float(slider.accessibilityValue!) == 4)
    precondition(slider.accessibilityTraits.contains(.adjustable))
    precondition(host.events.isEmpty)
    for end: UIControl.Event in [.touchUpInside, .touchUpOutside, .touchCancel] {
      let start = host.events.count
      fire(.touchDown)
      slider.value = 5
      fire(.valueChanged)
      slider.value = 6.1
      fire(.valueChanged)
      snap.revision += 1
      host.syncSliderFace(7)
      precondition(slider.value == 6)
      slider.value = 9
      fire(.valueChanged)
      fire(end)
      guard host.events[start...] == [.controlinput, .controlinput, .controlchange] else {
        exit(42)
      }
      precondition(host.values[start...] == [6, 8, 8])
      precondition(host.revisions.last == snap.revision)
      host.syncSliderFace(7)
    }
    snap.valueText = "Low"
    host.syncSliderFace(7)
    precondition(slider.accessibilityValue == "Low")
    slider.accessibilityIncrement()
    precondition(slider.accessibilityValue == "6.0")
    snap.form.value = 6
    snap.valueText = "Medium"
    host.syncSliderFace(7)
    precondition(slider.accessibilityValue == "Medium")
    precondition(
      slider.accessibilityLabel == "Level" && slider.accessibilityTraits.contains(.adjustable))
    snap.item.generation += 1
    precondition(slider.accessibilityValue == "6.0")
    snap.valueText = ""
    host.syncSliderFace(7)
    precondition(slider.accessibilityValue == "6.0")
    slider.accessibilityDecrement()
    precondition(host.values.suffix(4) == [6, 6, 4, 4])
    fire(.touchDown)
    slider.value = 6
    fire(.valueChanged)
    // A continuous range can publish a different value within the old step.
    snap.form.step = 0
    snap.form.value = 6.25
    snap.valueText = "Six and a quarter"
    host.syncSliderFace(7)
    precondition(slider.accessibilityValue == "6.0")
    fire(.touchUpInside)
    snap.form.value = 4
    snap.valueText = "Four"
    host.syncSliderFace(7)
    precondition(slider.accessibilityValue == "Four")
    slider.value = 4.25
    fire(.valueChanged)
    precondition(slider.accessibilityValue == "4.25")
    precondition(host.events.suffix(2) == [.controlinput, .controlchange])
    precondition(host.values.suffix(2) == [4.25, 4.25])
    let count = host.events.count
    fire(.touchDown)
    snap.item.generation += 1
    slider.value = 6
    fire(.valueChanged)
    host.syncSliderFace(7)
    fire(.touchUpInside)
    precondition(slider.value == 4 && host.events.count == count)
    snap.blocked = true
    slider.value = 5
    fire(.valueChanged)
    snap.item.flags = SceneFlag.disabled
    snap.blocked = false
    host.syncSliderFace(7)
    precondition(!slider.isEnabled)
    slider.value = 7
    fire(.valueChanged)
    precondition(host.events.count == count)

    snap.item.flags = 0
    // The same tick can mean a different percentage when only the maximum changes.
    func changeMaximum(
      from live: Float, to published: Float, step: Float, thumb: Float, text: String
    ) {
      snap.form = ExactSceneFormControl(
        node: 7, flags: 4, value: 0, min: 0, max: live, step: step)
      host.syncSliderFace(7)
      fire(.touchDown)
      slider.value = thumb
      fire(.valueChanged)
      snap.form.max = published
      snap.form.value = thumb
      snap.valueText = text
      host.syncSliderFace(7)
      let tracking = slider.accessibilityValue
      fire(.touchUpInside)
      let released = slider.accessibilityValue
      precondition(
        tracking == String(slider.value) && released == tracking,
        "Read \(tracking!) then \(released!)")
      host.syncSliderFace(7)
      precondition(slider.accessibilityValue == text)
    }
    changeMaximum(from: 1, to: 2, step: 0.1, thumb: 0.9, text: "45 percent")
    changeMaximum(from: 10, to: 5, step: 1, thumb: 5, text: "100 percent")

    // Use integer hundredths for scene replies, independent of the slider's Float arithmetic.
    for low in [0, -100] {
      for step in [10, 1, 25, 30] {
        let stops = stride(from: low, through: 100, by: step).map { Float($0) / 100 }
        let minimum = Float(low) / 100
        snap.form = ExactSceneFormControl(
          node: 7, flags: 4, value: minimum, min: minimum, max: 1, step: Float(step) / 100)
        snap.valueText = "Minimum"
        host.syncSliderFace(7)
        for reply in stops.dropFirst() + [minimum] {
          fire(.touchDown)
          slider.value = reply == stops.last ? 1 : reply
          fire(.valueChanged)
          host.syncSliderFace(7)
          precondition(slider.accessibilityValue == String(slider.value))
          // The reply can arrive during tracking, with no further revision on release.
          snap.form.value = reply
          snap.valueText = "Level \(reply)"
          host.syncSliderFace(7)
          fire(.touchUpInside)
          precondition(
            slider.accessibilityValue == snap.valueText,
            "step \(snap.form.step), thumb \(slider.value), scene \(reply), read \(slider.accessibilityValue!)"
          )
        }
      }
    }
  }
}
