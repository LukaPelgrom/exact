import Foundation
import Security

enum MacAccountSigning {
  // A read can return item-not-found even when the first add would fail for lack of an entitlement.
  static func allows(_ id: String) -> Bool {
    var code: SecCode?
    var requirement: SecRequirement?
    let keys = ["com.apple.application-identifier", "keychain-access-groups"]
    guard SecCodeCopySelf([], &code) == errSecSuccess, let code,
      SecRequirementCreateWithString("anchor apple generic" as CFString, [], &requirement)
        == errSecSuccess,
      let requirement, SecCodeCheckValidity(code, [], requirement) == errSecSuccess,
      let task = SecTaskCreateFromSelf(nil),
      let values = SecTaskCopyValuesForEntitlements(task, keys as CFArray, nil) as? [String: Any]
    else { return false }
    return privateGroup(id, values[keys[0]] as? String, values[keys[1]])
  }

  static func privateGroup(_ id: String, _ app: String?, _ groups: Any?) -> Bool {
    guard let app, let dot = app.firstIndex(of: "."), dot != app.startIndex,
      app[app.index(after: dot)...] == id
    else { return false }
    return groups == nil || groups as? [String] == [app]
  }
}
