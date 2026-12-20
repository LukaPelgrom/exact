import Foundation

// Link offsets refer to the displayed Markdown pieces, in TextKit's UTF-16 units.
@MainActor struct ParagraphLinks: Equatable {
  let wire: String

  // Canonically equivalent strings can encode different URL paths.
  nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
    lhs.wire.utf8.elementsEqual(rhs.wire.utf8)
  }

  init(_ snapshot: Snapshot, _ id: UInt32, matching label: String? = nil) {
    let spec = stringBytes {
      exact_snapshot_side_text(snapshot.raw, SceneTable.paragraphlinks.rawValue, UInt64(id), $0)
    }
    // AppKit can collapse whitespace before the reader receives its string.
    if !spec.isEmpty, let label, snapshot.text(id).utf16.count != label.utf16.count {
      wire = ""
    } else {
      wire = spec
    }
  }

  func applying(_ key: NSAttributedString.Key, to source: NSAttributedString) -> NSAttributedString
  {
    guard !wire.isEmpty else { return source }
    let text = NSMutableAttributedString(attributedString: source)
    for line in wire.split(separator: "\n") {
      let parts = line.split(separator: ":", maxSplits: 2, omittingEmptySubsequences: false)
      guard parts.count == 3, let start = Int(parts[0]), let length = Int(parts[1]),
        start >= 0, start <= text.length, length > 0, length <= text.length - start,
        let url = URL(string: String(parts[2])), let scheme = url.scheme?.lowercased(),
        scheme == "http" || scheme == "https", url.host?.isEmpty == false,
        url.user == nil, url.password == nil
      else { continue }
      text.addAttribute(key, value: url, range: NSRange(location: start, length: length))
    }
    return text
  }
}
