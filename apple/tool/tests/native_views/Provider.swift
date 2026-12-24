import AppKit
import ExactAppModules
import NAMEReader

import struct ExactModules.CallContext

final class NAMEImpl: LocalNAME_TapView {
  let box = NSView()
  override var view: NSView { box }
  override func destroy() { events.message("retired") }
  override func update(_ props: Props) { precondition(props.class == "initial") }
  override func perform(_ command: Command) throws {
    switch command {
    case .`default`(let target): try emitImport(target)
    }
  }
}
public final class NAMEModule: ExactModule {
  public let pending = AsyncStream<CheckedContinuation<Double, Never>>.makeStream()

  public override class var views: [String: ExactNativeFactory] {
    [NAMEImpl.tag: NAMEImpl.factory { _, events in NAMEImpl(events: events) }]
  }
  let `self` = "status"
  func `init`(context: CallContext) -> AsyncStream<Task> {
    AsyncStream { continuation in
      continuation.yield(Task(title: "first"))
      continuation.yield(Task(title: "last"))
      continuation.finish()
    }
  }
  public var rowID: Int64 = 1
  func words(context: CallContext) -> AsyncStream<WordPage> {
    AsyncStream { continuation in
      let row = Row(id: rowID, exactCheckedIntegers: true)
      continuation.yield(WordPage(rows: [row], payload: [0, 1, 2]))
      continuation.finish()
    }
  }
  func reading(context: CallContext, args: LocalNAME_ReadingArgs) async throws -> `default` {
    guard args.`self` == -1 else { return `default`(self: args.`self`) }
    let value = await withCheckedContinuation { pending.continuation.yield($0) }
    precondition(Swift.Task.isCancelled)
    return `default`(self: value)
  }
  func report(context: CallContext, args: LocalNAME_ReportArgs) async throws -> Report {
    args.input
  }
  func deadline(context: CallContext, args: LocalNAME_DeadlineArgs) async throws -> Deadline {
    struct Row: Codable, Equatable {
      let due: Date?
      let day: String
    }
    let instant = Date(timeIntervalSinceReferenceDate: 0)
    let row = Row(due: args.present ? instant : nil, day: "2024-02-29")
    let encoder = JSONEncoder()
    encoder.dateEncodingStrategy = .millisecondsSince1970
    let reply = try JSONDecoder().decode(Deadline.self, from: encoder.encode(row))
    let decoder = JSONDecoder()
    decoder.dateDecodingStrategy = .millisecondsSince1970
    let saved = try decoder.decode(Row.self, from: JSONEncoder().encode(reply))
    precondition(saved == row)
    return reply
  }
  func latest(context: CallContext, args: LocalNAME_LatestArgs) async throws -> Row {
    Row(id: 1, exactCheckedIntegers: true)
  }
  func exactCheckedIntegers(
    context: CallContext, args: LocalNAME_ExactCheckedIntegersArgs
  ) async throws -> Int64 {
    let input = args.exactCheckedIntegers
    return input.encoder + input.fields + input.checked
  }
  func echo(context: CallContext, args: LocalNAME_EchoArgs) async throws -> [UInt8] { args.value }
  func read(context: CallContext, args: LocalNAME_ReadArgs) async throws -> String {
    precondition(args.default != "retired", "retired operation invoked")
    return readLabel() + args.default
  }
}

extension Task {
  public func encode(to encoder: any Swift.Encoder) throws {
    precondition(!Thread.isMainThread, "latest-value encoding blocked the UI thread")
    var fields = encoder.singleValueContainer()
    try fields.encode(["title": title])
  }
}
