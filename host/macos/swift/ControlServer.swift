import AppKit
import Foundation

/// Interactive CLI session socket server for `exact open macos /` -> `show` -> `press` -> `type`
/// -> `close` (`LLP 1252` Slice 2). Speaks newline-delimited JSON commands over an `AF_UNIX`
/// domain socket supplied via `--exact-control-socket <path>` without touching any global state (`P12`).
final class MacControlServer {
  private weak var host: SessionView?
  private let socketPath: String
  private let ioQueue = DispatchQueue(label: "exact.macos.control.io", qos: .userInitiated)
  private var acceptSource: DispatchSourceRead?

  init(socketPath: String, host: SessionView) {
    self.socketPath = socketPath
    self.host = host
  }

  deinit {
    stop()
  }

  private func setOption<T>(_ fd: Int32, _ key: Int32, _ value: T) {
    withUnsafeBytes(of: value) { bytes in
      _ = setsockopt(fd, SOL_SOCKET, key, bytes.baseAddress, socklen_t(bytes.count))
    }
  }

  func start() {
    unlink(socketPath)
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    guard fd >= 0 else { return }
    func fail(_ message: String) {
      fputs("exact-macos control server: \(message)\n", stderr)
      close(fd)
    }
    setOption(fd, SO_NOSIGPIPE, Int32(1))
    let flags = fcntl(fd, F_GETFL, 0)
    if flags >= 0 { _ = fcntl(fd, F_SETFL, flags | O_NONBLOCK) }
    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    let maxLen = MemoryLayout.size(ofValue: addr.sun_path)
    let length = socketPath.utf8.count
    guard length < maxLen else {
      return fail(
        "socket path length \(length) exceeds sun_path limit \(maxLen - 1): \(socketPath)")
    }
    withUnsafeMutableBytes(of: &addr.sun_path) { $0.copyBytes(from: socketPath.utf8) }
    let len = socklen_t(MemoryLayout<sockaddr_un>.size)
    let bound = withUnsafePointer(to: &addr) {
      $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { Darwin.bind(fd, $0, len) }
    }
    guard bound == 0, listen(fd, 8) == 0 else {
      return fail("bind/listen failed for \(socketPath): errno=\(errno)")
    }
    let src = DispatchSource.makeReadSource(fileDescriptor: fd, queue: ioQueue)
    src.setEventHandler { [weak self] in self?.acceptClient(fd) }
    src.setCancelHandler { close(fd) }
    acceptSource = src
    src.resume()
  }

  func stop() {
    acceptSource?.cancel()
    acceptSource = nil
    unlink(socketPath)
  }

  private func acceptClient(_ fd: Int32) {
    while case let clientFd = accept(fd, nil, nil), clientFd >= 0 {
      // On macOS/BSD, `accept()` inherits `O_NONBLOCK` from the listening socket. Clear it so off-main
      // blocking reads honor `SO_RCVTIMEO` instead of failing immediately with `EAGAIN` (`Wave 5d Bug #1`).
      let cflags = fcntl(clientFd, F_GETFL, 0)
      if cflags >= 0 && (cflags & O_NONBLOCK) != 0 {
        _ = fcntl(clientFd, F_SETFL, cflags & ~O_NONBLOCK)
      }
      setOption(clientFd, SO_NOSIGPIPE, Int32(1))
      let timeout = timeval(tv_sec: 5, tv_usec: 0)
      setOption(clientFd, SO_RCVTIMEO, timeout)
      setOption(clientFd, SO_SNDTIMEO, timeout)
      handleClientOffMain(clientFd)
    }
  }

  private static func retryInterrupted(_ operation: () -> Int) -> Int {
    var count: Int
    repeat {
      count = operation()
    } while count < 0 && errno == EINTR
    return count
  }

  private func handleClientOffMain(_ clientFd: Int32) {
    DispatchQueue.global(qos: .userInitiated).async { [weak self] in
      // Perform blocking socket reads off `.main` and off the accept queue so a slow client never
      // stalls the AppKit run loop or other clients.
      var requestBytes = Data()
      var buf = [UInt8](repeating: 0, count: 8_192)
      while requestBytes.count < 65_536 {
        let limit = min(buf.count, 65_536 - requestBytes.count)
        let n = Self.retryInterrupted { read(clientFd, &buf, limit) }
        guard n > 0 else { break }
        requestBytes.append(contentsOf: buf[..<n])
        if buf[..<n].contains(0x0A) { break }
      }
      // Frame NDJSON at the first newline so pipelined clients parse cleanly.
      let end = requestBytes.firstIndex(of: 0x0A) ?? requestBytes.endIndex
      let parsed = try? JSONSerialization.jsonObject(with: requestBytes[..<end]) as? Message
      DispatchQueue.main.async { [weak self] in
        let reply = self?.handleRequest(parsed) ?? Self.failure("host closed")
        DispatchQueue.global(qos: .userInitiated).async {
          Self.writeReplyAndClose(clientFd, reply: reply)
        }
      }
    }
  }

