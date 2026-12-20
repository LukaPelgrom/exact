//! Allocation and output checks for fixtures, host commands, image scheduling and keyframe sampling.

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;

#[test]
fn fixture_rows_move_the_decoded_response_body() {
    use exact_apple_session::parse_fixture_rows;
    use exact_engine_api::Reply;
    use exact_loader::faults::Action;

    let payload = "é".repeat(8192);
    let json = format!(r#"[{{"prefix":"/items","method":"GET","body":"{payload}"}}]"#);
    let (rows, _, bytes, _) = allocations::measure(|| parse_fixture_rows(&json).unwrap());
    let Action::Answer(Reply::Response { body, .. }) = &rows[0].action else {
        panic!("expected a response");
    };
    assert_eq!(body, payload.as_bytes());
    assert!(bytes < 2 * payload.len(), "allocated {bytes} bytes");
}

#[test]
fn command_words_fit_inline_or_in_one_string_buffer() {
    use exact_apple_session::window::host_command_wire;
    use exact_core_engine::{
        HostCommand, RangeMode, ReplacementSelection, TextRange, TextReplacement,
    };

    let check = |command, expected: &[(u32, u32)], limit| {
        let (matches, count, ..) = allocations::measure(|| {
            host_command_wire(std::hint::black_box(command)).eq(expected.iter().copied())
        });
        assert!(matches);
        assert!(
            count <= limit,
            "{count} allocations for {} words",
            expected.len()
        );
    };
    check(
        HostCommand::TextRange(
            9,
            Box::new(TextRange {
                offsets: [1, 3],
                mode: RangeMode::Backward,
                generation: 17,
                revision: (2_u64 << 32) | 4,
            }),
        ),
        &[
            (67, 9),
            (68, 17),
            (69, 4),
            (70, 2),
            (71, 1),
            (72, 3),
            (73, RangeMode::Backward as u32),
        ],
        0,
    );
    let mut url = vec![(57, 0)];
    url.extend([(58, 'a' as u32); 64]);
    url.push((59, 0));
    check(HostCommand::OpenUrl("a".repeat(64)), &url, 1);

    let mut edit = vec![(61, 3), (62, 0), (63, 1)];
    edit.extend([(64, 'é' as u32); 49]);
    edit.push((65, ReplacementSelection::End as u32));
    check(
        HostCommand::ReplaceText(
            3,
            Box::new(TextReplacement {
                text: "é".repeat(49),
                range: Some([0, 1]),
                selection: ReplacementSelection::End,
            }),
        ),
        &edit,
        1,
    );
}

#[cfg(target_os = "macos")]
#[test]
fn image_decode_scheduler_and_keyframe_tracks_parity() {
    use std::{fs, path::Path, process::Command};

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stamp = std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "exact-apple-hot-path-parity-{}-{stamp}",
        std::process::id()
    ));
    fs::create_dir(&dir).unwrap();

    let sched_src = fs::read_to_string(root.join("image-pipeline/ImageDecodeScheduler.swift"))
        .expect("read ImageDecodeScheduler.swift");
    let sched_core = sched_src
        .split_once("extension ImageLoader.Flight {")
        .expect("ImageDecodeScheduler must precede ImageLoader.Flight")
        .0;
    let sched_path = dir.join("ImageDecodeSchedulerCore.swift");
    let inspection = r#"
extension ImageDecodeScheduler {
  var queuedSlots: Int { lock.withLock { buckets.reduce(0) { $0 + $1.count } } }
}
"#;
    fs::write(&sched_path, sched_core.to_owned() + inspection).unwrap();

    let main_src = r#"
import Foundation
import QuartzCore

enum MotionEasingSpec: Equatable {
  case linear, ease, easeIn, easeOut, easeInOut
  case cubicBezier(Float, Float, Float, Float)
}
struct MotionStopSpec: Equatable {
  let offset: Float
  let easing: MotionEasingSpec?
  let opacity: Float?
}
struct MotionAnimSpec: Equatable {
  let name: String
  let durationMs: Float
  let delayMs: Float
  let iterations: Float
  let infinite: Bool
  let direction: UInt8
  let fillMode: UInt8
  let easing: MotionEasingSpec
  let stops: [MotionStopSpec]
}
@MainActor final class TrackHost: AppleKeyframeTracks {}

