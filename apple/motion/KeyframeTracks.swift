import QuartzCore

private let linearTiming = CAMediaTimingFunction(name: .linear)
private let easeTiming = CAMediaTimingFunction(controlPoints: 0.25, 0.1, 0.25, 1.0)
private let easeInTiming = CAMediaTimingFunction(controlPoints: 0.42, 0.0, 1.0, 1.0)
private let easeOutTiming = CAMediaTimingFunction(controlPoints: 0.0, 0.0, 0.58, 1.0)
private let easeInOutTiming = CAMediaTimingFunction(controlPoints: 0.42, 0.0, 0.58, 1.0)
private let zeroKeyTime = NSNumber(value: 0.0)
private let oneKeyTime = NSNumber(value: 1.0)

@inline(__always)
private func keyTimeNumber(_ offset: Double) -> NSNumber {
  if offset == 0.0 { return zeroKeyTime }
  if offset == 1.0 { return oneKeyTime }
  return NSNumber(value: offset)
}

extension MotionEasingSpec {
  func timingFunction() -> CAMediaTimingFunction {
    switch self {
    case .linear: return linearTiming
    case .ease: return easeTiming
    case .easeIn: return easeInTiming
    case .easeOut: return easeOutTiming
    case .easeInOut: return easeInOutTiming
    case .cubicBezier(let x1, let y1, let x2, let y2):
      return CAMediaTimingFunction(controlPoints: x1, y1, x2, y2)
    }
  }

  /// Mirror cubic-bezier control points `(1 - x2, 1 - y2, 1 - x1, 1 - y1)` so playing a
  /// reversed keyframe track evaluates `1 - f(1 - u)` matching CSS Animations / Rust `exact_motion`.
  func reversed() -> MotionEasingSpec {
    switch self {
    case .linear:
      return .linear
    case .ease:
      return .cubicBezier(0.75, 0.0, 0.75, 0.9)
    case .easeIn:
      return .easeOut
    case .easeOut:
      return .easeIn
    case .easeInOut:
      return .easeInOut
    case .cubicBezier(let x1, let y1, let x2, let y2):
      return .cubicBezier(1.0 - x2, 1.0 - y2, 1.0 - x1, 1.0 - y1)
    }
  }

  func evaluate(at input: Double) -> Double {
    let x = min(max(input, 0.0), 1.0)
    switch self {
    case .linear:
      return x
    case .ease:
      return Self.solveBezier(x1: 0.25, y1: 0.1, x2: 0.25, y2: 1.0, x: x)
    case .easeIn:
      return Self.solveBezier(x1: 0.42, y1: 0.0, x2: 1.0, y2: 1.0, x: x)
    case .easeOut:
      return Self.solveBezier(x1: 0.0, y1: 0.0, x2: 0.58, y2: 1.0, x: x)
    case .easeInOut:
      return Self.solveBezier(x1: 0.42, y1: 0.0, x2: 0.58, y2: 1.0, x: x)
    case .cubicBezier(let x1, let y1, let x2, let y2):
      return Self.solveBezier(
        x1: Double(x1), y1: Double(y1), x2: Double(x2), y2: Double(y2), x: x
      )
    }
  }

  private static func solveBezier(
    x1: Double, y1: Double, x2: Double, y2: Double, x: Double
  ) -> Double {
    if x <= 0.0 { return 0.0 }
    if x >= 1.0 { return 1.0 }
    if x1 == y1 && x2 == y2 { return x }
    let cx = 3.0 * x1
    let bx = 3.0 * (x2 - x1) - cx
    let ax = 1.0 - cx - bx
    let eps = 1e-7
    var t = x
    var solved = false
    for _ in 0..<8 {
      let err = ((ax * t + bx) * t + cx) * t - x
      if abs(err) < eps {
        solved = true
        break
      }
      let slope = (3.0 * ax * t + 2.0 * bx) * t + cx
      if abs(slope) < 1e-6 { break }
      t -= err / slope
    }
    if !solved {
      var low = 0.0
      var high = 1.0
      t = x
      for _ in 0..<64 {
        if high - low <= eps { break }
        if ((ax * t + bx) * t + cx) * t < x {
          low = t
        } else {
          high = t
        }
        t = (low + high) * 0.5
      }
    }
    let cy = 3.0 * y1
    let by = 3.0 * (y2 - y1) - cy
    let ay = 1.0 - cy - by
    return ((ay * t + by) * t + cy) * t
  }
}

