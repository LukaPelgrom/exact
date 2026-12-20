// The vector record as a host reads it: the binary form `src/record.rs`
// writes, decoded once into paths and paint. No SVG is parsed here.
import CoreGraphics
import Foundation

public enum VectorPaint {
  case none
  /// The host's inherited text colour.
  case current
  /// RGBA under light and dark.
  case color(UInt32, UInt32)
  /// A value the engine sets: an index into the record's rows.
  case row(Int)
}

#if VECTOR_SEEDS
  extension VectorPaint: Equatable {}
#endif

public struct VectorShape {
  public var path: CGPath
  public var fill: VectorPaint
  public var fillOpacity: CGFloat = 1
  public var evenOdd = false
  public var stroke: VectorPaint = .none
  public var strokeOpacity: CGFloat = 1
  public var width: CGFloat = 1
  public var cap: CGLineCap = .butt
  public var join: CGLineJoin = .miter
  public var miter: CGFloat = 4
  public var dashes: [CGFloat] = []
  public var dashOffset: CGFloat = 0
}

public struct VectorNode {
  public var parent: Int?
  public var transform: CGAffineTransform?
  public var opacity: Float
  public var shape: VectorShape?
}

public struct VectorRecord {
  public var viewBox: CGRect?
  /// nil is `none`; otherwise x and y, each 0 (min), 1 (mid) or 2 (max).
  public var align: (Int, Int)?
  public var slice: Bool
  public var label: String?
  public var nodes: [VectorNode]
  public var rows: [(site: UInt32, what: UInt8)]
  /// Catalogue row index to receiving shape, independent of inherited paints.
  public var boundShapes: [Int: Int] = [:]

  /// The transform from user units into a box of `size` (SVG 2 §8.2).
  public func viewBoxTransform(_ size: CGSize) -> CGAffineTransform {
    guard let vb = viewBox, vb.width > 0, vb.height > 0 else { return .identity }
    var (sx, sy, ax, ay) = (size.width / vb.width, size.height / vb.height, CGFloat(0), CGFloat(0))
    if let (x, y) = align {
      let s = slice ? max(sx, sy) : min(sx, sy)
      (sx, sy, ax, ay) = (s, s, CGFloat(x) / 2, CGFloat(y) / 2)
    }
    let tx = -vb.minX * sx + (size.width - vb.width * sx) * ax
    let ty = -vb.minY * sy + (size.height - vb.height * sy) * ay
    return CGAffineTransform(a: sx, b: 0, c: 0, d: sy, tx: tx, ty: ty)
  }
}

public enum VectorRecordError: Error {
  case truncated
  case kind(UInt8)
  case paint(UInt8)
  case verb(UInt8)
  case nonFinite, invalidParent, invalidRow, budgetExceeded
}

private let kappa: CGFloat = 0.5522848
private let maxComputedDashes: CGFloat = 1000
private let minDashPeriod: CGFloat = 0.25
private let runtimeMaxWireBytes = 65_536
private let runtimeMaxNodes = 256
private let runtimeMaxSegments = 2_048
private let runtimeMaxDepth = 8
let runtimeMaxCoord: CGFloat = 100_000
let runtimeMaxStrokeWidth: CGFloat = 64
private let runtimeMaxMiterLimit: CGFloat = 10

private struct Reader {
  let data: UnsafeRawBufferPointer
  public var at: Int
  var remaining: Int { max(0, data.count - at) }
  mutating func u8() throws -> UInt8 {
    guard at < data.count else { throw VectorRecordError.truncated }
    defer { at += 1 }
    return data[at]
  }
  mutating func u16() throws -> UInt16 {
    guard at + 2 <= data.count else { throw VectorRecordError.truncated }
    defer { at += 2 }
    return UInt16(littleEndian: data.loadUnaligned(fromByteOffset: at, as: UInt16.self))
  }
  mutating func u32() throws -> UInt32 {
    guard at + 4 <= data.count else { throw VectorRecordError.truncated }
    defer { at += 4 }
    return UInt32(littleEndian: data.loadUnaligned(fromByteOffset: at, as: UInt32.self))
  }
  mutating func f() throws -> CGFloat {
    let value = CGFloat(Float(bitPattern: try u32()))
    guard value.isFinite else { throw VectorRecordError.nonFinite }
    return value
  }
  mutating func paint(rowCount: Int) throws -> VectorPaint {
    switch try u8() {
    case 0: return .none
    case 1: return .current
    case 2:
      let c = try u32()
      return .color(c, c)
    case 3: return .color(try u32(), try u32())
    case 4:
      let idx = Int(try u16())
      guard idx < rowCount else { throw VectorRecordError.invalidRow }
      return .row(idx)
    case let t: throw VectorRecordError.paint(t)
    }
  }
}

