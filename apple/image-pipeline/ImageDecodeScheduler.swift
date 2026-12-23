import CoreGraphics
import Dispatch
import Foundation

/// Session-owned `URLSessionDataDelegate` enforcing unified fail-closed redirect refusal
/// (`LLP 1172.000` E18) and a streaming 16 MiB body ceiling (`E15`) for Apple images (`LLP 1240.003` D1).
final class ImageSessionDelegate: NSObject, URLSessionDataDelegate, @unchecked Sendable {
  private let lock = NSLock()
  private var buffers: [Int: Data] = [:]
  private var responses: [Int: HTTPURLResponse] = [:]
  private var refusals: [Int: Error] = [:]
  private typealias Completion = (Data?, HTTPURLResponse?, Error?) -> Void
  private var handlers: [Int: (headers: ((HTTPURLResponse) -> Void)?, done: Completion)] = [:]
  private let maxBytes: Int

  init(maxBytes: Int = 16 * 1024 * 1024) {
    self.maxBytes = maxBytes
  }

  func register(
    _ task: URLSessionDataTask, headers: ((HTTPURLResponse) -> Void)? = nil,
    done: @escaping (Data?, HTTPURLResponse?, Error?) -> Void
  ) {
    lock.lock()
    handlers[task.taskIdentifier] = (headers, done)
    buffers[task.taskIdentifier] = Data()
    lock.unlock()
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) {
    lock.lock()
    refusals[task.taskIdentifier] = NSError(
      domain: "redirect-admission: image redirect refused", code: response.statusCode)
    lock.unlock()
    completionHandler(nil)
  }

  func urlSession(
    _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
  ) {
    lock.lock()
    let http = response as? HTTPURLResponse
    responses[dataTask.taskIdentifier] = http
    let headers = handlers[dataTask.taskIdentifier]?.headers
    lock.unlock()
    if let http { headers?(http) }
    completionHandler(.allow)
  }

  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    let id = dataTask.taskIdentifier
    lock.lock()
    if refusals[id] != nil {
      lock.unlock()
      return
    }
    let next = (buffers[id]?.count ?? 0) + data.count
    if next > maxBytes {
      refusals[id] = NSError(
        domain: "body-ceiling: image response \(next) exceeds \(maxBytes)", code: 413)
      buffers.removeValue(forKey: id)
      lock.unlock()
      dataTask.cancel()
      return
    }
    buffers[id, default: Data()].append(data)
    lock.unlock()
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    let id = task.taskIdentifier
    lock.lock()
    let done = handlers.removeValue(forKey: id)?.done
    let buf = buffers.removeValue(forKey: id)
    let resp = responses.removeValue(forKey: id)
    let refusal = refusals.removeValue(forKey: id)
    lock.unlock()
    done?(refusal == nil && error == nil ? buf : nil, resp, refusal ?? error)
  }
}

final class NearbyImageInterests {
  private final class Interest {
    var ticket: UUID?
  }
  private let limit = 12
  private var attempted = Set<URL>()
  private var pending: [URL: Interest] = [:]
  var isEmpty: Bool { pending.isEmpty }
  var exhausted: Bool { attempted.count == limit && isEmpty }

  func replace(
    _ urls: [URL], start: ((URL, @escaping () -> Void) -> UUID)?, cancel: (URL, UUID) -> Void
  ) {
    for (url, old) in pending where !urls.contains(url) {
      pending.removeValue(forKey: url)
      if let ticket = old.ticket { cancel(url, ticket) }
    }
    guard let start else { return }
    for url in urls where attempted.count < limit && attempted.insert(url).inserted {
      let interest = Interest()
      pending[url] = interest
      interest.ticket = start(url) { [weak self] in
        self?.pending.removeValue(forKey: url)
      }
    }
  }
}

func nearbyImageURL(_ source: String, from origin: URL) -> URL? {
  guard let url = URL(string: source), url.scheme == "https" || url.scheme == "http",
    url.host != nil, url.scheme == origin.scheme, url.host == origin.host, url.port == origin.port,
    url.user == nil, url.password == nil, origin.user == nil, origin.password == nil
  else { return nil }
  return url
}