extension MotionAnimSpec {
  var fillsBefore: Bool { fillMode == 2 || fillMode == 3 }
  var fillsAfter: Bool { fillMode == 1 || fillMode == 3 }
  var initialProgress: Double { direction == 0 || direction == 2 ? 0 : 1 }

  var activeDuration: Double {
    if durationMs == 0 { return 0 }
    return infinite ? .infinity : Double(durationMs) / 1000 * Double(iterations)
  }
}

struct ResolvedTrack<T> {
  let times: [NSNumber]
  let values: [T]
  let timings: [CAMediaTimingFunction]
}

@MainActor protocol AppleKeyframeTracks {}

extension AppleKeyframeTracks {
  static func sameSpecIgnoringPaused(_ a: MotionAnimSpec, _ b: MotionAnimSpec) -> Bool {
    a.name == b.name
      && a.durationMs == b.durationMs
      && a.delayMs == b.delayMs
      && a.iterations == b.iterations
      && a.infinite == b.infinite
      && a.direction == b.direction
      && a.fillMode == b.fillMode
      && a.easing == b.easing
      && a.stops == b.stops
  }

  private static func directed(_ progress: Double, direction: UInt8, odd: Bool) -> Double {
    switch direction {
    case 1: return 1 - progress
    case 2: return odd ? 1 - progress : progress
    case 3: return odd ? progress : 1 - progress
    default: return progress
    }
  }

  static func finalDirectedProgress(_ spec: MotionAnimSpec) -> Double {
    finalDirectedProgress(
      direction: spec.direction, iterations: spec.iterations, infinite: spec.infinite)
  }

  static func finalDirectedProgress(direction: UInt8, iterations: Float, infinite: Bool) -> Double {
    if infinite { return directed(1, direction: direction, odd: false) }
    guard iterations.isFinite && iterations >= 0 else { return 0 }
    let count = Double(iterations)
    let whole = floor(count)
    let fraction = count - whole
    let odd = whole.truncatingRemainder(dividingBy: 2) != 0
    // At a positive whole count the last iteration ends at 1. Flip parity
    // instead of subtracting 1, which loses precision for large counts.
    if fraction == 0 && count > 0 {
      return directed(1, direction: direction, odd: !odd)
    }
    return directed(fraction, direction: direction, odd: odd)
  }

  /// Exact Web Animations / Rust `exact_motion` directed progress at local time `t` (seconds),
  /// or `nil` when the animation has no effect at `t`.
  static func directedProgress(_ spec: MotionAnimSpec, atLocalTime t: Double) -> Double? {
    guard t.isFinite, spec.durationMs.isFinite, spec.durationMs >= 0, spec.delayMs.isFinite,
      spec.iterations.isFinite, spec.iterations >= 0
    else { return nil }
    let dur = Double(spec.durationMs) / 1000.0
    let delay = Double(spec.delayMs) / 1000.0
    let activeDuration = spec.activeDuration
    let end = max(delay + activeDuration, 0)
    let before = t < max(delay, 0)
    let after = t >= end
    let active: Double
    if before {
      guard spec.fillsBefore else { return nil }
      active = max(t - delay, 0)
    } else if after {
      guard spec.fillsAfter else { return nil }
      active = max(min(t - delay, activeDuration), 0)
    } else {
      active = t - delay
    }
    let overall: Double
    if dur == 0.0 {
      overall = before ? 0.0 : (spec.infinite ? .infinity : Double(spec.iterations))
    } else {
      overall = active / dur
    }
    var simple: Double
    if !overall.isFinite {
      simple = 0.0
    } else {
      simple = overall - floor(overall)
    }
    if simple == 0.0 && !before && active == activeDuration
      && (spec.infinite || spec.iterations != 0)
    {
      simple = 1.0
    }
    let odd: Bool
    if (after && spec.infinite) || !overall.isFinite {
      odd = false
    } else if simple == 1.0 {
      odd = floor(overall).truncatingRemainder(dividingBy: 2.0) == 0.0
    } else {
      odd = floor(overall).truncatingRemainder(dividingBy: 2.0) != 0.0
    }
    return directed(simple, direction: spec.direction, odd: odd)
  }

