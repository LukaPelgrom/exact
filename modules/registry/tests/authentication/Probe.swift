import AuthenticationServices
import ExactModules
import Foundation

// Shadow the SDK presentation types so the probe can run without a window or browser.
typealias ASWebAuthenticationSession = FixtureSession
typealias ASPresentationAnchor = NSObject
protocol ASWebAuthenticationPresentationContextProviding: AnyObject {}
extension FixturePresenter: ASWebAuthenticationPresentationContextProviding {}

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
    // The host adds state after the provider's query, as written.
    let query =
      "login_hint=user%2Btag%40example.com&nonce=q%2B%2Fw%3D%3D&raw=caf%E9&scope=openid+email&empty="
    let kept = try await run("query?" + query)
    precondition(kept.query?.hasSuffix("&code=fixture") == true)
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

    let callback = "org.example.auth://return"
    let presenter = FixturePresenter()
    let session = ExactAuthSessionSlice(allowedCallbacks: [callback], anchorProvider: { presenter })
    func open(_ path: String) async throws -> AuthResult {
      try await session.openAuthSession(
        context: call,
        args: ExactAuthSession_OpenAuthSessionArgs(
          url: "https://example.invalid/\(path)?state=s1", callback: callback, state: "s1",
          ephemeral: true))
    }
    let result = try await open("ok")
    precondition(result.callbackUrl == "\(callback)?state=s1&code=fixture")
    do {
      _ = try await open("mismatch")
      fatalError("Mismatched state accepted")
    } catch ModuleCallError.custom(let code, _) { precondition(code == "StateMismatch") }
    do {
      _ = try await open("dismiss")
      fatalError("Browser dismissal ignored")
    } catch ModuleCallError.cancelled(let id) { precondition(id == call.requestId) }

    @MainActor func hold() async -> (Task<AuthResult, Error>, @Sendable () -> Void) {
      let (replies, started) = AsyncStream<@Sendable () -> Void>.makeStream()
      presenter.onStart = { started.yield($0) }
      let task = Task {
        defer { started.finish() }
        return try await open("hold")
      }
      for await reply in replies { return (task, reply) }
      fatalError("The browser never started")
    }

    // Deliver the cancelled request's reply while the next sheet is open.
    let (first, stale) = await hold()
    first.cancel()
    do {
      _ = try await first.value
      fatalError("Task cancellation ignored")
    } catch ModuleCallError.cancelled(let id) { precondition(id == call.requestId) }
    let (second, active) = await hold()
    await Task.detached(operation: stale).value
    do {
      _ = try await open("ok")
      fatalError("A late reply released the next sheet")
    } catch ModuleCallError.busy(let resource) { precondition(resource == "auth-sheet") }
    active()
    let next = try await second.value
    precondition(next == result)
  }
}