/// Viewport priority ranking for image fetches and decodes (`LLP 1240.003` D1).
enum ImagePriority: Int, Comparable {
  case prefetch = 0
  case behind = 1
  case lookahead = 2
  case nearby = 3
  case visible = 4
  static let overscan: CGFloat = 600

  static func < (lhs: ImagePriority, rhs: ImagePriority) -> Bool {
    lhs.rawValue < rhs.rawValue
  }

  func canFetch(active: Int, limit: Int, lookahead: Int) -> Bool {
    active < limit
      && (self == .visible || active < lookahead)
  }

  var taskPriority: Float {
    switch self {
    case .nearby: return 0.60
    case .visible: return 0.85
    case .lookahead: return 0.55
    case .behind: return 0.25
    case .prefetch: return 0.10
    }
  }
}

/// Drop cancelled entries and choose the newest of the highest priority in one pass.
func nextImageFetch<Entry>(
  _ pending: inout [Entry], active: Int, limit: Int, lookahead: Int,
  priority: (Entry) -> ImagePriority?
) -> Entry? {
  var write = 0
  var best = 0
  var highest = ImagePriority.prefetch
  for read in pending.indices {
    guard let rank = priority(pending[read]) else { continue }
    if write != read { pending[write] = pending[read] }
    if rank >= highest {
      best = write
      highest = rank
    }
    write += 1
  }
  pending.removeSubrange(write...)
  guard write > 0, highest.canFetch(active: active, limit: limit, lookahead: lookahead) else {
    return nil
  }
  return pending.remove(at: best)
}

/// Session-owned bounded concurrent priority decode scheduler (`LLP 1240.003` D1, `P12`).
/// Replaces a single serial decode queue with `maxConcurrent` parallel workers while ranking
/// queued jobs by viewport priority (LIFO within equal priority) and skipping cancelled jobs.
final class ImageDecodeScheduler: @unchecked Sendable {
  private struct Job {
    let id: UUID
    let isCancelled: () -> Bool
    let run: () -> Void
  }

  private let lock = NSLock()
  private let queue = DispatchQueue(
    label: "exact.image.decode", qos: .userInitiated, attributes: .concurrent)
  private var buckets: [[Job?]] = Array(repeating: [], count: ImagePriority.visible.rawValue + 1)
  private var locations: [UUID: (bucket: Int, index: Int)] = [:]
  private var active = 0
  private let maxConcurrent: Int

  init(maxConcurrent: Int? = nil) {
    let cores = max(2, ProcessInfo.processInfo.activeProcessorCount)
    let defaultCap = min(4, max(2, cores / 2))
    self.maxConcurrent = max(1, maxConcurrent ?? defaultCap)
  }

  @discardableResult
  func enqueue(
    priority: ImagePriority,
    isCancelled: @escaping () -> Bool = { false },
    work: @escaping () -> Void
  ) -> UUID {
    let id = UUID()
    lock.withLock {
      append(Job(id: id, isCancelled: isCancelled, run: work), to: priority.rawValue)
    }
    drain()
    return id
  }

  private func append(_ job: Job, to bucket: Int) {
    locations[job.id] = (bucket, buckets[bucket].count)
    buckets[bucket].append(job)
  }

  // Both helpers run under lock. Rebuild a sparse bucket in order so a busy
  // worker can hold two jobs through any number of priority changes.
  private func remove(_ id: UUID) -> Job? {
    guard let (b, index) = locations.removeValue(forKey: id) else { return nil }
    let job = buckets[b][index]
    buckets[b][index] = nil
    while let last = buckets[b].last, last == nil { buckets[b].removeLast() }
    if buckets[b].count > 2 * locations.count + 32 {
      let pending = buckets[b]
      buckets[b] = []
      for case let job? in pending { append(job, to: b) }
    }
    return job
  }

  func cancel(_ id: UUID) {
    let cancelled = lock.withLock { remove(id) }
    withExtendedLifetime(cancelled) {}
  }

