import Foundation

/// The app's own files that an `image`, a `video` or an `audio` can name, such as
/// `app:/data/clip.mp4`. UIKit uses the app container. AppKit also needs the bundle
/// identifier in each root.
struct ExactAppFiles {
  let home: String
  let mac: (id: String, temporary: String)?

  func root(_ name: String) -> (base: String, under: String)? {
    if let mac {
      let id = mac.id
      guard !id.isEmpty, id != ".", id != "..", !id.utf8.contains(0),
        !id.utf8.contains(UInt8(ascii: "/"))
      else { return nil }
    }
    let folder = mac.map { "\($0.id)/" } ?? ""
    switch name {
    case "data": return (home, "/Library/Application Support/\(folder)data/")
    case "cache": return (home, "/Library/Caches/\(folder)cache/")
    case "tmp":
      if let mac { return (mac.temporary, "/\(folder)") }
      return (home, "/tmp/")
    default: return nil
    }
  }

  /// Opens the regular file `name` means, and answers its path and size.
  func open(_ name: String) throws -> (file: FileHandle, path: String, size: Int) {
    // Split literal bytes so a combining mark cannot hide a separator.
    let parts = name.utf8.split(separator: UInt8(ascii: "/"), omittingEmptySubsequences: false)
      .map { String(decoding: $0, as: UTF8.self) }
    guard parts.count >= 3, parts[0] == "app:",
      !name.utf8.contains(0), !name.utf8.contains(UInt8(ascii: "\\")),
      !name.utf8.contains(UInt8(ascii: "%")),
      parts.dropFirst(2).allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." }),
      let root = root(parts[1])
    else { throw CocoaError(.fileReadInvalidFileName) }

    // Resolve system aliases such as /var only in the base directory.
    guard let base = realpath(root.base, nil) else {
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
    }
    let dir = String(cString: base) + root.under
    free(base)
    let path = dir + parts.dropFirst(2).joined(separator: "/")
    guard let resolved = realpath(path, nil) else {
      throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
    }
    defer { free(resolved) }
    guard String(cString: resolved).utf8.starts(with: dir.utf8) else {
      throw CocoaError(.fileReadNoPermission)
    }
    // A component can change after realpath. Refuse links throughout the open and hand ImageIO
    // bytes from that descriptor so it never reopens a mutable path.
    let fd = Darwin.open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW_ANY | O_NONBLOCK)
    guard fd >= 0 else { throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno)) }
    let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    var info = stat()
    guard fstat(fd, &info) == 0, info.st_mode & mode_t(S_IFMT) == mode_t(S_IFREG)
    else { throw CocoaError(.fileReadCorruptFile) }
    return (file, path, Int(info.st_size))
  }

  /// The file for a player, which opens it again by its path. Only the app writes under its
  /// roots, so only the app itself could put a link there in between.
  func url(_ name: String) -> URL? {
    (try? open(name)).map { URL(fileURLWithPath: $0.path) }
  }

  static func bundledMedia(_ name: String, in bundle: URL) -> URL? {
    let path = name.hasPrefix("assets/") ? String(name.dropFirst(7)) : name
    let parts = path.split(separator: "/", omittingEmptySubsequences: false)
    guard !path.isEmpty, !path.contains("%"), !path.contains("\\"),
      !parts.contains(where: { $0.isEmpty || $0.hasPrefix(".") })
    else { return nil }
    let root = bundle.appendingPathComponent("assets").resolvingSymlinksInPath()
    let file = root.appendingPathComponent(path).resolvingSymlinksInPath()
    guard file.path.hasPrefix(root.path + "/"), FileManager.default.fileExists(atPath: file.path)
    else { return nil }
    return file
  }
}
