import UIKit

final class SceneSlider: UISlider {
  fileprivate weak var host: SessionView?
  fileprivate var identity: (node: UInt32, generation: UInt32) = (0, 0)
  fileprivate var step: Float = 0
  fileprivate var lastValue: Float = 0
  fileprivate var dragStart: Float?

  override init(frame: CGRect) {
    super.init(frame: frame)
    addTarget(self, action: #selector(begin), for: .touchDown)
    addTarget(self, action: #selector(moved), for: .valueChanged)
    addTarget(self, action: #selector(end), for: [.touchUpInside, .touchUpOutside, .touchCancel])
  }

  required init?(coder: NSCoder) { preconditionFailure("create sliders programmatically") }

  override func tintColorDidChange() {
    super.tintColorDidChange()
    minimumTrackTintColor = tintColor
  }

  override var accessibilityTraits: UIAccessibilityTraits {
    get { super.accessibilityTraits.union(.adjustable) }
    set { super.accessibilityTraits = newValue }
  }

  override var accessibilityValue: String? {
    get {
      // A drag or an accessibility adjustment can be ahead of the displayed revision.
      let (id, generation) = identity
      guard linksSliderText(), let scene = host?.snapshot, scene.node(id)?.generation == generation,
        let form: ExactSceneFormControl = scene.row(id, .formcontrol),
        form.min == minimumValue, form.max == maximumValue, form.step == step,
        step > 0 ? tick(form.value) == tick(lastValue) : form.value == lastValue
      else { return String(lastValue) }
      let text = scene.text(id)
      return text.isEmpty ? String(lastValue) : text
    }
    set { super.accessibilityValue = newValue }
  }

  private func send(_ event: SceneNativeEvent) {
    let (id, generation) = identity
    guard isEnabled, let host, host.views[id] === self, let scene = host.snapshot,
      !scene.inert(id), let node = scene.node(id), node.generation == generation,
      node.flags & SceneFlag.disabled == 0, let target = scene.nativeTarget(id)
    else { return }
    host.nativeInput(target, event, value: String(lastValue))
  }

  override func accessibilityIncrement() { adjust(1) }
  override func accessibilityDecrement() { adjust(-1) }
  private func adjust(_ direction: Float) {
    guard isEnabled else { return }
    value += direction * (step > 0 ? step : (maximumValue - minimumValue) / 10)
    moved()
  }

  @objc private func begin() { dragStart = lastValue }

  private func tick(_ x: Float) -> Float { ((x - minimumValue) / step).rounded() }

  @objc private func moved() {
    if isTracking && dragStart == nil { begin() }
    if step > 0 {
      let snapped = tick(value) * step + minimumValue
      value = snapped > maximumValue.nextUp ? snapped - step : snapped
    }
    guard value != lastValue else { return }
    lastValue = value
    let discrete = dragStart == nil
    send(.controlinput)
    if discrete { send(.controlchange) }
  }

  @objc private func end() {
    let start = dragStart
    dragStart = nil
    if let start, start != lastValue { send(.controlchange) }
  }
}

extension SessionView {
  func syncSliderFace(_ id: UInt32) {
    guard let slider = views[id] as? SceneSlider, let snapshot, let node = snapshot.node(id),
      let form: ExactSceneFormControl = snapshot.row(id, .formcontrol)
    else { return }
    slider.host = self
    slider.isEnabled = node.flags & SceneFlag.disabled == 0 && !snapshot.inert(id)
    if !slider.isEnabled || slider.identity != (id, node.generation) { slider.dragStart = nil }
    slider.identity = (id, node.generation)
    slider.accessibilityLabel = snapshot.name(id)
    slider.minimumTrackTintColor = slider.tintColor
    // While UIKit owns the thumb, an earlier input can still be coming back through the scene.
    guard slider.dragStart == nil else { return }
    slider.minimumValue = form.min
    slider.maximumValue = form.max
    slider.step = form.step
    slider.value = form.value
    slider.lastValue = slider.value
  }
}