  func updatePriority(_ id: UUID, to priority: ImagePriority) {
    lock.lock()
    if let job = remove(id) { append(job, to: priority.rawValue) }
    lock.unlock()
  }

  private func nextJob() -> Job? {
    guard active < maxConcurrent else { return nil }
    for b in buckets.indices.reversed() {
      while let slot = buckets[b].popLast() {
        guard let job = slot else { continue }
        locations.removeValue(forKey: job.id)
        if job.isCancelled() { continue }
        active += 1
        return job
      }
    }
    return nil
  }

  private func drain() {
    while let job = lock.withLock({ nextJob() }) {
      queue.async { [weak self] in
        if !job.isCancelled() {
          job.run()
        }
        guard let self else { return }
        self.lock.withLock { self.active -= 1 }
        self.drain()
      }
    }
  }
}

/// Pure viewport priority classifier shared by mount and scroll rebalancing (`LLP 1240.005` D2).
func classifyImagePriority(frame: CGRect, contentRect: CGRect, inWindow: Bool) -> ImagePriority {
  guard inWindow else { return .behind }
  if contentRect.insetBy(dx: -40, dy: -40).intersects(frame) { return .visible }
  return contentRect.insetBy(dx: -300, dy: -ImagePriority.overscan).intersects(frame)
    ? .lookahead : .behind
}

/// Bounded per-session remote image failure backoff (`LLP 1240.005` D2, `P11`, `P12`, `P13`).
/// Records only actual load failures (never cancellations, decoded `status-image` non-2xx replies,
/// or HTTP 200 corrupt-decode replies).
struct ImageFailureBackoff {
  private struct Entry {
    var attempts: Int
    var retryAfter: Double
  }

  private var entries: [URL: Entry] = [:]
  private let cap = 512

  func remainingSeconds(for url: URL, now: Double) -> Double? {
    guard let entry = entries[url] else { return nil }
    let left = entry.retryAfter - now
    return left > 0 ? left : nil
  }

  mutating func recordFailure(for url: URL, statusCode: Int?, now: Double) {
    if entries.count >= cap, entries[url] == nil {
      entries = entries.filter { $0.value.retryAfter > now }
      if entries.count >= cap,
        let oldest = entries.min(by: { $0.value.retryAfter < $1.value.retryAfter })?.key
      {
        entries.removeValue(forKey: oldest)
      }
    }
    let nextAttempts = (entries[url]?.attempts ?? 0) + 1
    let missing = statusCode == 404 || statusCode == 410
    let shift = min(nextAttempts - 1, 4)
    let delay = missing ? 30.0 : min(30.0, Double(2 << shift))
    entries[url] = Entry(attempts: nextAttempts, retryAfter: now + delay)
  }

  mutating func clear(_ url: URL) {
    entries.removeValue(forKey: url)
  }

  mutating func clearAll() {
    entries.removeAll()
  }
}

/// Parses RFC 9110 `Retry-After` (delta-seconds `1*DIGIT` or HTTP-date) for one-shot transient
/// 503/429 retry. Absent header uses a 0.25 s default; a present empty, malformed, negative, or
/// over-budget header returns `nil` so automatic retries never shorten a server-requested cooldown.
func parseImageRetryAfterDelay(
  header: String?, now: Date = Date(), maxBudgetSeconds: Double = 1.0
) -> Double? {
  guard let header else { return 0.25 }
  let raw = header.trimmingCharacters(in: .whitespacesAndNewlines)
  guard !raw.isEmpty else { return nil }
  if raw.utf8.allSatisfy({ $0 >= 48 && $0 <= 57 }) {
    guard let secs = UInt64(raw), Double(secs) <= maxBudgetSeconds else { return nil }
    return max(0.15, Double(secs))
  }
  let formats = [
    "EEE, dd MMM yyyy HH:mm:ss zzz",
    "EEEE, dd-MMM-yy HH:mm:ss zzz",
    "EEE MMM d HH:mm:ss yyyy",
  ]
  let formatter = DateFormatter()
  formatter.locale = Locale(identifier: "en_US_POSIX")
  formatter.timeZone = TimeZone(secondsFromGMT: 0)
  for fmt in formats {
    formatter.dateFormat = fmt
    if let date = formatter.date(from: raw) {
      let secs = date.timeIntervalSince(now)
      if secs > maxBudgetSeconds { return nil }
      return max(0.15, secs)
    }
  }
  return nil
}

