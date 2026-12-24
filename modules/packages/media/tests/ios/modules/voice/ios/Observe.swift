import UIKit

extension VoiceModule {
  var ready: Bool {
    Task { await exercise() }
    return true
  }

  private func exercise() async {
    let center = NotificationCenter.default
    let token = center.addObserver(forName: .init("VoiceInputWritten"), object: nil, queue: .main) {
      [weak self] _ in
      MainActor.assumeIsolated { self?.inputWritten = true }
    }
    defer { center.removeObserver(token) }
    var stage = "Record"
    let deadline = ContinuousClock.now + .seconds(22)
    while ContinuousClock.now < deadline {
      let views = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        .filter { $0.activationState == .foregroundActive }
        .compactMap(\.keyWindow).flatMap { $0.descendants }
      func button(_ label: String) -> UIButton? {
        views.compactMap { $0 as? UIButton }.first {
          $0.accessibilityLabel == label && $0.isEnabled
        }
      }
      func shows(_ text: String) -> Bool {
        views.contains { $0.accessibilityLabel == text || ($0 as? UILabel)?.text == text }
      }
      switch stage {
      case "Record":
        if let record = button("Record") {
          record.sendActions(for: .touchUpInside)
          stage = "Stop"
        }
      case "Stop":
        if inputWritten, shows("Half"), let stop = button("Stop") {
          stop.sendActions(for: .touchUpInside)
          stage = "Recognize"
        }
      case "Recognize", "Retry":
        if shows("Silent"), let attempt = button("Recognize"),
          stage == "Recognize" || shows("Retry")
        {
          attempt.sendActions(for: .touchUpInside)
          stage = stage == "Recognize" ? "Retry" : "Recognized"
        }
      case "Recognized":
        if shows("Recognized"), let record = button("Record") {
          record.sendActions(for: .touchUpInside)
          stage = "Restart"
        }
      case "Restart":
        if shows("Half") {
          center.post(name: .init("InterruptVoice"), object: nil)
          stage = "Interrupt"
        }
      case "Interrupt":
        if shows("Silent"), let observe = button("Observe") {
          observe.sendActions(for: .touchUpInside)
          stage = "Idle"
        }
      default:
        if shows("Idle") {
          report("Recognized")
          return
        }
      }
      try? await Task.sleep(for: .milliseconds(100))
    }
    report("Waiting for " + stage)
  }

  private func report(_ status: String) {
    let data = try! JSONSerialization.data(withJSONObject: ["status": status, "bytes": count])
    try! data.write(
      to: URL.documentsDirectory.appendingPathComponent("recording.json"), options: .atomic)
  }
}

extension UIView {
  fileprivate var descendants: [UIView] { [self] + subviews.flatMap(\.descendants) }
}
