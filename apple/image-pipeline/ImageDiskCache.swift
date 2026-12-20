import CryptoKit
import Darwin
import Foundation
import ImageIO
import UIKit

/// Multi-session-safe persistent encoded image disk cache (`LLP 1240.003` D2, `P12`, `P13`).
///
/// Stores each image as one self-describing atomic file `<sha256(url)>.exic` with layout:
/// `[magic "EXIC" (4B) | version=1 (2B) | metaLen (4B) | metaUTF8 | encodedBytes]`.
/// Zero shared mutable index file prevents `--two` / multi-window corruption, supports >4 MiB
/// images (avoiding `URLCache`'s 5% single-entry cap), and strictly enforces RFC 9111
/// (`no-store`, `must-revalidate`, `no-cache`, `Vary: *`, `Age`, `ETag`/`304`,
/// `stale-while-revalidate`).
final class ImageDiskCache: @unchecked Sendable {
  static let encodedLimit = ImagePixels.encodedLimit

  struct EntryMeta {
    let url: String
    let etag: String?
    let lastModified: String?
    let storedAtWallMs: Int64
    let maxAgeMs: Int64
    let swrMs: Int64
    let mustRevalidate: Bool
    let noCache: Bool
    let immutable: Bool
    let byteLen: Int
    let policyMaxAgeMs: Int64
    let policySwrMs: Int64
    let staleRemainingMs: Int64

    init(
      url: String,
      etag: String?,
      lastModified: String?,
      storedAtWallMs: Int64,
      maxAgeMs: Int64,
      swrMs: Int64,
      mustRevalidate: Bool,
      noCache: Bool,
      immutable: Bool,
      byteLen: Int,
      policyMaxAgeMs: Int64? = nil,
      policySwrMs: Int64? = nil,
      staleRemainingMs: Int64? = nil
    ) {
      let clampedMaxAge = max(0, maxAgeMs)
      let clampedSwr = max(0, swrMs)
      self.url = url
      self.etag = etag
      self.lastModified = lastModified
      self.storedAtWallMs = storedAtWallMs
      self.maxAgeMs = clampedMaxAge
      self.swrMs = clampedSwr
      self.mustRevalidate = mustRevalidate
      self.noCache = noCache
      self.immutable = immutable
      self.byteLen = byteLen
      self.policyMaxAgeMs = max(0, policyMaxAgeMs ?? clampedMaxAge)
      self.policySwrMs = max(0, policySwrMs ?? clampedSwr)
      if let staleRemainingMs {
        self.staleRemainingMs = max(0, staleRemainingMs)
      } else {
        self.staleRemainingMs =
          clampedSwr > 0 ? ImageDiskCache.saturatingAdd(clampedMaxAge, clampedSwr) : 0
      }
    }
  }

  struct CachedEntry {
    let meta: EntryMeta
    let data: Data
  }

  enum Freshness {
    case fresh
    case staleWhileRevalidate
    case revalidate
    case expired
  }

  private let dir: URL
  private let maxBytes: Int64
  private let io = DispatchQueue(label: "exact.image.disk", qos: .utility)
  private let lookupQueue = DispatchQueue(
    label: "exact.image.lookup", qos: .userInitiated, attributes: .concurrent)
  private let lock = NSLock()
  private var bytesUntilSweep: Int64 = 0
  private var pendingWrites: [String: Int] = [:]
  private var activeLookups = 0
  private var pendingLookups: [(URL, (CachedEntry?) -> Void)?] = []
  private var lookupHead = 0
  private let maxConcurrentLookups = 4

  init(
    partition: String = "public",
    maxBytes: Int64 = 128 * 1024 * 1024,
    baseDirectory: URL? = nil
  ) {
    let safePart = Self.sanitizePartition(partition)
    let caches =
      baseDirectory
      ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    self.dir = caches.appendingPathComponent("exact-image-cache", isDirectory: true)
      .appendingPathComponent(safePart, isDirectory: true)
    self.maxBytes = max(1, maxBytes)
    let directory = self.dir
    io.async {
      try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }
  }

  /// Lock-bounded off-main disk lookup (`LLP 1240.005` D1, `P2`, `P6`).
  /// Caps concurrent disk reads at `maxConcurrentLookups` without blocking GCD threads on semaphores,
  /// and runs `completion` directly on `lookupQueue` so cache-miss callers can start `URLSessionDataTask`
  /// off-main without waiting on the main run loop.
  func lookupAsync(_ url: URL, completion: @escaping (CachedEntry?) -> Void) {
    lock.lock()
    // A decoded image can leave memory before its encoded bytes reach disk.
    // Wait for that URL's write without occupying a lookup slot.
    if pendingWrites[url.absoluteString] != nil {
      lock.unlock()
      io.async { self.lookupAsync(url, completion: completion) }
      return
    }
    pendingLookups.append((url, completion))
    lock.unlock()
    drainLookups()
  }

