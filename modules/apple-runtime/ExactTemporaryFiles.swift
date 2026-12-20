import ExactModules
import Foundation
import ObjectiveC

@_spi(Recorder) public protocol ExactTemporaryFiles: AnyObject, Sendable {
  func readFile(_ path: String) async throws -> Data
  func removeFile(_ path: String) async throws
}

extension ExactModuleContext {
  private static let filesKey = NSObject()

  private static func key() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(filesKey).toOpaque())
  }

  @_spi(Recorder) public func register(_ files: any ExactTemporaryFiles, for call: CallContext)
    throws
  {
    let host = try sdk(call, grant: "media.microphone")
    objc_setAssociatedObject(host, Self.key(), files, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  private func files(_ call: CallContext, _ grant: String) throws -> any ExactTemporaryFiles {
    let host = try sdk(call, grant: grant)
    guard let files = objc_getAssociatedObject(host, Self.key()) as? any ExactTemporaryFiles
    else { throw CocoaError(.fileReadNoSuchFile) }
    return files
  }

  public func readFile(_ path: String, for call: CallContext) async throws -> Data {
    let bytes = try await files(call, "fs.read").readFile(path)
    _ = try sdk(call, grant: "fs.read")
    return bytes
  }

  public func removeFile(_ path: String, for call: CallContext) async throws {
    try await files(call, "fs.write").removeFile(path)
  }
}
