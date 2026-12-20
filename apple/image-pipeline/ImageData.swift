import Foundation
import ImageIO
import UniformTypeIdentifiers

// Only ordinary asset names fall through to bundle lookup. Keep the payload out of errors.
func imageDataURL(_ name: String, limit: Int) throws -> CGImageSource? {
  let bytes = name.utf8.drop(while: { $0 == UInt8(ascii: " ") })
  let header = String(decoding: bytes.prefix(ImagePixels.headerLimit), as: UTF8.self).lowercased()
  guard header.hasPrefix("data:") else { return nil }
  guard let prefix = ImagePixels.dataHeaders.first(where: { header.hasPrefix($0) }) else {
    throw URLError(.unsupportedURL)
  }
  let rest = bytes.dropFirst(prefix.utf8.count)
  guard let last = rest.lastIndex(where: { $0 != UInt8(ascii: " ") }) else {
    throw URLError(.cannotDecodeContentData)
  }
  let body = rest[...last]
  guard body.count <= (limit + 2) / 3 * 4 else { throw URLError(.dataLengthExceedsMaximum) }
  guard let data = Data(base64Encoded: Data(body)) else { throw URLError(.cannotDecodeContentData) }
  guard data.count <= limit else { throw URLError(.dataLengthExceedsMaximum) }
  let mime = String(prefix.dropFirst("data:".count).dropLast(";base64,".count))
  guard let source = ImagePixels.source(data), let type = CGImageSourceGetType(source),
    UTType(mimeType: mime)?.identifier == type as String
  else { throw URLError(.cannotDecodeContentData) }
  return source
}