  private func drainLookups() {
    while true {
      lock.lock()
      guard activeLookups < maxConcurrentLookups, lookupHead < pendingLookups.count else {
        lock.unlock()
        return
      }
      // Only slots strictly before the head have been cleared.
      let (url, completion) = pendingLookups[lookupHead]!
      pendingLookups[lookupHead] = nil
      lookupHead += 1
      if lookupHead == pendingLookups.count {
        pendingLookups.removeAll(keepingCapacity: true)
        lookupHead = 0
      } else if lookupHead >= 64 && lookupHead * 2 >= pendingLookups.count {
        pendingLookups.removeFirst(lookupHead)
        lookupHead = 0
      }
      activeLookups += 1
      lock.unlock()
      lookupQueue.async { [weak self] in
        guard let self else {
          completion(nil)
          return
        }
        let entry = self.readEntry(url, deferTouch: true)
        completion(entry)
        self.lock.lock()
        self.activeLookups -= 1
        self.lock.unlock()
        self.drainLookups()
      }
    }
  }

  func lookup(_ url: URL) -> CachedEntry? {
    io.sync { readEntry(url, deferTouch: false) }
  }

  private func readEntry(_ url: URL, deferTouch: Bool) -> CachedEntry? {
    let file = entryURL(for: url.absoluteString)
    guard let raw = try? Data(contentsOf: file),
      let entry = Self.decodeExic(raw),
      entry.meta.url == url.absoluteString
    else { return nil }
    // Touch mtime lazily (at most once per 60 s) to minimize flash writes.
    if let attrs = try? FileManager.default.attributesOfItem(atPath: file.path),
      let mtime = attrs[.modificationDate] as? Date,
      Date().timeIntervalSince(mtime) > 60
    {
      if deferTouch {
        io.async {
          try? FileManager.default.setAttributes(
            [.modificationDate: Date()], ofItemAtPath: file.path)
        }
      } else {
        try? FileManager.default.setAttributes(
          [.modificationDate: Date()], ofItemAtPath: file.path)
      }
    }
    return entry
  }

  func cachedByteCount(for url: URL) -> Int? {
    lookup(url)?.data.count
  }

  func freshness(_ meta: EntryMeta, nowWallMs: Int64, inSessionDelivered: Bool) -> Freshness {
    if meta.immutable { return .fresh }
    let (rawDelta, overflow) = nowWallMs.subtractingReportingOverflow(meta.storedAtWallMs)
    // Clamp against backward wall-clock jumps so TTL never extends past maxAgeMs.
    let delta: Int64
    if overflow || rawDelta < 0 {
      delta = Int64.max
    } else {
      delta = rawDelta
    }
    if !meta.noCache && delta < meta.maxAgeMs {
      return .fresh
    }
    if inSessionDelivered && !meta.mustRevalidate && !meta.noCache {
      return .fresh
    }
    if !meta.mustRevalidate && !meta.noCache && meta.staleRemainingMs > 0
      && delta < meta.staleRemainingMs
    {
      return .staleWhileRevalidate
    }
    if meta.etag != nil || meta.lastModified != nil {
      return .revalidate
    }
    return .expired
  }

  func store(
    _ url: URL,
    response: HTTPURLResponse?,
    data: Data,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    guard !data.isEmpty, data.count <= Self.encodedLimit else { return }
    let headers = Self.extractHeaders(response)
    guard
      let meta = Self.parseMeta(
        url: url.absoluteString, headers: headers, byteLen: data.count, nowWallMs: nowWallMs)
    else { return }
    enqueueWrite(meta, data)
  }

  private func enqueueWrite(_ meta: EntryMeta, _ data: Data) {
    lock.lock()
    pendingWrites[meta.url, default: 0] += 1
    io.async { [self] in
      writeAtomic(target: entryURL(for: meta.url), meta: meta, body: data)
      lock.lock()
      pendingWrites[meta.url]? -= 1
      if pendingWrites[meta.url] == 0 { pendingWrites.removeValue(forKey: meta.url) }
      lock.unlock()
    }
    lock.unlock()
  }