extension ImageLoader.Flight {
  func isCancelled() -> Bool {
    lock.withLock { cancelled }
  }

  func livePriority() -> ImagePriority? {
    lock.withLock { cancelled ? nil : trackedPriority }
  }

  func currentRevalidating() -> ImageDiskCache.CachedEntry? {
    lock.withLock { revalidating }
  }

  func attachTaskIfLive(
    revalidating: ImageDiskCache.CachedEntry?,
    make: (ImagePriority) -> URLSessionDataTask
  ) -> URLSessionDataTask? {
    lock.withLock {
      guard !cancelled else { return nil }
      let task = make(trackedPriority)
      self.task = task
      self.revalidating = revalidating
      return task
    }
  }

  func clearTask() {
    lock.withLock { task = nil }
  }

  var transferState: URLSessionTask.State? {
    lock.withLock { cancelled ? nil : task?.state }
  }

  var detachedDownload: Bool { detached && transferState == .running }

  func receivedByteCount() -> Int64 {
    lock.withLock { task?.countOfBytesReceived ?? 0 }
  }

  func cancelAndTakeTask() -> URLSessionDataTask? {
    lock.withLock {
      cancelled = true
      defer { task = nil }
      return task
    }
  }
}

extension ImageLoader {
  func clearNearbyImages() {
    lastLookahead = nil
    nearby.replace([], start: nil, cancel: cancel)
  }

  typealias NearbyPhoto = (url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat)

  // The same list can report many offsets in one revision. Ask the scene for URLs only
  // on the first eligible report in that direction or when checking an older ticket.
  func scanNearby(
    list: UInt32, revision: UInt64, delta: Double, height: CGFloat, retainOnly: Bool,
    slow: (host: String?, deadline: TimeInterval),
    find: (String?, Bool) -> (NearbyPhoto, [String])?
  ) {
    guard slow.deadline > ProcessInfo.processInfo.systemUptime, abs(delta) < height / 4 else {
      if lastLookahead?.list == list { clearNearbyImages() }
      return
    }
    let forward = delta > 0
    if let last = lastLookahead, last == (list, revision, forward) { return }
    if !retainOnly { lastLookahead = (list, revision, forward) }
    guard let (spec, sources) = find(slow.host, forward) else {
      return nearby.replace([], start: nil, cancel: cancel)
    }
    let urls = sources.compactMap { nearbyImageURL($0, from: spec.url) }
    nearby.replace(
      urls,
      start: retainOnly
        ? nil
        : { url, done in
          self.load(url, pixels: spec.pixels, fit: spec.fit, scale: spec.scale, priority: .nearby) {
            _ in done()
          }
        }, cancel: cancel)
  }

  private static let detachedLimit = 12

  private func discardFlight(_ url: URL, _ flight: Flight) {
    flight.cancelAndTakeTask()?.cancel()
    if let jobId = flight.decodeJobId { scheduler.cancel(jobId) }
    flights.removeValue(forKey: url)
  }

  func releaseUnusedFlight(_ url: URL, _ flight: Flight, keeping demand: Demand) {
    guard !flight.noStore, flight.statusError == nil else { return discardFlight(url, flight) }
    if flight.decoding { return refreshPriority(flight) }
    // A completed task can still have its response queued on main.
    let state = flight.transferState
    if flight.data == nil && state != .completed {
      guard demand.priority == .visible, state == .running,
        flights.values.reduce(0, { $0 + ($1.detachedDownload ? 1 : 0) }) < Self.detachedLimit
      else { return discardFlight(url, flight) }
    }
    flight.detachedDemand = Demand(
      pixels: demand.pixels, fit: demand.fit, scale: demand.scale, priority: .prefetch
    ) { _ in }
    flight.diskOnly = demand.priority != .visible
    refreshPriority(flight)
    decodeNext(url, flight)
  }

