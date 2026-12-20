import ExactModules
import Foundation

@main
struct AuthorizationResponse {
  static func main() throws {
    let address = "org.example.auth://return"
    let query = "?state=fixture&code=sample"
    func check(_ reply: String?, _ callback: String) throws -> URL {
      try ExactModuleContext.checkedAuthorizationResponse(
        reply.flatMap(URL.init(string:)), callback: URL(string: callback)!, state: "fixture")
    }
    func reject(_ reply: String?, _ reason: String, callback: String = address) throws {
      do {
        _ = try check(reply, callback)
        fatalError("accepted an invalid reply")
      } catch ModuleCallError.declaredRefusal(let actual) {
        precondition(actual == reason, "expected \(reason), got \(actual)")
      }
    }

    let accepted = try check(address + query, address)
    precondition(accepted.absoluteString == address + query)
    let slash = try check(address + "/" + query, address + "/")
    precondition(slash.absoluteString == address + "/" + query)
    try reject(nil, "Missing authorization response")
    try reject(address + "?state=wrong&code=sample", "StateMismatch")
    try reject(address + "?code=sample", "StateMismatch")
    try reject(address + query + "&state=fixture", "DuplicateState")
    try reject(address + query + "&state=other", "DuplicateState")
    try reject("org.example.auth://elsewhere?state=wrong", "StateMismatch")
    try reject("org.example.auth://elsewhere" + query, "CallbackMismatch")
    try reject(address + "/other" + query, "CallbackMismatch")
    try reject(address + "/other/" + query, "CallbackMismatch")
    try reject(address + "/" + query, "CallbackTrailingSlashMismatch")
    try reject(address + query, "CallbackTrailingSlashMismatch", callback: address + "/")
    try reject(address + query + "#sample", "CallbackFragment")
    try reject(address + "#state=fixture&code=sample", "CallbackFragment")
    try reject(address + query + "#", "CallbackFragment")
    try reject(address + query + "#%FF", "CallbackFragment")
  }
}
