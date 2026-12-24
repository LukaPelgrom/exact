import UIKit

extension SessionView {
  // Concrete overloads are linked only for the commands the plan uses.
  @inline(__always) private func applyEditorCommand<T>(_: T, _: UInt32) {}
  @inline(__always) private func applyWindowScheme<T>(_ argument: T) {}
  @inline(__always) private func replaceTextCommand<T>(_ batch: T) -> Bool { false }
  @inline(__always) private func openURLCommand<T>(_ batch: T) {}
  @inline(__always) private func selectRange<T>(_: T) {}
  @inline(__always) private func revealElement<T>(_ batch: T) {}

  @discardableResult
  func applyFieldCommands(_ owner: UnsafeMutableRawPointer, _ ack: ExactSceneAcknowledgement?)
    -> Bool
  {
    guard session == owner else { return false }
    return applyFieldCommands(owner, fieldCommands(owner, ack))
  }

  func fieldCommands(_ owner: UnsafeMutableRawPointer, _ ack: ExactSceneAcknowledgement?)
    -> ArraySlice<(UInt32, UInt32)>
  {
    // Responder changes may reenter the host. Finish borrowing Core first.
    var commands: [(UInt32, UInt32)] = []
    let receive: @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void = {
      $0!.assumingMemoryBound(to: [(UInt32, UInt32)].self).pointee.append(($1, $2))
    }
    _ = withUnsafeMutablePointer(to: &commands) { buffer in
      if var ack { return acknowledgeFieldCommands(owner, &ack, buffer, receive) }
      return takeFieldCommands(owner, buffer, receive)
    }
    return commands[...]
  }

  func applyFieldCommands(
    _ owner: UnsafeMutableRawPointer, _ commands: ArraySlice<(UInt32, UInt32)>
  )
    -> Bool
  {
    var sharing = shareCommands(self)
    var explicit = false
    var start = commands.startIndex
    for index in commands.indices {
      let (kind, argument) = commands[index]
      guard session == owner else { return true }
      let batch = commands[start...index]
      switch kind {
      case 1: applyWindowScheme(argument)
      case 2, 3, 60:
        explicit = true
        applyEditorCommand(kind, argument)
      case 16...47, 56, Float.leastNormalMagnitude.bitPattern...: revealElement(batch)
      case 65: explicit = replaceTextCommand(batch) || explicit
      case 73: selectRange(batch.suffix(7))
      case 48...52, 54, 55, 57, 58, 61...64, 67...72: continue
      case 59: openURLCommand(batch)
      default: sharing.apply(self, kind, argument)
      }
      start = index + 1
    }
    return explicit
  }
}

private struct NoShareCommands {
  @inline(__always) func apply(_: SessionView, _: UInt32, _: UInt32) {}
}

@inline(__always) private func shareCommands<T: UIView>(_: T) -> NoShareCommands { .init() }