  func storeSync(
    _ url: URL,
    response: HTTPURLResponse?,
    data: Data,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    store(url, response: response, data: data, nowWallMs: nowWallMs)
    io.sync {}
  }

  func refreshMetadata(
    _ url: URL,
    existing: CachedEntry,
    response: HTTPURLResponse?,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    let headers = Self.extractHeaders(response)
    guard
      let merged = Self.parseMeta(
        url: url.absoluteString,
        headers: headers,
        byteLen: existing.data.count,
        nowWallMs: nowWallMs,
        prior: existing.meta)
    else {
      remove(url)
      return
    }
    enqueueWrite(merged, existing.data)
  }

  func remove(_ url: URL) {
    let target = entryURL(for: url.absoluteString)
    io.async { try? FileManager.default.removeItem(at: target) }
  }

  func wipe() {
    let directory = dir
    io.async {
      if let files = try? FileManager.default.contentsOfDirectory(
        at: directory, includingPropertiesForKeys: nil)
      {
        for f in files { try? FileManager.default.removeItem(at: f) }
      }
    }
  }

  func currentDiskUsage() -> Int64 {
    guard
      let files = try? FileManager.default.contentsOfDirectory(
        at: dir, includingPropertiesForKeys: [.fileSizeKey])
    else { return 0 }
    var total: Int64 = 0
    for f in files where f.pathExtension == "exic" {
      let sz = max(0, Int64((try? f.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0))
      total = Self.saturatingAdd(total, sz)
    }
    return total
  }

  private func writeAtomic(target: URL, meta: EntryMeta, body: Data) {
    let payload = Self.encodeExic(meta: meta, body: body)
    let tmp = dir.appendingPathComponent(
      "\(target.lastPathComponent).\(getpid()).\(UUID().uuidString).tmp")
    do {
      try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
      try payload.write(to: tmp)
      guard rename(tmp.path, target.path) == 0 else {
        try? FileManager.default.removeItem(at: tmp)
        return
      }
    } catch {
      try? FileManager.default.removeItem(at: tmp)
      return
    }

    // Charge replacements in full until the next scan reconciles the directory.
    bytesUntilSweep = max(0, bytesUntilSweep - Int64(payload.count))
    guard bytesUntilSweep == 0 else { return }
    guard
      let urls = try? FileManager.default.contentsOfDirectory(
        at: dir, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey])
    else { return }
    var items: [(URL, Int64, Date)] = []
    var total: Int64 = 0
    for u in urls where u.pathExtension == "exic" {
      let rv = try? u.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
      let sz = max(0, Int64(rv?.fileSize ?? 0))
      let dt = rv?.contentModificationDate ?? .distantPast
      items.append((u, sz, dt))
      total = Self.saturatingAdd(total, sz)
    }
    // Limit the gap between checks for writes by other sessions.
    defer { bytesUntilSweep = min(max(0, maxBytes - total), maxBytes / 8) }
    guard total > maxBytes else { return }
    let target = (maxBytes / 5) * 4 + ((maxBytes % 5) * 4) / 5
    items.sort { $0.2 != $1.2 ? $0.2 < $1.2 : $0.0.lastPathComponent < $1.0.lastPathComponent }
    for (u, sz, _) in items {
      guard total > target else { break }
      if (try? FileManager.default.removeItem(at: u)) != nil {
        total = max(0, total - sz)
      }
    }
  }

  private static let hexDigits: [UInt8] = Array("0123456789abcdef".utf8)

  private func entryURL(for urlString: String) -> URL {
    var copy = urlString
    let digest = copy.withUTF8 { SHA256.hash(data: UnsafeRawBufferPointer($0)) }
    let filename = String(unsafeUninitializedCapacity: 69) { out in
      var i = 0
      for b in digest {
        out[i] = Self.hexDigits[Int(b >> 4)]
        out[i + 1] = Self.hexDigits[Int(b & 0x0F)]
        i += 2
      }
      for byte in ".exic".utf8 {
        out[i] = byte
        i += 1
      }
      return i
    }
    return dir.appendingPathComponent(filename, isDirectory: false)
  }

  static func sanitizePartition(_ raw: String) -> String {
    let filtered = raw.lowercased().filter {
      ($0 >= "a" && $0 <= "z") || ($0 >= "0" && $0 <= "9") || $0 == "_" || $0 == "-"
    }
    let trimmed = String(filtered.prefix(64))
    return trimmed.isEmpty ? "public" : trimmed
  }