  private static func writeReplyAndClose(_ clientFd: Int32, reply: Message) {
    defer { close(clientFd) }
    guard var out = try? JSONSerialization.data(withJSONObject: reply, options: [.sortedKeys])
    else { return }
    out.append(0x0A)
    out.withUnsafeBytes { ptr in
      guard let base = ptr.baseAddress else { return }
      var written = 0
      while written < ptr.count {
        let n = retryInterrupted { write(clientFd, base + written, ptr.count - written) }
        guard n > 0 else { break }
        written += n
      }
    }
  }

  private typealias Message = [String: Any]

  private static func failure(_ reason: String) -> Message {
    ["ok": false, "error": reason]
  }

  @MainActor
  private func handleRequest(_ request: Message?) -> Message {
    guard let cmd = request else { return Self.failure("invalid request") }
    guard let host else { return Self.failure("host closed") }
    func currentURL() -> String { host.session.map { queryAppSessionURL($0) } ?? "/" }
    func show(_ ok: Bool) -> Message {
      let url = currentURL()
      let texts =
        host.snapshot.map { scene in
          scene.all.compactMap { id in
            let text = scene.text(id)
            return text.isEmpty ? nil : text
          }
        } ?? []
      return [
        "ok": ok,
        "url": url,
        "revision": host.snapshot?.header.revision ?? 0,
        "view_count": host.views.count,
        "texts": texts,
      ]
    }

    func open(_ url: String) -> Message {
      guard let session = host.session else { return Self.failure("session not ready") }
      let ok = Array(url.utf8).withUnsafeBufferPointer {
        exact_session_open(session, $0.baseAddress, $0.count)
      }
      if ok { host.take() }
      return show(ok)
    }
    let testId = cmd["testId"] as? String
    func target() -> UInt32? {
      guard let testId else { return nil }
      return host.testIds.first(where: { $0.value == testId })?.key
    }
    func control() -> NSView? { target().flatMap { host.views[$0] } }
    func field() -> UInt32? { testId.flatMap(host.nodeByTestId) }
    let op = cmd["op"] as? String ?? ""
    switch op {
    case "ping":
      return ["ok": true, "host": "macos"]
    case "open":
      return open(cmd["url"] as? String ?? "/")
    case "show":
      return show(true)
    case "press":
      guard let id = target() else { return Self.failure("unknown testId") }
      return show(host.performAccessiblePress(id))
    case "type":
      guard let value = cmd["text"] as? String, let id = field()
      else { return Self.failure("unknown field testId") }
      return show(host.postScriptText(id, value))
    case "scroll":
      guard let id = target() else { return Self.failure("unknown scroll testId") }
      let offset =
        (cmd["offset"] as? NSNumber)?.doubleValue ?? (cmd["y"] as? NSNumber)?.doubleValue ?? 0
      let ok = scriptAppScroll(host, id, offset)
      if ok { _ = scriptAppScrollSettle(host, id) }
      return show(ok)
    case "url":
      if let url = cmd["url"] as? String, !url.isEmpty, host.session != nil { return open(url) }
      return ["ok": true, "url": currentURL()]
    case "key":
      let chars = (cmd["key"] as? String) ?? (cmd["chars"] as? String) ?? ""
      let code = UInt16((cmd["keyCode"] as? NSNumber)?.intValue ?? 0)
      guard !chars.isEmpty || code != 0,
        let ev = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: host.window?.windowNumber ?? 0, context: nil, characters: chars,
          charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)
      else { return Self.failure("invalid key") }
      return show(host.dispatchMacKeyEvent(ev))
    case "submit":
      guard let id = field() else { return Self.failure("unknown field testId") }
      return show(deliverAppFieldSubmit(host, id))
    case "contextmenu":
      guard let id = target(), let v = host.views[id] else { return Self.failure("unknown testId") }
      let pt = v.convert(NSPoint(x: v.bounds.midX, y: v.bounds.midY), to: host)
      var res = show(host.triggerContextMenu(for: id, at: pt))
      res["items"] = host.lastContextMenuItems.map(\.title)
      return res
    case "select":
      guard let value = cmd["value"] as? String, let v = control()
      else { return Self.failure("unknown select testId") }
      return show(scriptMacSelectControl(v, value))
    case "toggle":
      guard let v = control() else { return Self.failure("unknown control testId") }
      return show(scriptMacToggleControl(v))
    case "range":
      let value =
        (cmd["value"] as? String) ?? (cmd["value"] as? NSNumber).map { String($0.doubleValue) }
      guard let value, let v = control() else { return Self.failure("unknown range testId") }
      return show(scriptMacRangeControl(v, value))
    case "back":
      return show(host.performNavigationBack())
    case "close":
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.02) { NSApp.terminate(nil) }
      return ["ok": true]
    default:
      return Self.failure("unknown op \(op)")
    }
  }
}
