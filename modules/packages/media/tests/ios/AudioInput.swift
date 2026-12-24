import AVFoundation

// The simulator may have no input device. Feed one second of samples to
// the recorder's AAC encoder and finalize the file only when stopped.
final class AVAudioRecorder: AVFoundation.AVAudioRecorder, @unchecked Sendable {
  private var file: AVAudioFile?
  private(set) var limit: TimeInterval = 0
  var beforeStop: (@Sendable () -> Void)?

  override init(url: URL, settings: [String: Any]) throws {
    try super.init(url: url, settings: settings)
    file = try AVAudioFile(forWriting: url, settings: settings)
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