private func refBezier(_ c1: Double, _ c2: Double, _ t: Double) -> Double {
  let inv = 1.0 - t
  return 3.0 * inv * inv * t * c1 + 3.0 * inv * t * t * c2 + t * t * t
}
private func refBezierDeriv(_ c1: Double, _ c2: Double, _ t: Double) -> Double {
  let inv = 1.0 - t
  return 3.0 * inv * inv * c1 + 6.0 * inv * t * (c2 - c1) + 3.0 * t * t * (1.0 - c2)
}
private func refEval(_ easing: MotionEasingSpec, _ input: Double) -> Double {
  let x = min(max(input, 0.0), 1.0)
  let pts: (Double, Double, Double, Double)
  switch easing {
  case .linear: return x
  case .ease: pts = (0.25, 0.1, 0.25, 1.0)
  case .easeIn: pts = (0.42, 0.0, 1.0, 1.0)
  case .easeOut: pts = (0.0, 0.0, 0.58, 1.0)
  case .easeInOut: pts = (0.42, 0.0, 0.58, 1.0)
  case .cubicBezier(let a, let b, let c, let d): pts = (Double(a), Double(b), Double(c), Double(d))
  }
  if x <= 0.0 { return 0.0 }
  if x >= 1.0 { return 1.0 }
  let eps = 1e-7
  var t = x
  var solved = false
  for _ in 0..<8 {
    let err = refBezier(pts.0, pts.2, t) - x
    if abs(err) < eps { solved = true; break }
    let slope = refBezierDeriv(pts.0, pts.2, t)
    if abs(slope) < 1e-6 { break }
    t -= err / slope
  }
  if !solved {
    var lo = 0.0
    var hi = 1.0
    t = x
    for _ in 0..<64 {
      if hi - lo <= eps { break }
      if refBezier(pts.0, pts.2, t) < x { lo = t } else { hi = t }
      t = (lo + hi) * 0.5
    }
  }
  return refBezier(pts.1, pts.3, t)
}
private func refSampleTrack(spec: MotionAnimSpec, progress p: Double, resting: Double) -> Double? {
  var track: [(Double, MotionEasingSpec, Double)] = []
  for stop in spec.stops {
    if let v = stop.opacity { track.append((Double(stop.offset), stop.easing ?? spec.easing, Double(v))) }
  }
  if track.isEmpty { return nil }
  if track.first!.0 > 0.0 { track.insert((0.0, spec.easing, resting), at: 0) }
  if track.last!.0 < 1.0 { track.append((1.0, spec.easing, resting)) }
  var start = 0
  for i in 0..<track.count where track[i].0 <= p && i + 1 < track.count { start = i }
  if p >= 1.0 {
    let n = track.count
    if n >= 2 && track[n - 2].0 >= 1.0 { return track[n - 1].2 }
    start = max(n - 2, 0)
  }
  let a = track[start]
  let b = track[min(start + 1, track.count - 1)]
  let span = b.0 - a.0
  if span <= 0.0 { return p >= b.0 ? b.2 : a.2 }
  return a.2 + (b.2 - a.2) * refEval(a.1, (p - a.0) / span)
}

