import AVFoundation
import ExactAppModules
import ExactModules
import Foundation

final class VoiceModule: ExactModule {
  var inputWritten = false
  var count: Int { first?.1.count ?? 0 }
  private var first: (String, Data)?

  func recognize(context call: CallContext, args: LocalVoice_RecognizeArgs) async throws -> String {
    let path = args.path
    guard path.hasPrefix("app:/tmp/") else { return "Not temporary" }
    var bytes = try await context.readFile(path, for: call)
    if first == nil {
      first = (path, bytes)
      bytes.resetBytes(in: bytes.startIndex..<bytes.endIndex)
      throw ModuleCallError.declaredRefusal(reason: "Recognizer unavailable")
    }
    guard first?.0 == path, first?.1 == bytes else { return "Changed on retry" }
    let files = FileManager.default
    let clips = try files.contentsOfDirectory(
      at: files.temporaryDirectory, includingPropertiesForKeys: nil
    )
    .filter { $0.pathExtension == "m4a" }
    guard clips.count == 1, try Data(contentsOf: clips[0]) == bytes,
      try AVAudioFile(forReading: clips[0]).length == 48_000
    else { return "Invalid recording" }
    try await context.removeFile(path, for: call)
    guard !files.fileExists(atPath: clips[0].path) else { return "File retained" }
    do {
      _ = try await context.readFile(path, for: call)
      return "Still readable"
    } catch CocoaError.fileReadNoSuchFile {
      return "Recognized"
    }
  }
}