  /// Evicts least-progressed detached background flights when a visible row needs a socket slot.
  func evictDetachedFlightIfNeeded() {
    var count = 0
    var victim: (URL, Flight, Int64)?
    for (url, flight) in flights where flight.detachedDownload {
      count += 1
      let bytes = flight.receivedByteCount()
      if victim == nil || bytes < victim!.2 { victim = (url, flight, bytes) }
    }
    guard count >= Self.detachedLimit, let (url, flight, _) = victim else { return }
    discardFlight(url, flight)
  }

  func acceptHit(_ url: URL, _ flight: Flight, _ entry: ImageDiskCache.CachedEntry, stale: Bool) {
    guard flights[url] === flight else { return }
    guard !flight.demands.isEmpty else {
      // The lookup is over. A later subscriber needs a new lookup, even during cancellation.
      flights.removeValue(forKey: url)
      return
    }
    flight.fromDisk = true
    flight.data = entry.data
    decodeNext(url, flight)
    if stale { revalidateBackground(url, existing: entry) }
  }

  /// Off-main disk lookup and deadlock-free off-main cache-miss dispatch (`LLP 1240.005` D1).
  func startLookupAndFetch(_ url: URL, _ flight: Flight, inSession: Bool) {
    diskCache.lookupAsync(url) { [weak self, weak flight] disk in
      guard let self, let flight else { return }
      if flight.isCancelled() { return }
      var revalidating: ImageDiskCache.CachedEntry?
      if let disk {
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
        let state = self.diskCache.freshness(
          disk.meta, nowWallMs: nowMs, inSessionDelivered: inSession)
        switch state {
        case .fresh, .staleWhileRevalidate:
          return DispatchQueue.main.async {
            self.acceptHit(url, flight, disk, stale: state == .staleWhileRevalidate)
          }
        case .revalidate:
          revalidating = disk
        case .expired:
          break
        }
      }
      // Queue cache-miss tasks behind a bounded priority gate (`maxConcurrentNetworkFetches`)
      // so off-screen rows never flood URLSession's socket queue ahead of visible rows on
      // high-latency / lossy networks, and cancelling a queued row never hits the server.
      self.enqueueNetworkFetch(url, flight, revalidating: revalidating)
    }
  }

  func enqueueNetworkFetch(
    _ url: URL, _ flight: Flight, revalidating: ImageDiskCache.CachedEntry?
  ) {
    fetchLock.lock()
    if !flight.isCancelled() {
      pendingNetworkFetches.append((url, flight, revalidating))
    }
    fetchLock.unlock()
    drainNetworkFetches()
  }

  func releaseNetworkFetchSlot() {
    fetchLock.lock()
    if activeNetworkFetches > 0 { activeNetworkFetches -= 1 }
    fetchLock.unlock()
    drainNetworkFetches()
  }