@main
struct ParityMain {
  @MainActor static func main() {
    // 1. KeyframeTracks parity across edge cases (empty, implicit endpoints, duplicate offsets,
    //    custom overshoot cubic-bezier, p < 0, p == 0, p == 1, p > 1).
    let host = TrackHost()
    let specs: [MotionAnimSpec] = [
      MotionAnimSpec(
        name: "empty", durationMs: 300, delayMs: 0, iterations: 1, infinite: false,
        direction: 0, fillMode: 0, easing: .ease, stops: []),
      MotionAnimSpec(
        name: "mid-only", durationMs: 300, delayMs: 0, iterations: 1, infinite: false,
        direction: 0, fillMode: 1, easing: .easeInOut,
        stops: [MotionStopSpec(offset: 0.5, easing: .cubicBezier(0.22, 1.2, 0.36, -0.1), opacity: 0.2)]),
      MotionAnimSpec(
        name: "dup-end", durationMs: 300, delayMs: 0, iterations: 1, infinite: false,
        direction: 0, fillMode: 1, easing: .easeOut,
        stops: [
          MotionStopSpec(offset: 0.0, easing: nil, opacity: 0.1),
          MotionStopSpec(offset: 0.2, easing: .ease, opacity: nil),
          MotionStopSpec(offset: 0.4, easing: .linear, opacity: 0.4),
          MotionStopSpec(offset: 0.4, easing: .easeIn, opacity: 0.8),
          MotionStopSpec(offset: 1.0, easing: nil, opacity: 0.6),
          MotionStopSpec(offset: 1.0, easing: nil, opacity: 0.95),
        ]),
      MotionAnimSpec(
        name: "zero-only", durationMs: 300, delayMs: 0, iterations: 1, infinite: false,
        direction: 0, fillMode: 1, easing: .ease,
        stops: [MotionStopSpec(offset: 0.0, easing: .cubicBezier(0.0, 0.0, 0.0, 1.0), opacity: 0.0)]),
    ]
    let samples = [-0.25, 0.0, 0.001, 0.15, 0.4, Double(Float(0.4)), 0.5, 0.75, 0.999, 1.0, 1.25]
    for spec in specs {
      for p in samples {
        let got = host.sampleTrack(
          spec: spec, progress: p, resting: 1.0,
          extract: { $0.opacity.map(Double.init) },
          lerp: { a, b, t in a + (b - a) * t })
        let want = refSampleTrack(spec: spec, progress: p, resting: 1.0)
        switch (got, want) {
        case (nil, nil): break
        case (let g?, let w?):
          precondition(abs(g - w) < 1e-6, "sampleTrack mismatch for \(spec.name) p=\(p): \(g) vs \(w)")
        default:
          preconditionFailure("sampleTrack optionality mismatch for \(spec.name) p=\(p)")
        }
      }
    }

    // Missing endpoints use the resting value. In reverse each interval uses
    // the mirrored easing of its original starting stop.
    let sparse = MotionAnimSpec(
      name: "sparse", durationMs: 300, delayMs: 0, iterations: 1, infinite: false,
      direction: 0, fillMode: 0, easing: .linear, stops: [
        MotionStopSpec(offset: 0, easing: nil, opacity: nil),
        MotionStopSpec(offset: 0.25, easing: .easeIn, opacity: 0.2),
        MotionStopSpec(offset: 0.25, easing: .linear, opacity: 0.3),
        MotionStopSpec(offset: 0.5, easing: .easeOut, opacity: 0.4),
        MotionStopSpec(offset: 1, easing: nil, opacity: nil),
      ])
    for reverse in [false, true] {
      var visits = 0
      let track = host.buildTrack(spec: sparse, reverse: reverse, resting: Float(1)) { stop in
        visits += 1
        return stop.opacity
      }!
      let times: [Double] = reverse ? [0, 0.5, 0.75, 0.75, 1] : [0, 0.25, 0.25, 0.5, 1]
      let values: [Float] = reverse ? [1, 0.4, 0.3, 0.2, 1] : [1, 0.2, 0.3, 0.4, 1]
      let curves: [MotionEasingSpec] = reverse
        ? [.easeIn, .linear, .easeOut, .linear] : [.linear, .easeIn, .linear, .easeOut]
      precondition(track.times.map(\.doubleValue) == times && track.values == values)
      precondition(track.timings.count == curves.count)
      func point(_ timing: CAMediaTimingFunction, _ index: Int) -> [Float] {
        var pair: [Float] = [0, 0]
        timing.getControlPoint(at: index, values: &pair)
        return pair
      }
      for (timing, curve) in zip(track.timings, curves) {
        for i in 1...2 { precondition(point(timing, i) == point(curve.timingFunction(), i)) }
      }
      if visits != sparse.stops.count { fatalError("Extracted \(visits) values for five stops") }
    }

    // Cancellation leaves a hole before a tied pair. The newest visible request wins.
    var pending: [(Int, ImagePriority?)] = [
      (1, .nearby), (2, nil), (3, .visible), (4, .visible), (5, nil), (6, .prefetch),
    ]
    func next(_ active: Int) -> Int? {
      nextImageFetch(&pending, active: active, limit: 2, lookahead: 1, priority: { $0.1 })?.0
    }
    precondition(next(2) == nil && pending.map { $0.0 } == [1, 3, 4, 6])
    precondition(next(1) == 4 && next(1) == 3 && next(1) == nil)
    precondition(next(0) == 1 && next(0) == 6 && next(0) == nil)

    // Hold the only worker until every decode is queued.
    let sched = ImageDecodeScheduler(maxConcurrent: 1)
    let gate = DispatchSemaphore(value: 0)
    let done = DispatchGroup()
    let orderLock = NSLock()
    var order: [String] = []
    func record(_ tag: String) {
      orderLock.lock()
      order.append(tag)
      orderLock.unlock()
    }
    done.enter()
    sched.enqueue(priority: .visible) {
      gate.wait()
      record("blocker")
      done.leave()
    }
    done.enter()
    let low1 = sched.enqueue(priority: .prefetch) { record("prefetch1"); done.leave() }
    done.enter()
    let vis1 = sched.enqueue(priority: .visible) { record("vis1"); done.leave() }
    done.enter()
    let vis2 = sched.enqueue(priority: .visible) { record("vis2"); done.leave() }
    for _ in 0..<500 {
      sched.updatePriority(vis1, to: .visible)
      sched.updatePriority(vis2, to: .visible)
    }
    precondition(sched.queuedSlots < 100, "repeated priority changes grew the queue")
    let cancelled = sched.enqueue(priority: .visible) { preconditionFailure("cancelled job ran") }
    var dynamicCancel = false
    sched.enqueue(priority: .nearby, isCancelled: { dynamicCancel }) {
      preconditionFailure("dynamically cancelled job ran")
    }
    dynamicCancel = true
    sched.cancel(cancelled)
    sched.updatePriority(low1, to: .visible)
    // Wait through the lowest priority so a cancelled job cannot escape the check.
    done.enter()
    sched.enqueue(priority: .prefetch) { record("last"); done.leave() }
    done.enter()
    sched.enqueue(priority: .behind) { record("behind"); done.leave() }
    done.enter()
    sched.enqueue(priority: .lookahead) { record("lookahead"); done.leave() }
    gate.signal()
    precondition(done.wait(timeout: .now() + 10) == .success)
    precondition(
      order == ["blocker", "prefetch1", "vis2", "vis1", "lookahead", "behind", "last"],
      "unexpected ImageDecodeScheduler order: \(order)")
    print("APPLE_HOT_PATH_PARITY_OK")
  }
}
"#;
    let main_path = dir.join("ParityMain.swift");
    let bin_path = dir.join("parity");
    fs::write(&main_path, main_src).unwrap();

    let compile = Command::new("xcrun")
        .args(["swiftc", "-O", "-o"])
        .arg(&bin_path)
        .arg(&sched_path)
        .arg(root.join("motion/KeyframeTracks.swift"))
        .arg(&main_path)
        .output()
        .expect("invoke xcrun swiftc");
    assert!(
        compile.status.success(),
        "swiftc failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&bin_path).output().expect("run parity binary");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "parity binary failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        String::from_utf8_lossy(&run.stdout).contains("APPLE_HOT_PATH_PARITY_OK"),
        "missing parity marker"
    );
}