  private static func extractHeaders(_ response: HTTPURLResponse?) -> [(String, String)] {
    guard let fields = response?.allHeaderFields else { return [] }
    return fields.map { (String(describing: $0.key), String(describing: $0.value)) }
  }

  private typealias Bytes = UnsafeBufferPointer<UInt8>.SubSequence

  private static func trimmed(_ bytes: Bytes, quotes: Bool = false) -> Bytes {
    func skip(_ b: UInt8) -> Bool { b == 32 || b == 9 || (quotes && b == 34) }
    var part = bytes
    while let first = part.first, skip(first) { part.removeFirst() }
    while let last = part.last, skip(last) { part.removeLast() }
    return part
  }

  private static func matches(_ bytes: Bytes, _ lower: StaticString) -> Bool {
    guard bytes.count == lower.utf8CodeUnitCount else { return false }
    return lower.withUTF8Buffer { name in
      bytes.elementsEqual(name) { b, expected in
        (65...90).contains(b) ? b + 32 == expected : b == expected
      }
    }
  }

  private static func nextPart(_ bytes: inout Bytes) -> Bytes? {
    guard !bytes.isEmpty else { return nil }
    let end = bytes.firstIndex(of: UInt8(ascii: ",")) ?? bytes.endIndex
    let part = bytes[..<end]
    bytes = bytes[end...].dropFirst()
    return part
  }

  static func noStore(_ response: HTTPURLResponse) -> Bool {
    guard var value = response.value(forHTTPHeaderField: "Cache-Control") else { return false }
    return value.withUTF8 { noStore($0[...]) }
  }

  private static func noStore(_ bytes: Bytes) -> Bool {
    var parts = bytes
    while let part = nextPart(&parts) {
      if matches(trimmed(part), "no-store") { return true }
    }
    return false
  }

  private static func deltaMs(_ bytes: Bytes) -> Int64? {
    guard !bytes.isEmpty else { return nil }
    var seconds: UInt64 = 0
    for b in bytes {
      guard (48...57).contains(b) else { return nil }
      // Continue validating the digits after saturation.
      if seconds <= UInt64(Int64.max) / 1000 { seconds = seconds * 10 + UInt64(b - 48) }
    }
    return saturatingSecondsToMs(seconds)
  }

  static func parseMeta(
    url: String, headers: [(String, String)], byteLen: Int, nowWallMs: Int64,
    prior: EntryMeta? = nil
  ) -> EntryMeta? {
    var hasCacheControl = false
    var ccNoCache = false
    var ccMustRevalidate = false
    var ccImmutable = false
    var ccMaxAgeMs: Int64 = 0
    var ccSwrMs: Int64 = 0
    var ageMs: Int64 = 0
    var etag = prior?.etag
    var lastModified = prior?.lastModified

    for (rawName, rawVal) in headers {
      var name = rawName
      var value = rawVal
      let accepted = name.withUTF8 { key in
        value.withUTF8 { bytes in
          if matches(key[...], "vary") {
            var parts = bytes[...]
            while let part = nextPart(&parts) {
              let field = trimmed(part)
              if matches(field, "*") || matches(field, "authorization") || matches(field, "cookie")
              {
                return false
              }
            }
          } else if matches(key[...], "cache-control") {
            if noStore(bytes[...]) { return false }
            hasCacheControl = true
            var parts = bytes[...]
            while let part = nextPart(&parts) {
              let eq = part.firstIndex(of: UInt8(ascii: "=")) ?? part.endIndex
              let directive = trimmed(part[..<eq])
              if matches(directive, "no-cache") {
                ccNoCache = true
              } else if eq == part.endIndex {
                if matches(directive, "must-revalidate") { ccMustRevalidate = true }
                if matches(directive, "immutable") { ccImmutable = true }
              } else if let ms = deltaMs(trimmed(part[(eq + 1)...], quotes: true)) {
                if matches(directive, "max-age") { ccMaxAgeMs = ms }
                if matches(directive, "stale-while-revalidate") { ccSwrMs = ms }
              }
            }
          } else if matches(key[...], "age") {
            if let ms = deltaMs(trimmed(bytes[...])) { ageMs = ms }
          } else {
            let tag = matches(key[...], "etag")
            if tag || matches(key[...], "last-modified") {
              let part = trimmed(bytes[...])
              if !part.isEmpty {
                let text =
                  part.count == bytes.count ? rawVal : String(decoding: part, as: UTF8.self)
                if tag { etag = text } else { lastModified = text }
              }
            }
          }
          return true
        }
      }
      if !accepted { return nil }
    }
    // A 304 replaces supplied fields and preserves omitted ones (RFC 9111 §4.3.4).
    if let prior, !hasCacheControl {
      ccNoCache = prior.noCache
      ccMustRevalidate = prior.mustRevalidate
      ccImmutable = prior.immutable
      ccMaxAgeMs = prior.policyMaxAgeMs
      ccSwrMs = prior.policySwrMs
    }
    let effectiveMaxAge = saturatingSub(ccMaxAgeMs, ageMs)
    let staleRemaining =
      ccMustRevalidate || ccNoCache || ccSwrMs == 0
      ? 0 : saturatingSub(saturatingAdd(ccMaxAgeMs, ccSwrMs), ageMs)
    return EntryMeta(
      url: url,
      etag: etag,
      lastModified: lastModified,
      storedAtWallMs: nowWallMs,
      maxAgeMs: effectiveMaxAge,
      swrMs: saturatingSub(staleRemaining, effectiveMaxAge),
      mustRevalidate: ccMustRevalidate,
      noCache: ccNoCache,
      immutable: ccImmutable,
      byteLen: byteLen,
      policyMaxAgeMs: ccMaxAgeMs,
      policySwrMs: ccSwrMs,
      staleRemainingMs: staleRemaining)
  }

