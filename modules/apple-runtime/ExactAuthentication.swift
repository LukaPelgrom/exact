import AuthenticationServices
import ExactModules
import Foundation

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

@MainActor
private final class AuthenticationAnchor: NSObject, ASWebAuthenticationPresentationContextProviding
{
  let window: ASPresentationAnchor
  init(_ window: ASPresentationAnchor) { self.window = window }
  func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
    window
  }
}

extension ExactModuleContext {
  /// Start a browser flow on the window that issued the action. The OS callback
  /// belongs to this session, and state also binds the redirect to this request.
  public func authenticate(
    _ call: CallContext, start: URL, callback: URL
  ) async throws -> URL {
    _ = try sdk(call, grant: "auth.redirect")
    let schemes =
      Bundle.main.object(forInfoDictionaryKey: "ExactAuthenticationSchemes") as? [String] ?? []
    guard let scheme = callback.scheme?.lowercased(), schemes.contains(scheme),
      callback.user == nil,
      callback.password == nil, callback.query == nil, callback.fragment == nil,
      var request = URLComponents(url: start, resolvingAgainstBaseURL: false),
      request.scheme == "https", request.host != nil,
      !(request.queryItems ?? []).contains(where: { $0.name == "state" })
    else {
      throw ModuleCallError.invalidArgument(
        field: "start", detail: "Use HTTPS, a registered callback, and leave state to the host")
    }
    let token = UUID().uuidString
    // Keep the provider's query as written: `queryItems` would decode and re-encode it.
    request.percentEncodedQueryItems =
      (request.percentEncodedQueryItems ?? []) + [URLQueryItem(name: "state", value: token)]
    guard let url = request.url else {
      throw ModuleCallError.declaredRefusal(reason: "Invalid authorization URL")
    }
    return try await present(call) { presenter, reply in
      #if os(macOS)
        let context = AuthenticationAnchor(presenter)
      #else
        guard let window = presenter.viewIfLoaded?.window else {
          throw ModuleCallError.cancelled(requestId: call.requestId)
        }
        let context = AuthenticationAnchor(window)
      #endif
      let session = ASWebAuthenticationSession(url: url, callbackURLScheme: scheme) {
        @Sendable response, error in
        Task { @MainActor in
          if let error {
            reply.fail(error)
            return
          }
          do {
            try reply.send(
              Self.checkedAuthorizationResponse(response, callback: callback, state: token))
          } catch {
            reply.fail(error)
          }
        }
      }
      session.presentationContextProvider = context
      guard session.start() else { throw ModuleCallError.busy(resource: "authentication") }
      return { [context] in
        withExtendedLifetime(context) { session.cancel() }
      }
    }
  }

  static func checkedAuthorizationResponse(_ response: URL?, callback: URL, state: String) throws
    -> URL
  {
    guard let response, var result = URLComponents(url: response, resolvingAgainstBaseURL: false)
    else {
      throw ModuleCallError.declaredRefusal(reason: "Missing authorization response")
    }
    guard result.percentEncodedFragment == nil else {
      throw ModuleCallError.declaredRefusal(reason: "CallbackFragment")
    }
    let states = (result.queryItems ?? []).filter { $0.name == "state" }
    guard states == [URLQueryItem(name: "state", value: state)] else {
      throw ModuleCallError.declaredRefusal(
        reason: states.count > 1 ? "DuplicateState" : "StateMismatch")
    }
    result.query = nil
    guard result.url == callback else {
      if let address = result.url?.absoluteString,
        address == callback.absoluteString + "/" || callback.absoluteString == address + "/"
      {
        throw ModuleCallError.declaredRefusal(reason: "CallbackTrailingSlashMismatch")
      }
      throw ModuleCallError.declaredRefusal(reason: "CallbackMismatch")
    }
    return response
  }
}
