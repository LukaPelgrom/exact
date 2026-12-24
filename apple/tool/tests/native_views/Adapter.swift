import ExactAppModules
import ExactModules
import Foundation
import Lexicon

extension WordReply {
  init(_ row: Lexicon.WordSummary) {
    self.init(id: row.id, spelling: row.spelling, reading: row.reading)
  }
}

final class WordsModule: ExactModule {
  func left(context: CallContext, args: LocalWords_LeftArgs) async throws -> LeftResult {
    let rows = Lexicon.words(args.id)
    let items = rows.map(WordReply.init)
    return LeftResult(items: items)
  }
}

@main struct Exercise {
  @MainActor static func main() async throws {
    let module = WordsModule(context: ExactModuleContext())
    func encode(_ id: Int64) async throws -> Data {
      let context = CallContext(
        sessionId: 1, generation: 1, owner: 1, requestId: UInt64(id), origin: .app,
        userActivation: false, foreground: true)
      let input = Data(#"{"id":\#(id)}"#.utf8)
      return try await LocalWordsInvoke(module, "left", context, input)
    }
    let data = try await encode(7)
    print(String(decoding: data, as: UTF8.self))
    do {
      _ = try await encode(9_007_199_254_740_992)
      fatalError("accepted an unsafe integer")
    } catch let error as _ExactUnsafeInteger {
      precondition(error.message.contains("items[].id"))
    }
  }
}