  func drainNetworkFetches() {
    while true {
      fetchLock.lock()
      guard
        let (url, flight, revalidating) = nextImageFetch(
          &pendingNetworkFetches, active: activeNetworkFetches, limit: maxConcurrentNetworkFetches,
          lookahead: maxConcurrentLookaheadFetches, priority: { $0.1.livePriority() })
      else {
        fetchLock.unlock()
        return
      }
      guard
        let task = flight.attachTaskIfLive(
          revalidating: revalidating,
          make: { prio in
            let t = self.session.dataTask(
              with: ImageDiskCache.makeRequest(url, revalidating: revalidating))
            t.priority = prio.taskPriority
            return t
          })
      else {
        fetchLock.unlock()
        continue
      }
      activeNetworkFetches += 1
      fetchLock.unlock()
      self.recordNetworkRequest(url)
      let started = ProcessInfo.processInfo.systemUptime
      let headers = { [weak self, weak flight] (response: HTTPURLResponse) in
        guard ImageDiskCache.noStore(response) else { return }
        // The serial delegate queue posts this before completion, even for an empty body.
        DispatchQueue.main.async {
          guard let self, let flight, self.flights[url] === flight else { return }
          self.receivedNoStore(url, flight)
        }
      }
      self.delegate.register(task, headers: headers) {
        [weak self, weak flight] data, response, error in
        let finished = ProcessInfo.processInfo.systemUptime
        self?.releaseNetworkFetchSlot()
        DispatchQueue.main.async {
          guard let self, let flight, self.flights[url] === flight else { return }
          if error == nil, (200..<300).contains(response?.statusCode ?? 0),
            finished - started >= 0.1
          {
            self.slowSite = (url.host, finished + 30)
          }
          self.finishFetch(url, flight, data: data, response: response, error: error)
        }
      }
      task.resume()
    }
  }

  private func receivedNoStore(_ url: URL, _ flight: Flight) {
    flight.noStore = true
    guard flight.detachedDemand != nil else { return }
    flight.cancelAndTakeTask()?.cancel()
    flights.removeValue(forKey: url)
    guard !flight.demands.isEmpty else { return }
    let next = Flight()
    next.demands = flight.demands
    next.trackedPriority = flight.trackedPriority
    flights[url] = next
    DispatchQueue.global(qos: .userInitiated).async {
      self.enqueueNetworkFetch(url, next, revalidating: nil)
    }
  }

  func cachedRemoteLoaded(url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat) -> LoadedImage? {
    dispatchPrecondition(condition: .onQueue(.main))
    return lookupDecoded(remoteCacheKey(url, pixels, fit, scale))
  }

  func cachedAssetLoaded(named name: String, pixels: CGSize) -> LoadedImage? {
    dispatchPrecondition(condition: .onQueue(.main))
    let (cacheKey, _) = assetKey(name, pixels)
    return lookupDecoded(cacheKey)
  }

  func loadRemoteForRaster(
    _ url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat, priority: ImagePriority = .visible,
    done: @escaping (Result<LoadedImage, Error>) -> Void
  ) -> (NSString, UUID)? {
    dispatchPrecondition(condition: .onQueue(.main))
    if let cached = lookupDecoded(remoteCacheKey(url, pixels, fit, scale)) {
      DispatchQueue.main.async { done(.success(cached)) }
      return nil
    }
    let ticket = load(url, pixels: pixels, fit: fit, scale: scale, priority: priority, done: done)
    return ("url:\(url.absoluteString)" as NSString, ticket)
  }

  func cancelRemoteForRaster(_ key: NSString, _ ticket: UUID) -> Bool {
    dispatchPrecondition(condition: .onQueue(.main))
    guard let url = rasterURL(key) else { return false }
    cancel(url, ticket)
    return true
  }

  func updateRemotePriorityForRaster(_ key: NSString, _ ticket: UUID, to priority: ImagePriority) {
    dispatchPrecondition(condition: .onQueue(.main))
    if let url = rasterURL(key) { updatePriority(url, ticket, to: priority) }
  }

  private func rasterURL(_ key: NSString) -> URL? {
    key.hasPrefix("url:") ? URL(string: key.substring(from: 4)) : nil
  }

