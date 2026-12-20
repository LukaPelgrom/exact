@preconcurrency import Contacts
import ExactAppModules
import ExactModules
import Foundation

final class ContactsModule: ExactModule {
  func findContacts(
    context call: CallContext, args: LocalContacts_FindContactsArgs
  ) async throws -> [AddressEntry] {
    let name = args.query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !name.isEmpty else {
      throw ModuleCallError.invalidArgument(field: "query", detail: "Enter a name to search.")
    }
    guard try await CNContactStore().requestAccess(for: .contacts) else {
      throw ModuleCallError.grantDenied(capability: "contacts.read")
    }
    try Task.checkCancellation()
    let search = Task.detached(priority: .userInitiated) {
      let keys: [CNKeyDescriptor] = [
        CNContactFormatter.descriptorForRequiredKeys(for: .fullName),
        CNContactPhoneNumbersKey as CNKeyDescriptor, CNContactEmailAddressesKey as CNKeyDescriptor,
      ]
      let request = CNContactFetchRequest(keysToFetch: keys)
      request.predicate = CNContact.predicateForContacts(matchingName: name)
      var matches: [AddressEntry] = []
      try CNContactStore().enumerateContacts(with: request) { contact, stop in
        if Task.isCancelled {
          stop.pointee = true
          return
        }
        matches.append(
          AddressEntry(
            identifier: contact.identifier,
            name: CNContactFormatter.string(from: contact, style: .fullName) ?? "",
            phone: contact.phoneNumbers.first?.value.stringValue ?? "",
            email: (contact.emailAddresses.first?.value as String?) ?? ""))
        if matches.count == 50 { stop.pointee = true }
      }
      try Task.checkCancellation()
      return matches
    }
    return try await withTaskCancellationHandler {
      try await search.value
    } onCancel: {
      search.cancel()
    }
  }
}
