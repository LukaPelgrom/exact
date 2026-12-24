import Foundation

struct ShareInbox {
  let directory: URL

  static func shared(_ group: String) throws -> Self {
    guard let root = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
    else { throw CocoaError(.fileNoSuchFile) }
    let directory = root.appendingPathComponent("Text", isDirectory: true)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    return ShareInbox(directory: directory)
  }

  static func text(_ value: NSSecureCoding?) -> String? {
    if let text = value as? NSAttributedString { return text.string }
    if let data = value as? Data, data.count <= 65536 { return String(data: data, encoding: .utf8) }
    return value as? String
  }

  func pending() throws -> [URL] {
    try FileManager.default.contentsOfDirectory(
      at: directory, includingPropertiesForKeys: nil, options: .skipsHiddenFiles
    ).filter { $0.pathExtension == "txt" }
  }

  func save(_ text: String) throws {
    guard !text.isEmpty, text.utf8.count <= 65536 else { throw CocoaError(.fileReadTooLarge) }
    // Separate extensions can save at once. Assign the next position under the same lock
    // as the capacity check so changing the device clock cannot reorder the inbox.
    let lock = open(directory.path, O_RDONLY)
    guard lock >= 0 else { throw CocoaError(.fileWriteUnknown) }
    defer { close(lock) }
    guard flock(lock, LOCK_EX) == 0 else { throw CocoaError(.fileWriteUnknown) }
    let files = try pending()
    let last = files.compactMap { Int64($0.lastPathComponent.prefix(19)) }.max() ?? 0
    guard files.count < 32, last < Int64.max else { throw CocoaError(.fileWriteOutOfSpace) }
    let name = String(format: "%019lld", last + 1) + "-\(UUID().uuidString).txt"
    try Data(text.utf8).write(
      to: directory.appendingPathComponent(name), options: [.atomic, .completeFileProtection])
  }

  func deliver(_ open: (String) async -> Bool) async throws {
    for file in try pending().sorted(by: { $0.lastPathComponent < $1.lastPathComponent }) {
      guard let handle = try? FileHandle(forReadingFrom: file) else { continue }
      defer { try? handle.close() }
      // A second foreground transition can race delivery of the first.
      guard flock(handle.fileDescriptor, LOCK_EX | LOCK_NB) == 0,
        FileManager.default.fileExists(atPath: file.path)
      else { return }
      guard let data = try handle.read(upToCount: 65537), data.count <= 65536,
        let text = String(data: data, encoding: .utf8)
      else {
        try FileManager.default.removeItem(at: file)
        continue
      }
      if await open(text) { try FileManager.default.removeItem(at: file) }
      return
    }
  }
}
