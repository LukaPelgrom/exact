// A worker frame can supersede a queued report. Start each revision with
// what the engine actually saw and sample after AppKit has tiled the clip.
@MainActor final class MacScrollGeometry {
  private struct Reading: Equatable {
    let insets, frame, content: SIMD4<Float>

    init(_ sample: ExactScrollMeasurement) {
      let (e, f, c) = (sample.adjusted, sample.frame, sample.content)
      insets = SIMD4(e.top, e.right, e.bottom, e.left)
      frame = SIMD4(f.x, f.y, f.width, f.height)
      content = SIMD4(c.x, c.y, c.width, c.height)
    }
  }

  private var pending = false
  private var dirty: Set<UInt32> = []
  private var revision: UInt64?
  private typealias Reader = (id: ExactContentOwnerId, fields: UInt8, reported: Reading?)
  private var readers: [UInt32: Reader] = [:]

  func schedule(_ host: SessionView, node: UInt32? = nil, fields: UInt8 = .max) {
    if let node {
      guard let reader = readers[node], reader.fields & fields != 0 else { return }
      // The queued callback already carries the first clip.
      if pending { dirty.insert(node) }
    }
    guard !pending else { return }
    pending = true
    DispatchQueue.main.async { [weak host] in
      self.pending = false
      guard let host, !host.retired else { return }
      self.sample(host, node)
    }
  }

  func retry(_ host: SessionView) {
    if !dirty.isEmpty { schedule(host) }
  }

  private func sample(_ host: SessionView, _ first: UInt32?) {
    guard let session = host.session, let current = host.snapshot?.header.revision else { return }
    var changed = false
    func read(_ reader: Reader) {
      let (id, fields, reported) = reader
      guard let port = host.views[id.node] as? SceneScrollView,
        host.snapshot?.node(id.node)?.generation == id.generation
      else { return }
      let mounted = port.window != nil
      var sample = ExactScrollMeasurement()
      if mounted {
        func rect(_ r: CGRect, axes: UInt8) -> ExactSegmentRect {
          ExactSegmentRect(
            x: axes & 1 == 0 ? 0 : Float(r.origin.x), y: axes & 2 == 0 ? 0 : Float(r.origin.y),
            width: Float(r.width),
            height: Float(r.height))
        }
        if fields & 1 != 0 {
          let e = port.contentView.contentInsets
          sample.adjusted = ExactSafeAreaInsets(
            top: Float(e.top), right: Float(e.right), bottom: Float(e.bottom), left: Float(e.left))
        }
        if fields & 2 != 0 {
          sample.frame = rect(port.bounds, axes: fields >> 3)
        }
        if fields & 4 != 0 {
          sample.content = rect(port.documentView?.frame ?? .zero, axes: fields >> 5)
        }
      }
      let reading = mounted ? Reading(sample) : nil
      guard reading != reported else { return }
      let status =
        mounted
        ? exact_session_update_scroll_geometry(session, current, id, &sample)
        : exact_session_update_scroll_geometry(session, current, id, nil)
      if status >= 0 { readers[id.node]?.reported = reading }
      if status == -2 { dirty.insert(id.node) }
      if status > 0 { changed = true }
    }

    if current != revision {
      revision = current
      readers.removeAll(keepingCapacity: true)
      dirty.removeAll(keepingCapacity: true)
      var cursor = 0
      var id = ExactContentOwnerId()
      var fields: UInt8 = 0
      var prior = ExactScrollMeasurement()
      while true {
        let target = nextMacScrollGeometry(session, &cursor, &id, &fields, &prior)
        guard target != 0 else { break }
        let reader: Reader = (id, fields, target == 2 ? Reading(prior) : nil)
        readers[id.node] = reader
        read(reader)
      }
    } else {
      // Layout can enqueue another clip while we read this batch.
      let nodes = dirty
      dirty = []
      if let first, let reader = readers[first] { read(reader) }
      for node in nodes where node != first {
        if let reader = readers[node] { read(reader) }
      }
    }
    if changed && !macCoreOffMain { host.take() }
  }
}