extension VectorRecord {
  /// Decode one record from `data` at `offset`; returns the record and the offset after it.
  public static func decode(_ data: Data, at offset: Int = 0) throws -> (VectorRecord, Int) {
    try decode(data, range: offset..<max(offset, data.count))
  }

  /// Decode an untrusted runtime `VectorScene` record enforcing LLP 1210.000 D6.2 ceilings.
  public static func decodeRuntime(_ data: Data) throws -> VectorRecord {
    guard data.count <= runtimeMaxWireBytes else { throw VectorRecordError.budgetExceeded }
    let (record, end) = try decode(data, range: 0..<data.count)
    guard record.boundShapes.isEmpty, end == data.count, record.nodes.count <= runtimeMaxNodes
    else {
      throw VectorRecordError.budgetExceeded
    }
    var depths: [Int] = []
    var totalSegments = 0
    for (i, node) in record.nodes.enumerated() {
      if let p = node.parent {
        if depths.isEmpty { depths = Array(repeating: 0, count: record.nodes.count) }
        depths[i] = depths[p] + 1
        guard depths[i] <= runtimeMaxDepth else { throw VectorRecordError.budgetExceeded }
      }
      if let s = node.shape {
        guard s.width <= runtimeMaxStrokeWidth, s.miter <= runtimeMaxMiterLimit else {
          throw VectorRecordError.budgetExceeded
        }
        s.path.applyWithBlock { _ in totalSegments += 1 }
        guard totalSegments <= runtimeMaxSegments else { throw VectorRecordError.budgetExceeded }
        let box = s.path.boundingBoxOfPath
        if !box.isNull {
          guard abs(box.minX) <= runtimeMaxCoord, abs(box.maxX) <= runtimeMaxCoord,
            abs(box.minY) <= runtimeMaxCoord, abs(box.maxY) <= runtimeMaxCoord
          else { throw VectorRecordError.budgetExceeded }
        }
      }
    }
    return record
  }

  /// Decode in place within one catalogue entry; no read may reach the next record.
  public static func decode(_ data: Data, range: Range<Int>) throws -> (VectorRecord, Int) {
    guard range.lowerBound >= 0, range.upperBound <= data.count else {
      throw VectorRecordError.truncated
    }
    var limit = range
    #if VECTOR_SEEDS
      if VectorView.seed == "vector-record-range" { limit = range.lowerBound..<data.count }
    #endif
    let (record, end) = try data.withUnsafeBytes {
      try decode(Reader(data: UnsafeRawBufferPointer(rebasing: $0[limit]), at: 0))
    }
    return (record, range.lowerBound + end)
  }

