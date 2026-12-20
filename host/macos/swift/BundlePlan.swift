import Compression
import CryptoKit
import Foundation

private func decodeFrame(_ raw: UnsafeRawBufferPointer, cache: URL? = nil, digest: String? = nil)
  -> NSData?
{
  guard raw.count > 16, raw.starts(with: "EXACTZ1\0".utf8) else { return nil }
  let size = UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt64.self))
  guard (1...(512 * 1024 * 1024)).contains(size) else { return nil }
  let length = Int(size)
  if let cache, let digest, let hit = readPlan(cache, length: length, digest: digest) { return hit }
  // A full destination can mean truncation. Leave space for one extra byte.
  let capacity = length + 1
  guard let buffer = mmap(nil, capacity, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0),
    buffer != MAP_FAILED
  else { return nil }
  let out = buffer.bindMemory(to: UInt8.self, capacity: capacity)
  let count = compression_decode_buffer(
    out, capacity, raw.bindMemory(to: UInt8.self).baseAddress! + 16, raw.count - 16, nil,
    COMPRESSION_LZFSE)
  guard count == length, UnsafeBufferPointer(start: out, count: count).starts(with: "EXPL".utf8),
    mprotect(buffer, capacity, PROT_READ) == 0
  else {
    munmap(buffer, capacity)
    return nil
  }
  let decoded = NSData(bytesNoCopy: buffer, length: length) { address, _ in
    munmap(address, capacity)
  }
  guard let digest else { return decoded }
  guard matchesPlan(decoded, digest: digest) else { return nil }
  return cache.flatMap { writePlan(decoded, to: $0) } ?? decoded
}

private func matchesPlan(_ data: NSData, digest: String) -> Bool {
  guard digest.utf8.count == 64 else { return false }
  var it = digest.utf8.makeIterator()
  let hex: (UInt8) -> UInt8 = { $0 < 10 ? 48 &+ $0 : 87 &+ $0 }
  return SHA256.hash(data: Data(referencing: data)).allSatisfy {
    it.next() == hex($0 >> 4) && it.next() == hex($0 & 15)
  }
}

private func mapPlan(_ fd: Int32, length: Int) -> NSData? {
  guard let addr = mmap(nil, length, PROT_READ, MAP_PRIVATE, fd, 0), addr != MAP_FAILED
  else { return nil }
  return NSData(bytesNoCopy: addr, length: length) { p, n in munmap(p, n) }
}

private func readPlan(_ url: URL, length: Int, digest: String) -> NSData? {
  let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
  guard fd >= 0 else { return nil }
  defer { close(fd) }
  var st = stat()
  guard fstat(fd, &st) == 0, st.st_mode & S_IFMT == S_IFREG, st.st_size == length,
    st.st_mode & 0o222 == 0, let mapped = mapPlan(fd, length: length),
    matchesPlan(mapped, digest: digest)
  else { return nil }
  return mapped
}

private func writePlan(_ decoded: NSData, to url: URL) -> NSData? {
  let dir = url.deletingLastPathComponent()
  guard
    (try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)) != nil
  else { return nil }
  // Map the descriptor that received the verified bytes, even if another launch replaces the path.
  let tmp = dir.appendingPathComponent(UUID().uuidString)
  let fd = open(tmp.path, O_RDWR | O_CREAT | O_EXCL | O_CLOEXEC, 0o444)
  guard fd >= 0 else { return nil }
  defer { close(fd) }
  guard write(fd, decoded.bytes, decoded.length) == decoded.length,
    fsync(fd) == 0, fchmod(fd, 0o444) == 0, rename(tmp.path, url.path) == 0
  else {
    unlink(tmp.path)
    return nil
  }
  return mapPlan(fd, length: decoded.length)
}

func loadBundledPlan(_ data: NSData, cacheDirectory: URL? = nil, digest: String? = nil) -> NSData? {
  Data(referencing: data).withUnsafeBytes { raw in
    if raw.starts(with: "EXPL".utf8) { return data }
    guard let expected = digest ?? Bundle.main.infoDictionary?["ExactPlanSHA256"] as? String
    else { return nil }
    let directory =
      cacheDirectory
      ?? Bundle.main.bundleIdentifier.flatMap { id in
        guard !id.isEmpty, !id.contains("/"), !id.contains("..") else { return nil }
        return FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
          .appendingPathComponent(id, isDirectory: true)
      }
    let cache = directory?.appendingPathComponent("exact-plan.expl")
    return autoreleasepool { decodeFrame(raw, cache: cache, digest: expected) }
  }
}

func withDecodedPlanBytes<T>(_ data: Data, _ body: (UnsafeBufferPointer<UInt8>) -> T?) -> T? {
  data.withUnsafeBytes { raw in
    if raw.starts(with: "EXPL".utf8) { return body(raw.bindMemory(to: UInt8.self)) }
    return autoreleasepool {
      guard let decoded = decodeFrame(raw) else { return nil }
      return Data(referencing: decoded).withUnsafeBytes { body($0.bindMemory(to: UInt8.self)) }
    }
  }
}
