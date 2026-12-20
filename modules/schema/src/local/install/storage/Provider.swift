import ExactAppModules
import Foundation

import struct ExactModules.CallContext

final class StorageModule: ExactModule {
  func listFiles(
    context: CallContext, args: LocalStorage_ListFilesArgs
  ) async throws -> [String] {
    try await files(args.cache) { try $0.list() }
  }

  func readFile(
    context: CallContext, args: LocalStorage_ReadFileArgs
  ) async throws -> [UInt8] {
    let name = args.name
    return try await files(args.cache) { try Array($0.read(name)) }
  }

  func writeFile(
    context: CallContext, args: LocalStorage_WriteFileArgs
  ) async throws -> Bool {
    let (name, data, append) = (args.name, args.data, args.append)
    return try await files(args.cache) {
      try $0.write(name, Data(data), append: append)
      return true
    }
  }

  func removeFile(
    context: CallContext, args: LocalStorage_RemoveFileArgs
  ) async throws -> Bool {
    let name = args.name
    return try await files(args.cache) { try $0.remove(name) }
  }

  private func files<T: Sendable>(
    _ cache: Bool, _ use: @escaping @Sendable (AppFiles) throws -> T
  ) async throws -> T {
    guard let id = Bundle.main.bundleIdentifier else { throw CocoaError(.fileWriteInvalidFileName) }
    let task = Task.detached {
      let base = try FileManager.default.url(
        for: cache ? .cachesDirectory : .applicationSupportDirectory,
        in: .userDomainMask, appropriateFor: nil, create: true)
      let files = AppFiles(root: base.appendingPathComponent(id + ".files", isDirectory: true))
      return try files.locked(use)
    }
    return try await withTaskCancellationHandler {
      try await task.value
    } onCancel: {
      task.cancel()
    }
  }
}