#[cfg(feature = "gestures")]
#[test]
fn idle_height_sampling_allocates_nothing_and_tracks_live_programs() {
    use exact_apple_session::gestures::AppleGestureSession;
    use exact_motion::{Property, Value};

    let mut session = AppleGestureSession::new();
    let dsl = "height-drag(min=0, max=160, detents=0 64 160)";
    let id = session.register_dsl(23, dsl).unwrap()[0];
    let height = Value::new(64., 0.);
    assert!(session.observe_when_idle(23, Property::Height, height, 0.));
    session.sample_transform(23, 1.);
    let ((changed, sample), count, ..) = allocations::measure(|| {
        let changed = session.observe_when_idle(23, Property::Height, height, 2.);
        (changed, session.sample_transform(23, 2.).0[5])
    });
    assert!(!changed);
    assert_eq!(sample, 64.);
    assert_eq!(count, 0);

    session.remove(id);
    assert!(session.sample_transform(23, 3.).0[5].is_nan());
    session.register_dsl(23, dsl).unwrap();
    session.detach_node(23);
    assert!(!session.observe_when_idle(23, Property::Height, height, 4.));
}

#[cfg(feature = "gestures")]
#[test]
fn unmounted_reorder_rows_cost_no_slot_storage() {
    use exact_apple_session::{gestures::*, ExactReorderRow, ExactReorderRowEmit};
    use std::ffi::c_void;

    unsafe extern "C" fn visit(
        raw: *const c_void,
        ctx: *mut c_void,
        emit: Option<ExactReorderRowEmit>,
    ) {
        let count = *raw.cast::<u32>();
        for node in 1..=64 {
            let list = ExactReorderRow {
                node,
                index: count,
                id_len: 1,
                ..Default::default()
            };
            emit.unwrap()(ctx, &list, b"L".as_ptr(), 1);
        }
    }
    extern "C" fn covered(_: *mut c_void, _: u32, _: *mut f64) -> bool {
        false
    }
    let bytes = |count: u32| {
        let mut session = AppleGestureSession::new();
        let (_, _, bytes, _) = allocations::measure(|| unsafe {
            exact_gesture_reorder_sync_snapshot(
                (&raw mut session).cast(),
                (&raw const count).cast(),
                Some(visit),
                0.,
                std::ptr::null_mut(),
                Some(covered),
                None,
            )
        });
        bytes
    };
    assert_eq!(bytes(10_000), bytes(0));
}