  /// Schedules a single bounded retry for transient HTTP 503/429 failures after establishing that
  /// no decodable image body was returned (preserving `/status-image` non-2xx image bodies) and
  /// honoring `Retry-After` (returning `false` if the server asks to wait longer than our 1 s cap).
  func scheduleTransientRetryIfEligible(
    _ url: URL, _ flight: Flight, statusCode: Int, response: HTTPURLResponse?
  ) -> Bool {
    guard statusCode == 503 || statusCode == 429,
      flight.retryCount == 0,
      self.flights[url] === flight,
      !flight.demands.isEmpty,
      !flight.isCancelled()
    else { return false }
    guard
      let delay = parseImageRetryAfterDelay(
        header: response?.value(forHTTPHeaderField: "Retry-After"))
    else { return false }
    flight.retryCount += 1
    flight.detachedDemand = nil
    flight.noStore = false
    flight.clearTask()
    flight.data = nil
    flight.response = nil
    flight.statusError = nil
    flight.fromDisk = false
    DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self, weak flight] in
      guard let self, let flight, self.flights[url] === flight, !flight.demands.isEmpty,
        !flight.isCancelled()
      else { return }
      self.startLookupAndFetch(url, flight, inSession: flight.inSession)
    }
    return true
  }

  func finishFetch(
    _ url: URL, _ flight: Flight, data: Data?, response: HTTPURLResponse?, error: Error?
  ) {
    let status = response?.statusCode ?? 200
    if status == 304, let rev = flight.currentRevalidating() {
      self.diskCache.refreshMetadata(url, existing: rev, response: response)
      self.failureBackoff.clear(url)
      flight.fromDisk = true
      flight.statusError = nil
      flight.data = rev.data
      self.decodeNext(url, flight)
      return
    }
    flight.response = response
    flight.statusError =
      (200..<300).contains(status) ? nil : NSError(domain: "image HTTP \(status)", code: status)
    if error == nil, data?.isEmpty ?? true,
      scheduleTransientRetryIfEligible(url, flight, statusCode: status, response: response)
    {
      return
    }
    guard error == nil, let data = data else {
      let isCancelled =
        (error as? URLError)?.code == .cancelled
        || (error as NSError?)?.code == NSURLErrorCancelled
      if self.backoffEnabled && !isCancelled {
        self.failureBackoff.recordFailure(
          for: url, statusCode: response?.statusCode, now: ProcessInfo.processInfo.systemUptime)
      }
      self.flights.removeValue(forKey: url)
      for demand in flight.demands.values {
        demand.done(
          .failure(
            error ?? flight.statusError ?? NSError(domain: "image has no bytes", code: 1)))
      }
      return
    }
    flight.data = data
    self.decodeNext(url, flight)
  }

  func revalidateBackground(_ url: URL, existing: ImageDiskCache.CachedEntry) {
    let priority = ImagePriority.prefetch
    let task = session.dataTask(with: ImageDiskCache.makeRequest(url, revalidating: existing))
    task.priority = priority.taskPriority
    delegate.register(task) { [weak self] data, response, error in
      guard let self else { return }
      guard error == nil, let http = response else { return }
      if http.statusCode == 304 {
        self.diskCache.refreshMetadata(url, existing: existing, response: http)
      } else if (200..<300).contains(http.statusCode), let data, !data.isEmpty {
        self.scheduler.enqueue(priority: priority) {
          if (try? ImageDiskCache.decodeRemote(
            data, pixels: CGSize(width: 64, height: 64), fit: 2, scale: 1))
            != nil
          {
            self.diskCache.store(url, response: http, data: data)
          }
        }
      }
    }
    task.resume()
  }

  func refreshPriority(_ flight: Flight) {
    let nextPriority = flight.demands.values.lazy.map(\.priority).max() ?? .prefetch
    flight.lock.lock()
    let promoted = nextPriority >= .nearby && nextPriority > flight.trackedPriority
    flight.trackedPriority = nextPriority
    let task = flight.task
    flight.lock.unlock()
    task?.priority = nextPriority.taskPriority
    // A promotion can open a slot without waiting for a fetch to finish.
    if promoted && task == nil {
      DispatchQueue.global(qos: .userInitiated).async { [weak self] in self?.drainNetworkFetches() }
    }
    if let jobId = flight.decodeJobId {
      scheduler.updatePriority(jobId, to: nextPriority)
    }
  }

  func updatePriority(_ url: URL, _ ticket: UUID, to priority: ImagePriority) {
    dispatchPrecondition(condition: .onQueue(.main))
    guard let flight = flights[url], let demand = flight.demands[ticket],
      demand.priority != priority
    else { return }
    flight.demands[ticket]?.priority = priority
    refreshPriority(flight)
  }
}