  private static func decode(_ reader: Reader) throws -> (VectorRecord, Int) {
    var r = reader
    let data = r.data
    let flags = try r.u8()
    let align = Int(try r.u8())
    let count = Int(try r.u16())
    let rowCount = Int(try r.u16())
    var viewBox: CGRect?
    if flags & 1 != 0 {
      viewBox = CGRect(x: try r.f(), y: try r.f(), width: try r.f(), height: try r.f())
    }
    var label: String?
    if flags & 4 != 0 {
      let n = Int(try r.u16())
      guard r.at + n <= data.count else { throw VectorRecordError.truncated }
      label = String(
        decoding: UnsafeRawBufferPointer(rebasing: data[r.at..<(r.at + n)]), as: UTF8.self)
      r.at += n
    }
    // Each node requires at least 4 header bytes and each row 5 bytes before reserving.
    guard count * 4 + rowCount * 5 <= r.remaining else { throw VectorRecordError.truncated }
    var nodes: [VectorNode] = []
    nodes.reserveCapacity(count)
    for index in 0..<count {
      let parent = try r.u16()
      let kind = try r.u8()
      let bits = try r.u8()
      let parentIndex: Int?
      if parent == 0xffff {
        parentIndex = nil
      } else {
        let p = Int(parent)
        guard p < index else { throw VectorRecordError.invalidParent }
        parentIndex = p
      }
      var node = VectorNode(parent: parentIndex, transform: nil, opacity: 1, shape: nil)
      if bits & 1 != 0 {
        node.transform = CGAffineTransform(
          a: try r.f(), b: try r.f(), c: try r.f(), d: try r.f(), tx: try r.f(), ty: try r.f())
      }
      if bits & 2 != 0 { node.opacity = Float(try r.f()) }
      if kind != 0 {
        let fill = try r.paint(rowCount: rowCount)
        let fillOpacity: CGFloat = bits & 32 != 0 ? try r.f() : 1
        var (stroke, dashes): (VectorPaint, [CGFloat]) = (.none, [])
        var (width, miter, dashOffset, strokeOpacity) = (
          CGFloat(1), CGFloat(4), CGFloat(0), CGFloat(1)
        )
        var (cap, join) = (CGLineCap.butt, CGLineJoin.miter)
        if bits & 8 != 0 {
          stroke = try r.paint(rowCount: rowCount)
          width = try r.f()
          guard width >= 0 else { throw VectorRecordError.budgetExceeded }
          let c = try r.u8()
          cap = c == 0 ? .butt : (c == 1 ? .round : .square)
          let j = try r.u8()
          join = j == 0 ? .miter : (j == 1 ? .round : .bevel)
          miter = try r.f()
          guard miter >= 1 else { throw VectorRecordError.budgetExceeded }
          if bits & 16 != 0 {
            let n = Int(try r.u8())
            guard n * 4 + 4 <= r.remaining else { throw VectorRecordError.truncated }
            dashes = try (0..<n).map { _ in
              let d = try r.f()
              guard d >= 0 else { throw VectorRecordError.budgetExceeded }
              return d
            }
            dashOffset = try r.f()
          }
          if bits & 64 != 0 { strokeOpacity = try r.f() }
        }
        let (builtPath, pathLen) = try path(kind, &r, !dashes.isEmpty)
        var s = VectorShape(
          path: builtPath, fill: fill, fillOpacity: fillOpacity, evenOdd: bits & 4 != 0,
          stroke: stroke, strokeOpacity: strokeOpacity, width: width, cap: cap, join: join,
          miter: miter, dashes: dashes, dashOffset: dashOffset)
        if !s.dashes.isEmpty {
          let period = s.dashes.reduce(0, +)
          guard period >= minDashPeriod,
            (pathLen / period) * CGFloat(s.dashes.count) <= maxComputedDashes
          else { throw VectorRecordError.budgetExceeded }
          // Dashes are static: the path is dashed once, measured at
          // 64 times its size so the dash lengths follow the curve
          // as closely as a browser measures it.
          var up = CGAffineTransform(scaleX: 64, y: 64)
          var down = CGAffineTransform(scaleX: 1 / 64, y: 1 / 64)
          if let big = s.path.copy(using: &up),
            let back = big.copy(
              dashingWithPhase: s.dashOffset * 64, lengths: s.dashes.map { $0 * 64 }
            ).copy(using: &down)
          {
            s.path = back
            s.dashes = []
          }
        }
        node.shape = s
      }
      nodes.append(node)
    }
    var boundShapes: [Int: Int] = [:]
    let rows = try (0..<rowCount).map { index in
      let site = try r.u32()
      let what = try r.u8()
      guard what <= 6 else { throw VectorRecordError.invalidRow }
      if what >= 3 {
        let node = Int(try r.u16())
        guard nodes.indices.contains(node), nodes[node].shape != nil else {
          throw VectorRecordError.invalidRow
        }
        boundShapes[index] = node
      }
      return (site: site, what: what)
    }
    let fit: (Int, Int)? = align == 0 ? nil : ((align - 1) % 3, (align - 1) / 3)
    return (
      VectorRecord(
        viewBox: viewBox, align: fit, slice: flags & 2 != 0, label: label, nodes: nodes, rows: rows,
        boundShapes: boundShapes),
      r.at
    )
  }

