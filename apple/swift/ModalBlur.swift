import UIKit

@inline(__always) func modalFields(_: SessionView) -> ModalFields { .init() }

struct ModalFields {
  private var pending: ArraySlice<(UInt32, UInt32)>?
  private(set) var placed = false

  @MainActor mutating func beforeModal(
    _ node: UInt32, _ host: SessionView, _ owner: UnsafeMutableRawPointer,
    _ ack: ExactSceneAcknowledgement, alive: () -> Bool
  ) -> Bool {
    guard alive() else { return false }
    let commands = pending ?? host.fieldCommands(owner, ack)
    pending = commands
    guard let end = commands.firstIndex(where: { $0 == (3, node) }) else { return true }
    if !placed {
      placed = true
      applyListPlacementsHook(host)
      guard alive() else { return false }
    }
    // UIKit remembers the presenter's responder when presentation starts.
    pending = commands[(end + 1)...]
    _ = host.applyFieldCommands(owner, commands[...end])
    return alive()
  }

  @MainActor func finish(_ host: SessionView, _ owner: UnsafeMutableRawPointer) -> Bool? {
    guard let pending else { return nil }
    return host.applyFieldCommands(owner, pending) || placed
  }
}
