import ExactAppModules
import Foundation

import struct ExactModules.CallContext

final class DiagnosticsModule: ExactModule {
  private static let identity = UUID().uuidString

  func processIdentity(
    context: CallContext, args: LocalDiagnostics_ProcessIdentityArgs
  ) async throws -> String {
    Self.identity
  }
}
