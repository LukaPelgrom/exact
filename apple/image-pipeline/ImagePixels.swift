import Accelerate
import CoreGraphics
import Foundation
import ImageIO

enum ImagePixels {
  static let encodedLimit = 16 * 1024 * 1024

  // ImageIO limits the longest edge. For a crop the short edge must
  // still cover the box. The requested size already includes display scale.
  static func longestEdge(_ natural: CGSize, pixels: CGSize, fit: UInt32) -> CGFloat {
    let longest = max(natural.width, natural.height)
    if fit == 4 { return longest }
    let x = pixels.width / natural.width
    let y = pixels.height / natural.height
    let factor = fit == 2 || fit == 5 ? min(x, y) : max(x, y)
    return max(1, ceil(longest * min(1, factor)))
  }

  static func source(_ data: Data) -> CGImageSource? {
    CGImageSourceCreateWithData(
      data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary)
  }

  static func decode(
    _ source: CGImageSource?, pixels: CGSize, fit: UInt32, allowFullImage: Bool = false
  ) throws -> (CGImage, CGSize) {
    return try decode(source, allowFullImage: allowFullImage) {
      longestEdge($0, pixels: pixels, fit: fit)
    }
  }

  static func decode(
    _ source: CGImageSource?, allowFullImage: Bool = false, limit: (CGSize) -> CGFloat
  ) throws -> (CGImage, CGSize) {
    guard let source,
      let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let width = props[kCGImagePropertyPixelWidth] as? CGFloat,
      let height = props[kCGImagePropertyPixelHeight] as? CGFloat, width > 0, height > 0
    else {
      throw NSError(domain: "image header cannot be decoded", code: 1)
    }
    let orientation = (props[kCGImagePropertyOrientation] as? Int) ?? 1
    let natural =
      orientation >= 5 ? CGSize(width: height, height: width) : CGSize(width: width, height: height)
    func thumbnail(_ edge: CGFloat) -> CGImage? {
      CGImageSourceCreateThumbnailAtIndex(
        source, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceCreateThumbnailWithTransform: true,
          kCGImageSourceShouldCacheImmediately: true,
          kCGImageSourceThumbnailMaxPixelSize: edge,
        ] as CFDictionary)
    }
    let edge = limit(natural)
    let longest = max(width, height)
    let jpeg = CGImageSourceGetType(source) as String? == "public.jpeg"
    func fallback() throws -> (CGImage, CGSize) {
      guard allowFullImage, let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        throw NSError(domain: "image pixels cannot be decoded", code: 1)
      }
      return (image, natural)
    }
    // JPEG can decode directly at these fractions. Keep the intermediate
    // within 4 MiB of RGB pixels and less than twice the requested edge.
    // Let ImageIO decide half-pixel ties, which can round in either direction.
    if jpeg, edge >= 1, edge < longest,
      props[kCGImagePropertyColorModel] as? String == kCGImagePropertyColorModelRGB as String,
      props[kCGImagePropertyDepth] as? Int == 8,
      (min(width, height) * edge).truncatingRemainder(dividingBy: longest) != longest / 2,
      let divisor = [CGFloat(8), 4, 2, 1].first(where: { longest / $0 >= edge }),
      width.truncatingRemainder(dividingBy: divisor) == 0,
      height.truncatingRemainder(dividingBy: divisor) == 0
    {
      let step = longest / divisor
      if step > edge, step < 2 * edge, step <= 1024 {
        guard let image = thumbnail(step) else { return try fallback() }
        if let resized = scale(image, to: edge) { return (resized, natural) }
      }
    }
    guard let cg = thumbnail(edge) else { return try fallback() }
    return (cg, natural)
  }

  private static func scale(_ image: CGImage, to edge: CGFloat) -> CGImage? {
    guard image.bitsPerComponent == 8, image.bitsPerPixel == 32,
      image.alphaInfo == .noneSkipFirst || image.alphaInfo == .noneSkipLast,
      let space = image.colorSpace, space.model == .rgb,
      let bytes = image.dataProvider?.data, let data = CFDataGetBytePtr(bytes),
      image.bytesPerRow >= 4 * image.width,
      CFDataGetLength(bytes) >= image.bytesPerRow * image.height
    else { return nil }
    let longest = CGFloat(max(image.width, image.height))
    func scaled(_ side: Int) -> Int {
      max(1, Int((CGFloat(side) * edge / longest).rounded()))
    }
    let width = scaled(image.width)
    let height = scaled(image.height)
    guard
      let context = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: 0, space: space, bitmapInfo: image.bitmapInfo.rawValue),
      let output = context.data
    else { return nil }
    var src = vImage_Buffer(
      data: UnsafeMutableRawPointer(mutating: data),
      height: UInt(image.height), width: UInt(image.width), rowBytes: image.bytesPerRow)
    var dst = vImage_Buffer(
      data: output, height: UInt(height), width: UInt(width),
      rowBytes: context.bytesPerRow)
    // The decode scheduler already runs several images concurrently.
    let flags = vImage_Flags(kvImageHighQualityResampling | kvImageDoNotTile)
    let result = withExtendedLifetime(bytes) { vImageScale_ARGB8888(&src, &dst, nil, flags) }
    return result == kvImageNoError ? context.makeImage() : nil
  }
}

extension ExactAppFiles {
  func source(_ name: String) throws -> CGImageSource? {
    let (file, _, size) = try open(name)
    defer { try? file.close() }
    guard size > 0, size <= ImagePixels.encodedLimit,
      let data = try file.read(upToCount: size), data.count == size
    else { throw CocoaError(.fileReadCorruptFile) }
    return ImagePixels.source(data)
  }
}