  private static func saturatingAdd(_ a: Int64, _ b: Int64) -> Int64 {
    let (sum, overflow) = a.addingReportingOverflow(b)
    if overflow { return b >= 0 ? Int64.max : Int64.min }
    return sum
  }

  private static func saturatingSub(_ a: Int64, _ b: Int64) -> Int64 {
    if a <= b { return 0 }
    let (diff, overflow) = a.subtractingReportingOverflow(b)
    return overflow ? Int64.max : max(0, diff)
  }

  private static func saturatingSecondsToMs(_ secs: UInt64) -> Int64 {
    let (ms, overflow) = secs.multipliedReportingOverflow(by: 1000)
    if overflow || ms > UInt64(Int64.max) { return Int64.max }
    return Int64(ms)
  }

  private static func encodeExic(meta: EntryMeta, body: Data) -> Data {
    let flags =
      "\(meta.mustRevalidate ? "1" : "0")\(meta.noCache ? "1" : "0")\(meta.immutable ? "1" : "0")"
    let metaStr =
      "\(meta.url)\n\(meta.etag ?? "")\n\(meta.lastModified ?? "")\n\(meta.storedAtWallMs)\n\(meta.maxAgeMs)\n\(meta.swrMs)\n\(flags)\n\(meta.policyMaxAgeMs)\n\(meta.policySwrMs)\n\(meta.staleRemainingMs)"
    let metaBytes = Data(metaStr.utf8)
    var out = Data(capacity: 10 + metaBytes.count + body.count)
    out.append(contentsOf: [0x45, 0x58, 0x49, 0x43])  // "EXIC"
    var ver: UInt16 = 1
    withUnsafeBytes(of: &ver) { out.append(contentsOf: $0) }
    var mlen = UInt32(metaBytes.count).littleEndian
    withUnsafeBytes(of: &mlen) { out.append(contentsOf: $0) }
    out.append(metaBytes)
    out.append(body)
    return out
  }

  static func decodeImage(_ source: CGImageSource?, limit: (CGSize) -> CGFloat) throws
    -> (CGImage, CGSize)
  {
    try ImagePixels.decode(source, limit: limit)
  }

  // Only a bundle lookup can fall back to a named UIKit asset.
  static func decodeAsset(_ name: String, appFile: Bool, bucket: Int) throws -> LoadedImage? {
    func decode(_ source: CGImageSource?, scale: CGFloat = 1) throws -> LoadedImage {
      let (cg, size) = try decodeImage(source) {
        min(CGFloat(bucket), max($0.width, $0.height))
      }
      let natural = CGSize(width: size.width / scale, height: size.height / scale)
      return LoadedImage(cg, natural: natural, mode: .automatic)
    }
    if appFile {
      let files = ImagePixels.AppFiles(home: NSHomeDirectory(), mac: nil)
      return try decode(files.source(name))
    }
    if let source = try imageDataURL(name, limit: encodedLimit) { return try decode(source) }
    // A computed source can supply a scheme absent from the plan.
    let scheme = name.utf8.drop(while: { $0 == UInt8(ascii: " ") }).prefix(5)
    if String(decoding: scheme, as: UTF8.self).lowercased() == "data:" {
      throw URLError(.unsupportedURL)
    }
    if name.suffix(4).lowercased() == ".svg" {
      for (suffix, scale) in [(".3x.png", 3), (".png", 1)] {
        if let url = Bundle.main.url(
          forResource: "ExactImages/\(name)\(suffix)", withExtension: nil)
        {
          return try decode(CGImageSourceCreateWithURL(url as CFURL, nil), scale: CGFloat(scale))
        }
      }
    }
    guard let url = Bundle.main.url(forResource: name, withExtension: nil) else { return nil }
    return try? decode(CGImageSourceCreateWithURL(url as CFURL, nil))
  }