  /// The shape's outline: segments, or an ellipse or rect drawn as SVG 2
  /// §10 draws it (start point and direction included, so dashes agree).
  private static func path(_ kind: UInt8, _ r: inout Reader, _ measure: Bool) throws -> (
    CGPath, CGFloat
  ) {
    let p = CGMutablePath()
    var length: CGFloat = 0
    switch kind {
    case 1:
      let n = Int(try r.u16())
      guard n <= r.remaining else { throw VectorRecordError.truncated }
      let verbStart = r.at
      r.at += n
      var (cx, cy, sx, sy): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 0)
      for idx in verbStart..<(verbStart + n) {
        switch r.data[idx] {
        case 0:
          let (nx, ny) = (try r.f(), try r.f())
          p.move(to: CGPoint(x: nx, y: ny))
          (cx, cy, sx, sy) = (nx, ny, nx, ny)
        case 1:
          let (nx, ny) = (try r.f(), try r.f())
          p.addLine(to: CGPoint(x: nx, y: ny))
          if measure { length += hypot(nx - cx, ny - cy) }
          (cx, cy) = (nx, ny)
        case 2:
          let c1 = CGPoint(x: try r.f(), y: try r.f())
          let c2 = CGPoint(x: try r.f(), y: try r.f())
          let end = CGPoint(x: try r.f(), y: try r.f())
          p.addCurve(to: end, control1: c1, control2: c2)
          if measure {
            length +=
              hypot(c1.x - cx, c1.y - cy) + hypot(c2.x - c1.x, c2.y - c1.y)
              + hypot(end.x - c2.x, end.y - c2.y)
          }
          (cx, cy) = (end.x, end.y)
        case 3:
          p.closeSubpath()
          if measure { length += hypot(sx - cx, sy - cy) }
          (cx, cy) = (sx, sy)
        case let v: throw VectorRecordError.verb(v)
        }
      }
    case 2:
      let (cx, cy, rx, ry) = (try r.f(), try r.f(), try r.f(), try r.f())
      if measure { length = 2 * .pi * hypot(rx, ry) }
      let (kx, ky) = (rx * kappa, ry * kappa)
      p.move(to: CGPoint(x: cx + rx, y: cy))
      p.addCurve(
        to: CGPoint(x: cx, y: cy + ry), control1: CGPoint(x: cx + rx, y: cy + ky),
        control2: CGPoint(x: cx + kx, y: cy + ry))
      p.addCurve(
        to: CGPoint(x: cx - rx, y: cy), control1: CGPoint(x: cx - kx, y: cy + ry),
        control2: CGPoint(x: cx - rx, y: cy + ky))
      p.addCurve(
        to: CGPoint(x: cx, y: cy - ry), control1: CGPoint(x: cx - rx, y: cy - ky),
        control2: CGPoint(x: cx - kx, y: cy - ry))
      p.addCurve(
        to: CGPoint(x: cx + rx, y: cy), control1: CGPoint(x: cx + kx, y: cy - ry),
        control2: CGPoint(x: cx + rx, y: cy - ky))
      p.closeSubpath()
    case 3:
      let (x, y, w, h, rx, ry) = (try r.f(), try r.f(), try r.f(), try r.f(), try r.f(), try r.f())
      if measure { length = 2 * (max(0, w) + max(0, h)) }
      if rx <= 0 || ry <= 0 {
        p.move(to: CGPoint(x: x, y: y))
        p.addLine(to: CGPoint(x: x + w, y: y))
        p.addLine(to: CGPoint(x: x + w, y: y + h))
        p.addLine(to: CGPoint(x: x, y: y + h))
        p.closeSubpath()
      } else {
        let (kx, ky, rr, b) = (rx * kappa, ry * kappa, x + w, y + h)
        p.move(to: CGPoint(x: x + rx, y: y))
        p.addLine(to: CGPoint(x: rr - rx, y: y))
        p.addCurve(
          to: CGPoint(x: rr, y: y + ry), control1: CGPoint(x: rr - rx + kx, y: y),
          control2: CGPoint(x: rr, y: y + ry - ky))
        p.addLine(to: CGPoint(x: rr, y: b - ry))
        p.addCurve(
          to: CGPoint(x: rr - rx, y: b), control1: CGPoint(x: rr, y: b - ry + ky),
          control2: CGPoint(x: rr - rx + kx, y: b))
        p.addLine(to: CGPoint(x: x + rx, y: b))
        p.addCurve(
          to: CGPoint(x: x, y: b - ry), control1: CGPoint(x: x + rx - kx, y: b),
          control2: CGPoint(x: x, y: b - ry + ky))
        p.addLine(to: CGPoint(x: x, y: y + ry))
        p.addCurve(
          to: CGPoint(x: x + rx, y: y), control1: CGPoint(x: x, y: y + ry - ky),
          control2: CGPoint(x: x + rx - kx, y: y))
        p.closeSubpath()
      }
    default: throw VectorRecordError.kind(kind)
    }
    return (p, length)
  }
}
