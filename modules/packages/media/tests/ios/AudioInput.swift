import AVFoundation

// The simulator may have no input device. Feed one second of samples to
// the recorder's AAC encoder and finalize the file only when stopped.
final class AVAudioRecorder: AVFoundation.AVAudioRecorder, @unchecked Sendable {
  override var isMeteringEnabled: Bool {
    didSet { precondition(!isMeteringEnabled || isRecording, "Metering a stopped recorder") }
  }
  private var interrupted = false
  override var isRecording: Bool { file != nil && !interrupted }
  @objc private func interrupt() { interrupted = true }
  private var measured = false
  override func updateMeters() { measured = isMeteringEnabled }
  override func peakPower(forChannel channel: Int) -> Float {
    measured && channel == 0 ? -6.0206 : -160
  }

  private var file: AVAudioFile?
  private(set) var limit: TimeInterval = 0
  var beforeStop: (@Sendable () -> Void)?

  override init(url: URL, settings: [String: Any]) throws {
    try super.init(url: url, settings: settings)
    file = try AVAudioFile(forWriting: url, settings: settings)
    NotificationCenter.default.addObserver(
      self, selector: #selector(interrupt), name: .init("InterruptVoice"), object: nil)
  }

  override func record(forDuration duration: TimeInterval) -> Bool {
    limit = duration
    guard let file,
      let samples = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 48_000),
      let channel = samples.floatChannelData?[0]
    else { return false }
    samples.frameLength = samples.frameCapacity
    for i in 0..<Int(samples.frameLength) {
      channel[i] = 0.5 * sin(Float(i) * .pi / 60)
    }
    guard (try? file.write(from: samples)) != nil else { return false }
    NotificationCenter.default.post(name: .init("VoiceInputWritten"), object: self)
    return true
  }

  override func stop() {
    beforeStop?()
    file = nil
  }
}
