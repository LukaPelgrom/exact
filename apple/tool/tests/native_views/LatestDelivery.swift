import ExactAppModules
import Foundation

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

@MainActor
func verifyLatestDelivery() async throws {
  await verifyIdleProvider()
  enum Outcome { case delivered, cancelled, invalid }
  for outcome in [Outcome.delivered, .cancelled, .invalid] {
    let context = ExactModuleContext()
    defer { context.close() }
    let latest = ExactLatestSamples<Int>(context)
    let started = AsyncStream<Int>.makeStream()
    let release = DispatchSemaphore(value: 0)
    var published: [Data] = []
    let request = Swift.Task {
      try await latest.deliver { data in
        published.append(data)
        return true
      } encode: { value in
        precondition(!Thread.isMainThread)
        started.continuation.yield(value)
        if value == 1 {
          precondition(release.wait(timeout: .now() + 30) == .success)
          if outcome == .invalid { return try JSONEncoder().encode(Double.nan) }
        }
        return Data(String(value).utf8)
      }
    }
    latest.offer(0)
    latest.offer(1)
    latest.flush()
    var encodes = started.stream.makeAsyncIterator()
    let first = await encodes.next()
    precondition(first == 1)

    #if os(macOS)
      let field = NSTextView()
      field.insertText("a", replacementRange: NSRange(location: 0, length: 0))
      precondition(field.string == "a")
    #else
      let field = UITextField()
      field.insertText("a")
      precondition(field.text == "a")
    #endif

    // Another session can finish while this one is blocked. Its final nil
    // is a sample, distinct from an empty stream.
    let other = ExactModuleContext()
    defer { other.close() }
    let input = AsyncStream<Int?> { values in
      values.yield(nil)
      values.finish()
    }
    let terminal = try await ExactLatestSamples(other).observe(input, { _ in true }) {
      try JSONEncoder().encode($0)
    }
    precondition(terminal == Data("null".utf8))

    for value in 2..<1000 {
      latest.offer(value)
      latest.flush()
    }
    latest.offer(1000)
    if outcome == .cancelled { request.cancel() }
    latest.finish(flushing: outcome != .cancelled)
    latest.offer(1001)
    latest.flush()
    release.signal()
    let result = await request.result
    started.continuation.finish()
    var rest: [Int] = []
    while let value = await encodes.next() { rest.append(value) }
    switch outcome {
    case .cancelled:
      guard case .failure(is CancellationError) = result else { fatalError("expected retirement") }
      precondition(rest.isEmpty && published.isEmpty)
    case .invalid:
      guard case .failure(is EncodingError) = result else { fatalError("lost encoding refusal") }
      precondition(rest.isEmpty && published.isEmpty)
    case .delivered:
      let last = try result.get()
      precondition(rest == [1000] && published == [last] && last == Data("1000".utf8))
    }
  }
}

@MainActor
private func verifyIdleProvider() async {
  let deadline = Swift.Task {
    try await Swift.Task.sleep(for: .seconds(30))
    fatalError("retirement waited for a provider pull")
  }
  defer { deadline.cancel() }
  for cancel in [false, true] {
    let context = ExactModuleContext()
    defer { context.close() }
    context.isLive = { false }  // Only the test can flush the pending frame.
    let latest = ExactLatestSamples<Int>(context)
    let pulls = AsyncStream<CheckedContinuation<Int?, Never>>.makeStream()
    let input = AsyncStream<Int>(unfolding: {
      let value = await withCheckedContinuation { pulls.continuation.yield($0) }
      if value == nil {
        precondition(Swift.Task.isCancelled)
        pulls.continuation.finish()
      }
      return value
    })
    var attempts = 0
    let request = Swift.Task {
      try await latest.observe(
        input,
        { _ in
          attempts += 1
          return false
        }
      ) { try JSONEncoder().encode($0) }
    }
    var iterator = pulls.stream.makeAsyncIterator()
    let first = await iterator.next()!
    first.resume(returning: 1)
    let idle = await iterator.next()!
    precondition(latest.frame != nil)
    // The provider cannot complete this pull until the host has retired the request.
    if cancel { request.cancel() } else { latest.flush() }
    let result = await request.result
    guard case .failure(is CancellationError) = result else { fatalError("expected retirement") }
    precondition(latest.frame == nil && attempts == (cancel ? 0 : 1))
    idle.resume(returning: nil)
    let end = await iterator.next()
    precondition(end == nil)
  }
}
