import ExactAppModules
import ExactModules

final class ProbeModule: ExactModule {
  func read(context: CallContext, args: LocalProbe_ReadArgs) async throws -> String {
    "Probe"
  }
}
