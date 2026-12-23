@MainActor
extension GestureSessionHost {
  func drainHaptics() {
    guard let view = sessionView else { return }
    withUnsafeTemporaryAllocation(of: UInt32.self, capacity: 8) { kinds in
      while let raw {
        let count = exact_gesture_take_haptics(raw, kinds.baseAddress, kinds.count)
        for kind in kinds.prefix(count) { playHaptic(kind, in: view) }
        if count < kinds.count { return }
      }
    }
  }

  // A drop handler can synchronously replace the scene. Leave Rust before calling it.
  func gestureCommits() -> [(UInt64, UInt32, String)] {
    typealias Commit = (UInt64, UInt32, String)
    var items: [Commit] = []
    withUnsafeMutablePointer(to: &items) { ptr in
      _ = exact_gesture_take_commits(raw, ptr) { ctx, node, wire, bytes, len in
        let payload = UnsafeBufferPointer(start: bytes, count: len)
        let value = String(decoding: payload, as: UTF8.self)
        ctx?.assumingMemoryBound(to: [Commit].self).pointee.append((node, wire, value))
      }
    }
    return items
  }
}
