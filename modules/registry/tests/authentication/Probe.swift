import AuthenticationServices
import ExactModules
import Foundation

// Shadow the SDK presentation types so the probe can run without a window or browser.
typealias ASWebAuthenticationSession = FixtureSession
typealias ASPresentationAnchor = NSObject
protocol ASWebAuthenticationPresentationContextProviding: AnyObject {}

@MainActor
final class FixtureReply {
  let sink: CheckedContinuation<URL, Error>
  init(_ sink: CheckedContinuation<URL, Error>) { self.sink = sink }
  func send(_ value: URL) {
    MainActor.preconditionIsolated()
    sink.resume(returning: value)
  }
  func fail(_ error: Error) {
    MainActor.preconditionIsolated()
    sink.resume(throwing: error)
  }
}

@MainActor
public final class ExactModuleContext {
  func sdk(_ call: CallContext, grant: String) throws { precondition(grant == "auth.redirect") }
  func present(
    _ call: CallContext,
    start: @MainActor (NSObject, FixtureReply) throws -> () -> Void
  ) async throws -> URL {
    try await withCheckedThrowingContinuation { sink in
      do { _ = try start(NSObject(), FixtureReply(sink)) } catch { sink.resume(throwing: error) }
    }
  }
}

@main
struct Probe {
  @MainActor static func main() async throws {
    let context = ExactModuleContext()
    let call = CallContext(
      sessionId: 1, generation: 1, owner: 1, requestId: 1, origin: .userGesture,
      userActivation: true, foreground: true)
    func run(_ path: String) async throws -> URL {
      try await context.authenticate(
        call, start: URL(string: "https://example.invalid/" + path)!,
        callback: URL(string: "org.example.auth://return")!)
    }
    let reply = try await run("ok")
    precondition(reply.query?.hasSuffix("&code=fixture") == true)
    for invalid in ["mismatch", "duplicate", "route", "slash", "fragment"] {
      do {
        _ = try await run(invalid)
        fatalError("Invalid callback accepted for \(invalid)")
      } catch ModuleCallError.declaredRefusal {}
    }
    do {
      _ = try await run("cancel")
      fatalError("Cancellation ignored")
    } catch let error as URLError { precondition(error.code == .cancelled) }
  }
}
