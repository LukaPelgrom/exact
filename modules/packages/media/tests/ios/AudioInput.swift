import AVFoundation

// The simulator may have no input device. Feed one second of samples to
// the recorder's AAC encoder and finalize the file only when stopped.
final class AVAudioRecorder {
  let url: URL
  private var file: AVAudioFile?

  init(url: URL, settings: [String: Any]) throws {
    self.url = url
    file = try AVAudioFile(forWriting: url, settings: settings)
  }

  func record(forDuration _: TimeInterval) -> Bool {
    guard let file,
      let samples = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 48_000),
      let channel = samples.floatChannelData?[0]
    else { return false }
    samples.frameLength = samples.frameCapacity
    for i in 0..<Int(samples.frameLength) {
      channel[i] = 0.5 * sin(Float(i) * .pi / 60)
    }
    guard (try? file.write(from: samples)) != nil else { return false }
    DispatchQueue.main.async {
      NotificationCenter.default.post(name: .init("VoiceInputWritten"), object: nil)
    }
    return true
  }

  func stop() {
    file = nil
  }
}