  static func decodeRemote(_ data: Data, pixels: CGSize, fit: UInt32, scale: CGFloat) throws
    -> LoadedImage
  {
    let (cg, natural) = try ImagePixels.decode(ImagePixels.source(data), pixels: pixels, fit: fit)
    if fit == 4 {
      let safeScale = (scale.isFinite && scale > 0) ? scale : 1.0
      let boxW = max(1, pixels.width.isFinite ? pixels.width : 1)
      let boxH = max(1, pixels.height.isFinite ? pixels.height : 1)
      let cropW = min(natural.width, boxW)
      let cropH = min(natural.height, boxH)
      let rect = CGRect(
        x: (natural.width - cropW) / 2, y: (natural.height - cropH) / 2,
        width: cropW, height: cropH
      ).integral
      guard rect.width > 0, rect.height > 0, let crop = cg.cropping(to: rect),
        let context = CGContext(
          data: nil, width: max(1, Int(ceil(rect.width))),
          height: max(1, Int(ceil(rect.height))), bitsPerComponent: 8, bytesPerRow: 0,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      else { throw NSError(domain: "image crop cannot be allocated", code: 1) }
      context.draw(crop, in: CGRect(x: 0, y: 0, width: context.width, height: context.height))
      guard let visible = context.makeImage() else {
        throw NSError(domain: "image crop cannot be retained", code: 1)
      }
      return LoadedImage(visible, natural: natural, mode: .alwaysOriginal, scale: safeScale)
    }
    return LoadedImage(cg, natural: natural, mode: .alwaysOriginal)
  }

  static func makeRequest(_ url: URL, revalidating: CachedEntry? = nil) -> URLRequest {
    var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
    request.setValue(
      "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8", forHTTPHeaderField: "Accept")
    if let rev = revalidating {
      if let etag = rev.meta.etag { request.setValue(etag, forHTTPHeaderField: "If-None-Match") }
      if let lm = rev.meta.lastModified {
        request.setValue(lm, forHTTPHeaderField: "If-Modified-Since")
      }
    }
    return request
  }

  static func decodeExic(_ raw: Data) -> CachedEntry? {
    guard raw.count >= 10, raw.starts(with: "EXIC".utf8) else { return nil }
    let length = raw.withUnsafeBytes { bytes -> Int in
      guard bytes.loadUnaligned(fromByteOffset: 4, as: UInt16.self).littleEndian == 1 else {
        return 0
      }
      return Int(UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: 6, as: UInt32.self)))
    }
    guard length > 0, length <= raw.count - 10,
      let text = String(data: raw.dropFirst(10).prefix(length), encoding: .utf8)
    else { return nil }
    let lines = text.split(separator: "\n", maxSplits: 10, omittingEmptySubsequences: false)
    guard lines.count >= 7, lines[6].utf8.count == 3,
      let storedAt = Int64(lines[3]), let maxAge = Int64(lines[4]), let swr = Int64(lines[5])
    else { return nil }
    let flags = Array(lines[6].utf8)
    guard flags.allSatisfy({ $0 == 48 || $0 == 49 }) else { return nil }
    let body = raw.dropFirst(10 + length)
    let meta = EntryMeta(
      url: String(lines[0]), etag: lines[1].isEmpty ? nil : String(lines[1]),
      lastModified: lines[2].isEmpty ? nil : String(lines[2]),
      storedAtWallMs: storedAt, maxAgeMs: maxAge, swrMs: swr,
      mustRevalidate: flags[0] == 49, noCache: flags[1] == 49, immutable: flags[2] == 49,
      byteLen: body.count, policyMaxAgeMs: lines.count > 7 ? Int64(lines[7]) : nil,
      policySwrMs: lines.count > 8 ? Int64(lines[8]) : nil,
      staleRemainingMs: lines.count > 9 ? Int64(lines[9]) : nil)
    return CachedEntry(meta: meta, data: body)
  }
}
