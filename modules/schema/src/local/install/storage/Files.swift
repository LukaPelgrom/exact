import Darwin
import Foundation

struct AppFiles {
  let root: URL
  private let manager = FileManager.default

  // A second window or application instance may append to the same queue.
  func locked<T>(_ use: (AppFiles) throws -> T) throws -> T {
    try manager.createDirectory(at: root, withIntermediateDirectories: true)
    let fd = open(root.path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW)
    guard fd >= 0 else { throw CocoaError(.fileReadNoPermission) }
    defer { close(fd) }
    guard flock(fd, LOCK_EX) == 0 else { throw CocoaError(.fileLocking) }
    try Task.checkCancellation()
    return try use(self)
  }

  private func file(_ name: String) throws -> (URL, Bool) {
    guard
      name.range(of: #"\A[A-Za-z0-9_-][A-Za-z0-9._-]{0,190}\z"#, options: .regularExpression) != nil
    else { throw CocoaError(.fileWriteInvalidFileName) }
    let path = root.appendingPathComponent(name)
    do {
      let attrs = try manager.attributesOfItem(atPath: path.path)
      guard attrs[.type] as? FileAttributeType == .typeRegular else {
        throw CocoaError(.fileReadNoPermission)
      }
      return (path, true)
    } catch CocoaError.fileReadNoSuchFile {
      return (path, false)
    }
  }

  func list() throws -> [String] {
    try manager.contentsOfDirectory(atPath: root.path).filter {
      (try? file($0).1) == true
    }.sorted()
  }

  func read(_ name: String) throws -> Data {
    try Data(contentsOf: file(name).0)
  }

  func write(_ name: String, _ bytes: Data, append: Bool) throws {
    let (path, exists) = try file(name)
    var data = append && exists ? try Data(contentsOf: path) : Data()
    data.append(bytes)
    try data.write(to: path, options: .atomic)
  }

  func remove(_ name: String) throws -> Bool {
    let (path, exists) = try file(name)
    if exists { try manager.removeItem(at: path) }
    return exists
  }
}