  func sampleTrack<T>(
    spec: MotionAnimSpec,
    progress p: Double,
    resting: T,
    extract: (MotionStopSpec) -> T?,
    lerp: (T, T, Double) -> T
  ) -> T? {
    typealias Stop = (offset: Double, easing: MotionEasingSpec, value: T)
    var lower: Stop?
    var upper: Stop?
    for stop in spec.stops {
      guard let value = extract(stop) else { continue }
      let offset = Double(stop.offset)
      lower = upper
      if lower == nil && offset > 0 { lower = (0, spec.easing, resting) }
      upper = (offset, stop.easing ?? spec.easing, value)
      // Offsets are ordered. At an exact match the last stop at this offset wins.
      if lower != nil && offset > p { break }
    }
    guard var hi = upper else { return nil }
    if hi.offset < 1 && (lower == nil || hi.offset <= p) {
      lower = hi
      hi = (1, spec.easing, resting)
    }
    guard let lo = lower else { return hi.value }
    let span = hi.offset - lo.offset
    if span <= 0 { return p >= hi.offset ? hi.value : lo.value }
    return lerp(lo.value, hi.value, lo.easing.evaluate(at: (p - lo.offset) / span))
  }

  func buildTrack<T>(
    spec: MotionAnimSpec,
    reverse: Bool,
    resting: T,
    extract: (MotionStopSpec) -> T?
  ) -> ResolvedTrack<T>? {
    var times: [NSNumber] = []
    var values: [T] = []
    var timings: [CAMediaTimingFunction] = []
    var previous = spec.easing
    var needsEnd = false
    func emit(_ time: Double, _ easing: MotionEasingSpec, _ value: T) {
      // The easing belongs to the lower offset in the original direction.
      if !times.isEmpty {
        timings.append((reverse ? easing.reversed() : previous).timingFunction())
      }
      times.append(keyTimeNumber(time))
      values.append(value)
      previous = easing
    }
    let stops = spec.stops
    for i in stops.indices {
      let stop = stops[reverse ? stops.count - 1 - i : i]
      guard let value = extract(stop) else { continue }
      if times.isEmpty {
        let capacity = stops.count + 2
        times.reserveCapacity(capacity)
        values.reserveCapacity(capacity)
        timings.reserveCapacity(capacity - 1)
        if reverse ? stop.offset < 1 : stop.offset > 0 { emit(0, spec.easing, resting) }
      }
      let offset = Double(stop.offset)
      emit(reverse ? 1 - offset : offset, stop.easing ?? spec.easing, value)
      needsEnd = reverse ? offset > 0 : offset < 1
    }
    guard !times.isEmpty else { return nil }
    if needsEnd { emit(1, spec.easing, resting) }
    return ResolvedTrack(times: times, values: values, timings: timings)
  }

  func makeAppleKeyframe(
    _ spec: MotionAnimSpec, _ keyPath: String, _ keyTimes: [NSNumber],
    _ values: [Any], _ timings: [CAMediaTimingFunction], _ target: CALayer,
    _ effectiveDelay: Double, _ isExit: Bool, now: Double? = nil
  ) -> (CAKeyframeAnimation, Bool) {
    let dur = Double(spec.durationMs) / 1000
    let safeDur = max(dur, 0.0001)
    let autoreverses = spec.direction == 2 || spec.direction == 3
    let repeatCount: Float =
      spec.infinite
      ? .infinity : (autoreverses ? spec.iterations * 0.5 : spec.iterations)
    let keep = isExit || spec.fillsAfter
    let caFill: CAMediaTimingFillMode
    if spec.fillsBefore {
      caFill = keep ? .both : .backwards
    } else {
      caFill = keep ? .forwards : .removed
    }

    let anim = CAKeyframeAnimation(keyPath: keyPath)
    anim.keyTimes = keyTimes
    anim.values = values
    anim.timingFunctions = timings
    anim.duration = safeDur
    anim.autoreverses = autoreverses
    anim.repeatCount = repeatCount
    anim.fillMode = caFill
    anim.isRemovedOnCompletion = !keep && !spec.infinite
    if effectiveDelay != 0 {
      let startOffset: Double
      if spec.infinite && effectiveDelay < 0 {
        let cycle = autoreverses ? 2.0 * safeDur : safeDur
        startOffset = -((-effectiveDelay).truncatingRemainder(dividingBy: cycle))
      } else {
        startOffset = effectiveDelay
      }
      anim.beginTime = (now ?? target.convertTime(CACurrentMediaTime(), from: nil)) + startOffset
    }
    return (anim, !isExit && spec.fillsAfter && !spec.infinite)
  }
}
