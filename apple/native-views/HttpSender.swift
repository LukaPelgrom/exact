import Foundation

// One `exact:http` hop, after the carrier checked it against the app's grants. URLSession
// applies App Transport Security and the system TLS stack. The carrier follows redirects
// itself. The relay accepts one connection per hop, including on loopback.
private final class HttpHop: NSObject, URLSessionDataDelegate, @unchecked Sendable {
  typealias Event =
    @convention(c) (UnsafeRawPointer?, UInt8, UInt16, UnsafePointer<UInt8>?, Int)
    -> Bool
  private let out: UnsafeRawPointer?
  private let event: Event

  init(out: UnsafeRawPointer?, event: @escaping Event) {
    self.out = out
    self.event = event
  }

  private func send(_ kind: UInt8, _ status: UInt16 = 0, _ data: Data = Data()) -> Bool {
    data.withUnsafeBytes {
      event(out, kind, status, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
    }
  }

  func start(head: [String], body: Data) -> URLSessionDataTask? {
    guard (3...4).contains(head.count), let url = URL(string: head[0]),
      let port = Int(head[2])
    else {
      _ = send(3, 0, Data("malformed request".utf8))
      return nil
    }
    let config = URLSessionConfiguration.ephemeral
    config.timeoutIntervalForRequest = 30
    config.timeoutIntervalForResource = 35
    config.httpCookieStorage = nil
    config.urlCache = nil
    config.urlCredentialStorage = nil
    if port != 0 {
      config.connectionProxyDictionary = [
        "SOCKSEnable": 1, "SOCKSProxy": "127.0.0.1", "SOCKSPort": port,
      ]
    }
    var request = URLRequest(url: url)
    request.httpMethod = head[1]
    if head.count == 4 { request.setValue(head[3], forHTTPHeaderField: "Host") }
    if !body.isEmpty { request.httpBody = body }
    let session = URLSession(configuration: config, delegate: self, delegateQueue: nil)
    let task = session.dataTask(with: request)
    // The session keeps this delegate until the task completes.
    session.finishTasksAndInvalidate()
    return task
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) { completionHandler(nil) }

  func urlSession(
    _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
  ) {
    guard let http = response as? HTTPURLResponse else { return completionHandler(.cancel) }
    var bytes = 3
    var location = ""
    for (key, field) in http.allHeaderFields {
      guard let name = key as? String, let value = field as? String else {
        return completionHandler(.cancel)
      }
      bytes += name.utf8.count + value.utf8.count
      if name.caseInsensitiveCompare("Location") == .orderedSame { location = value }
    }
    guard event(out, 4, 0, nil, bytes) else { return completionHandler(.cancel) }
    let text = Data(location.utf8)
    completionHandler(send(0, UInt16(clamping: http.statusCode), text) ? .allow : .cancel)
  }

  /// Blocks while the carrier holds unread chunks, so the server waits on TCP.
  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    if !send(1, 0, data) { dataTask.cancel() }
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    if let error { _ = send(3, 0, Data(error.localizedDescription.utf8)) } else { _ = send(2) }
  }
}

// Both hosts transfer a newly started worker and retain it only on success.
func installIbexHTTP(_ worker: UnsafeMutableRawPointer) -> UnsafeMutableRawPointer? {
  let installed = exact_http_sender_install(
    worker,
    { head, headLen, body, bodyLen, out, event in
      let text = String(decoding: UnsafeBufferPointer(start: head, count: headLen), as: UTF8.self)
      let data = Data(UnsafeBufferPointer(start: body, count: bodyLen))
      let hop = HttpHop(out: out, event: event!)
      let task = hop.start(head: text.components(separatedBy: "\n"), body: data)
      return task.map { Unmanaged.passRetained($0).toOpaque() }
    },
    { task, resume in
      guard let task else { return }
      let handle = Unmanaged<URLSessionDataTask>.fromOpaque(task)
      if resume {
        handle.takeUnretainedValue().resume()
      } else {
        handle.takeRetainedValue().cancel()
      }
    })
  if installed { return worker }
  exact_mac_calls_close(worker)
  return nil
}
